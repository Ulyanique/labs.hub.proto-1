use std::path::Path;
use std::process::Command;

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(T[(b0 >> 2) as usize] as char);
        out.push(T[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[(((b1 & 0xf) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(b2 & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Thin wrapper around the `git` CLI. Authentication for private repos is done
/// via an Authorization header (same trick as actions/checkout), so the token
/// is never written into .git/config of the clones.
pub struct Git {
    token: String,
}

/// One history entry for the "rollback to a commit" list.
#[derive(Clone)]
pub struct CommitInfo {
    pub sha: String,
    pub short: String,
    pub subject: String,
    pub ts: i64,
    /// First branch/tag decoration, if any (e.g. "main" from HEAD -> main).
    pub label: Option<String>,
}

pub struct SyncOutcome {
    pub branch: Option<String>,
    /// The current branch is (or now is) linked to a GitHub upstream
    /// (`@{u}`). False when the copy has no origin branch to sync to —
    /// then it cannot be fast-forwarded or reset, regardless of dirtiness.
    pub upstream: bool,
    /// Working tree has tracked changes AFTER the sync attempt.
    pub dirty: bool,
    /// HEAD moved (fast-forwarded or reset to a different commit).
    pub updated: bool,
    /// Commits the upstream still has that this copy lacks (after).
    pub behind: usize,
    /// Local tracked changes and/or local commits were thrown away
    /// by a forced reset to the upstream (GitHub) state.
    pub discarded: bool,
    /// File name (in the discarded-patches dir) of the insurance
    /// patch saved just before the reset threw local work away.
    pub saved_patch: Option<String>,
    /// The sync changed a dependency manifest/lockfile — installed
    /// dependencies may be stale and should be reinstalled.
    pub deps_changed: bool,
    /// Subjects of the commits this sync brought in (newest first,
    /// capped) — feeds the «Что нового» digest.
    pub new_commits: Vec<String>,
    /// Total commits brought in (may exceed new_commits.len()).
    pub new_count: usize,
}

/// One line of `git diff --numstat` (None counts = binary file).
#[derive(Clone, Debug, PartialEq)]
pub struct NumStat {
    pub path: String,
    pub added: Option<usize>,
    pub deleted: Option<usize>,
}

fn parse_numstat(out: &str) -> Vec<NumStat> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, '\t');
            let added = it.next()?.trim();
            let deleted = it.next()?.trim();
            let path = it.next()?.trim().to_string();
            if path.is_empty() {
                return None;
            }
            Some(NumStat {
                path,
                added: added.parse().ok(),
                deleted: deleted.parse().ok(),
            })
        })
        .collect()
}

/// Dependency manifests/lockfiles whose change means locally
/// installed dependencies may no longer match the code.
const DEP_FILES: &[&str] = &[
    "package.json",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "Cargo.toml",
    "Cargo.lock",
    "requirements.txt",
    "pyproject.toml",
    "Pipfile.lock",
    "poetry.lock",
    "go.mod",
    "go.sum",
];

fn deps_touched(names: &[String]) -> bool {
    names.iter().any(|n| {
        let base = n.rsplit('/').next().unwrap_or(n);
        DEP_FILES.contains(&base)
    })
}

/// File names from `git status --porcelain` output (tracked only is
/// the caller's choice of flags). Renames keep the new name.
fn parse_porcelain_names(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|l| {
            let rest = l.get(3..)?;
            Some(
                rest.rsplit(" -> ")
                    .next()
                    .unwrap_or(rest)
                    .trim()
                    .to_string(),
            )
        })
        .filter(|s| !s.is_empty())
        .collect()
}

impl Git {
    pub fn new(token: &str) -> Self {
        Self {
            token: token.to_string(),
        }
    }

    fn cmd(&self) -> Command {
        let mut c = Command::new("git");
        crate::util::no_window(&mut c);
        // Never block on a credential prompt inside a GUI app.
        c.env("GIT_TERMINAL_PROMPT", "0");
        if !self.token.is_empty() {
            let b = base64(format!("x-access-token:{}", self.token).as_bytes());
            c.arg("-c").arg(format!(
                "http.https://github.com/.extraheader=AUTHORIZATION: basic {b}"
            ));
        }
        c
    }

    pub fn run(&self, dir: Option<&Path>, args: &[&str]) -> Result<String, String> {
        let mut c = self.cmd();
        if let Some(d) = dir {
            c.current_dir(d);
        }
        let out = c
            .args(args)
            .output()
            .map_err(|e| format!("Не удалось запустить git: {e}. Установлен ли Git?"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if err.is_empty() {
                format!(
                    "git {} завершился с ошибкой",
                    args.first().copied().unwrap_or("")
                )
            } else {
                err
            })
        }
    }

    pub fn is_repo(dir: &Path) -> bool {
        dir.join(".git").exists()
    }

    /// A linked worktree has a `.git` *file* instead of a directory.
    pub fn is_worktree(dir: &Path) -> bool {
        dir.join(".git").is_file()
    }

    /// Clone a repository. With `partial`, blobs are fetched lazily
    /// (--filter=blob:none): much faster for big repos, but touching
    /// old history (rollback copies, diffs) then needs the network.
    pub fn clone_repo(&self, url: &str, dest: &Path, partial: bool) -> Result<(), String> {
        let dest_s = crate::util::git_path_string(dest);
        if partial {
            self.run(None, &["clone", "--filter=blob:none", url, &dest_s])
                .map(|_| ())
        } else {
            self.run(None, &["clone", url, &dest_s]).map(|_| ())
        }
    }

    /// Compact the object store (git gc) — reclaims space in
    /// long-lived clones that accumulated loose objects.
    pub fn gc(&self, dir: &Path) -> Result<(), String> {
        self.run(Some(dir), &["gc", "--quiet"]).map(|_| ())
    }

    /// Unix time of the newest commit in this repo (freshness).
    pub fn last_commit_ts(&self, dir: &Path) -> Option<i64> {
        self.run(Some(dir), &["log", "-1", "--format=%ct"])
            .ok()
            .and_then(|s| s.trim().parse().ok())
    }

    pub fn current_branch(&self, dir: &Path) -> Option<String> {
        self.run(Some(dir), &["rev-parse", "--abbrev-ref", "HEAD"])
            .ok()
            .filter(|s| !s.is_empty() && s != "HEAD")
    }

    pub fn remote_url(&self, dir: &Path) -> Option<String> {
        self.run(Some(dir), &["config", "--get", "remote.origin.url"])
            .ok()
            .filter(|s| !s.is_empty())
    }

    pub fn set_remote(&self, dir: &Path, url: &str) -> Result<(), String> {
        self.run(Some(dir), &["remote", "set-url", "origin", url])
            .map(|_| ())
    }

    pub fn is_clean(&self, dir: &Path) -> bool {
        // Untracked files (e.g. a node_modules that is not gitignored) do not
        // block auto-updates; only modified tracked files do. `git pull`
        // itself still refuses if a pull would overwrite an untracked file.
        match self.run(
            Some(dir),
            &["status", "--porcelain", "--untracked-files=no"],
        ) {
            Ok(s) => s.is_empty(),
            Err(_) => false,
        }
    }

    pub fn fetch(&self, dir: &Path) -> Result<(), String> {
        self.run(Some(dir), &["fetch", "--prune", "origin"])
            .map(|_| ())
    }

    pub fn behind_count(&self, dir: &Path) -> usize {
        self.run(Some(dir), &["rev-list", "--count", "HEAD..@{u}"])
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }

    pub fn pull_ff(&self, dir: &Path) -> Result<(), String> {
        self.run(Some(dir), &["pull", "--ff-only"]).map(|_| ())
    }

    pub fn switch(&self, dir: &Path, branch: &str) -> Result<(), String> {
        self.run(Some(dir), &["switch", branch]).map(|_| ())
    }

    /// All branches (local + remote), most recently committed first,
    /// deduplicated, without the origin/ prefix.
    pub fn branches(&self, dir: &Path) -> Vec<String> {
        let out = self
            .run(
                Some(dir),
                &[
                    "branch",
                    "-a",
                    "--format=%(refname)",
                    "--sort=-committerdate",
                ],
            )
            .unwrap_or_default();
        parse_branches(&out)
    }

    /// Newest `limit` commits reachable from HEAD (current copy's history).
    /// Recent commits reachable from `rev` (a branch name). Histories
    /// are per-branch: a branch that exists only on the remote still
    /// works via its remote-tracking ref.
    pub fn recent_commits(&self, dir: &Path, rev: &str, limit: usize) -> Vec<CommitInfo> {
        let n = limit.to_string();
        let fmt = "--format=%H%x09%h%x09%ct%x09%s%x09%D";
        let out = self
            .run(Some(dir), &["log", fmt, "-n", &n, "--end-of-options", rev])
            .or_else(|_| {
                let remote = format!("origin/{rev}");
                self.run(
                    Some(dir),
                    &["log", fmt, "-n", &n, "--end-of-options", &remote],
                )
            })
            .unwrap_or_default();
        parse_commits(&out)
    }

    /// Local branches whose upstream was deleted on the remote
    /// (after `fetch --prune` git reports them as "[gone]").
    pub fn gone_branches(&self, dir: &Path) -> Vec<String> {
        let out = self
            .run(
                Some(dir),
                &["branch", "--format=%(refname:short)%09%(upstream:track)"],
            )
            .unwrap_or_default();
        parse_gone_branches(&out)
    }

    /// True when the current branch's upstream ref is gone (the
    /// branch was deleted on the remote and `fetch --prune` dropped
    /// its remote-tracking ref). Such copies are cleanup candidates.
    pub fn upstream_gone(&self, dir: &Path) -> bool {
        let Some(branch) = self.current_branch(dir) else {
            return false;
        };
        let refname = format!("refs/heads/{branch}");
        self.run(
            Some(dir),
            &["for-each-ref", "--format=%(upstream:track)", &refname],
        )
        .map(|s| s.contains("[gone]"))
        .unwrap_or(false)
    }

    pub fn worktree_add(&self, dir: &Path, dest: &Path, branch: &str) -> Result<(), String> {
        let dest_s = crate::util::git_path_string(dest);
        self.run(Some(dir), &["worktree", "add", &dest_s, branch])
            .map(|_| ())
    }

    /// Detached worktree at an exact commit ("rollback" without touching
    /// any branch or the source working tree).
    pub fn worktree_add_detached(&self, dir: &Path, dest: &Path, sha: &str) -> Result<(), String> {
        let dest_s = crate::util::git_path_string(dest);
        self.run(Some(dir), &["worktree", "add", "--detach", &dest_s, sha])
            .map(|_| ())
    }

    /// Exact-commit checkout inside `dir` (fallback inside fresh clones).
    pub fn checkout_detached(&self, dir: &Path, sha: &str) -> Result<(), String> {
        self.run(Some(dir), &["checkout", "--detach", sha])
            .map(|_| ())
    }

    pub fn worktree_remove(&self, dir: &Path, dest: &Path) -> Result<(), String> {
        let dest_s = crate::util::git_path_string(dest);
        self.run(Some(dir), &["worktree", "remove", "--force", &dest_s])
            .map(|_| ())
    }

    pub fn worktree_prune(&self, dir: &Path) {
        let _ = self.run(Some(dir), &["worktree", "prune"]);
    }

    /// Resolve a revision to a full commit sha.
    pub fn rev_parse(&self, dir: &Path, rev: &str) -> Option<String> {
        self.run(Some(dir), &["rev-parse", rev])
            .ok()
            .filter(|s| !s.is_empty())
    }

    /// The root (first) commit of the repo's history — identical
    /// for clones/forks of the same origin, handy to spot duplicate
    /// repositories. The smallest hash wins when a history has
    /// several roots (deterministic across copies).
    pub fn root_commit(&self, dir: &Path) -> Option<String> {
        let out = self
            .run(Some(dir), &["rev-list", "--max-parents=0", "HEAD"])
            .ok()?;
        out.lines()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .min()
            .map(|s| s.to_string())
    }

    /// Per-file added/deleted line counts between two revisions
    /// (how copy B differs from copy A; both must be reachable from
    /// this repo's object store — true for a clone and its
    /// worktree variants).
    pub fn diff_numstat(&self, dir: &Path, a: &str, b: &str) -> Result<Vec<NumStat>, String> {
        let out = self.run(Some(dir), &["diff", "--numstat", a, b])?;
        Ok(parse_numstat(&out))
    }

    /// Full unified diff of one file between two revisions.
    pub fn diff_file(&self, dir: &Path, a: &str, b: &str, path: &str) -> Result<String, String> {
        self.run(Some(dir), &["diff", "--no-color", a, b, "--", path])
    }

    fn head_sha(&self, dir: &Path) -> Option<String> {
        self.run(Some(dir), &["rev-parse", "HEAD"])
            .ok()
            .filter(|s| !s.is_empty())
    }

    /// True when the current branch tracks an upstream. Detached
    /// rollback copies ("name@<sha>") have none — they are frozen on
    /// purpose and sync must never reset them.
    fn has_upstream(&self, dir: &Path) -> bool {
        self.run(
            Some(dir),
            &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
        )
        .map(|s| !s.is_empty())
        .unwrap_or(false)
    }

    fn is_ancestor(&self, dir: &Path, anc: &str, desc: &str) -> bool {
        self.run(Some(dir), &["merge-base", "--is-ancestor", anc, desc])
            .is_ok()
    }

    /// Subjects of commits in `from..to`, newest first.
    fn subjects_between(&self, dir: &Path, from: &str, to: &str, limit: usize) -> Vec<String> {
        let range = format!("{from}..{to}");
        self.run(
            Some(dir),
            &[
                "log",
                "--format=%s",
                "-n",
                &limit.to_string(),
                "--end-of-options",
                &range,
            ],
        )
        .map(|o| {
            o.lines()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
    }

    fn count_between(&self, dir: &Path, from: &str, to: &str) -> usize {
        let range = format!("{from}..{to}");
        self.run(Some(dir), &["rev-list", "--count", &range])
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }

    /// Tracked files with uncommitted changes.
    fn changed_files(&self, dir: &Path) -> Vec<String> {
        self.run(
            Some(dir),
            &["status", "--porcelain", "--untracked-files=no"],
        )
        .map(|out| parse_porcelain_names(&out))
        .unwrap_or_default()
    }

    /// Fetch + measure only (auto-update off): refreshes the ↓N
    /// badge data without touching HEAD or the working tree.
    pub fn fetch_state(&self, dir: &Path) -> SyncOutcome {
        let branch = self.current_branch(dir);
        let _ = self.fetch(dir);
        SyncOutcome {
            branch,
            upstream: self.has_upstream(dir),
            dirty: !self.is_clean(dir),
            updated: false,
            behind: self.behind_count(dir),
            discarded: false,
            saved_patch: None,
            deps_changed: false,
            new_commits: Vec::new(),
            new_count: 0,
        }
    }

    /// sync_repo without an insurance patch (tests, internal use).
    #[allow(dead_code)]
    pub fn sync_repo(&self, dir: &Path, force: bool) -> SyncOutcome {
        self.sync_repo_keep(dir, force, None, "")
    }

    /// Human-recoverable snapshot of what a forced reset is about
    /// to throw away: local commit subjects + uncommitted diff +
    /// the diff of local commits vs upstream. Best-effort text;
    /// the diff sections apply with git apply in the common cases.
    fn discard_patch_text(
        &self,
        dir: &Path,
        head_before: &Option<String>,
        up_sha: &Option<String>,
        branch: Option<&str>,
    ) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "# Labs Hub: сброшено зеркальной синхронизацией\n# Папка: {}\n# Ветка: {}\n# HEAD был: {}\n# Upstream: {}\n",
            dir.display(),
            branch.unwrap_or("—"),
            head_before.as_deref().unwrap_or("—"),
            up_sha.as_deref().unwrap_or("—"),
        ));
        if let Ok(log) = self.run(Some(dir), &["log", "--oneline", "@{u}..HEAD"]) {
            if !log.trim().is_empty() {
                out.push_str("\n# Локальные коммиты, которых нет в upstream:\n");
                for line in log.lines() {
                    out.push_str(&format!("# {line}\n"));
                }
            }
        }
        if let Ok(diff) = self.run(Some(dir), &["diff", "HEAD"]) {
            if !diff.trim().is_empty() {
                out.push_str("\n# Незакоммиченные изменения (git diff HEAD):\n");
                out.push_str(&diff);
                if !diff.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
        if head_before.is_some() && up_sha.is_some() {
            if let Ok(diff) = self.run(Some(dir), &["diff", "@{u}...HEAD"]) {
                if !diff.trim().is_empty() {
                    out.push_str("\n# Разница локальных коммитов (git diff @{{u}}...HEAD):\n");
                    out.push_str(&diff);
                    if !diff.ends_with('\n') {
                        out.push('\n');
                    }
                }
            }
        }
        out
    }

    /// fetch + bring this copy up to date with its upstream.
    ///
    /// Cautious mode (force=false): fast-forward only, and only when
    /// the tree is clean — local changes are never touched.
    ///
    /// Mirror mode (force=true): the copy is a disposable viewer
    /// mirror of GitHub — `reset --hard @{u}` whenever HEAD differs
    /// from the upstream or the tree has tracked changes. Local
    /// commits and tracked modifications are DISCARDED (reported via
    /// `discarded`), untracked files are left alone.
    ///
    /// Branch-variant copies are created without an upstream, so after the
    /// fetch we re-link the tracking ref when `origin/<branch>` exists
    /// (`ensure_upstream`). Only a copy whose branch is truly gone from the
    /// remote is left without an upstream (reported via `upstream: false`).
    pub fn sync_repo_keep(
        &self,
        dir: &Path,
        force: bool,
        patch_dir: Option<&Path>,
        label: &str,
    ) -> SyncOutcome {
        let branch = self.current_branch(dir);
        let _ = self.fetch(dir);
        // Re-establish a lost upstream (branch variants have none), so the
        // reset below can target `@{u}` and the behind count is real.
        let _ = self.ensure_upstream(dir);
        let head_before = self.head_sha(dir);
        let was_dirty = !self.is_clean(dir);
        // Remember what a reset would throw away: if a lockfile is
        // among the discarded files, dependencies go stale too.
        let dirty_names = if was_dirty {
            self.changed_files(dir)
        } else {
            Vec::new()
        };
        let mut updated = false;
        let mut discarded = false;
        let mut saved_patch: Option<String> = None;
        if force {
            if self.has_upstream(dir) {
                let up_sha = self
                    .run(Some(dir), &["rev-parse", "@{u}"])
                    .ok()
                    .filter(|s| !s.is_empty());
                // Local commits would be lost iff HEAD is not a pure
                // ancestor of the upstream (diverged or ahead-only).
                let diverged = match (&head_before, &up_sha) {
                    (Some(h), Some(u)) => h != u && !self.is_ancestor(dir, h, "@{u}"),
                    _ => false,
                };
                if was_dirty || head_before != up_sha {
                    // Insurance: capture what the reset would throw
                    // away BEFORE throwing it away.
                    let patch_text = if (was_dirty || diverged) && patch_dir.is_some() {
                        Some(self.discard_patch_text(dir, &head_before, &up_sha, branch.as_deref()))
                    } else {
                        None
                    };
                    if self.run(Some(dir), &["reset", "--hard", "@{u}"]).is_ok() {
                        updated = head_before != up_sha;
                        discarded = was_dirty || diverged;
                        if discarded {
                            if let (Some(pd), Some(text)) = (patch_dir, patch_text) {
                                saved_patch = save_discard_patch(pd, label, &head_before, &text);
                            }
                        }
                    }
                }
            }
        } else if !was_dirty && self.behind_count(dir) > 0 {
            updated = self.pull_ff(dir).is_ok();
        }
        // Did this sync move a dependency manifest/lockfile? Diff
        // the commit range that moved (FF or reset) and count the
        // discarded working-tree files too.
        let head_after = self.head_sha(dir);
        let (new_commits, new_count) = if updated {
            match (&head_before, &head_after) {
                (Some(a), Some(b)) if a != b => (
                    self.subjects_between(dir, a, b, 15),
                    self.count_between(dir, a, b),
                ),
                _ => (Vec::new(), 0),
            }
        } else {
            (Vec::new(), 0)
        };
        let deps_changed = if updated || discarded {
            let mut names = dirty_names;
            if let (Some(a), Some(b)) = (&head_before, &head_after) {
                if a != b {
                    if let Ok(out) = self.run(Some(dir), &["diff", "--name-only", a, b]) {
                        names.extend(out.lines().map(|s| s.trim().to_string()));
                    }
                }
            }
            deps_touched(&names)
        } else {
            false
        };
        SyncOutcome {
            branch,
            upstream: self.has_upstream(dir),
            dirty: !self.is_clean(dir),
            updated,
            behind: self.behind_count(dir),
            discarded,
            saved_patch,
            deps_changed,
            new_commits,
            new_count,
        }
    }

    /// Re-link a branch to `origin/<branch>` when it lost its upstream but the
    /// remote branch still exists (branch-variant copies are created without
    /// tracking). No-op when the branch already tracks an upstream or the
    /// remote branch is absent (e.g. deleted on GitHub after a prune).
    fn ensure_upstream(&self, dir: &Path) -> bool {
        if self.has_upstream(dir) {
            return true;
        }
        let Some(branch) = self.current_branch(dir) else {
            return false;
        };
        let remote_ref = format!("origin/{branch}");
        if self
            .run(
                Some(dir),
                &["rev-parse", "--verify", "--quiet", &remote_ref],
            )
            .is_ok()
        {
            let _ = self.run(
                Some(dir),
                &["branch", "--set-upstream-to", &remote_ref, &branch],
            );
        }
        self.has_upstream(dir)
    }
}

/// Write an insurance patch into the discarded-patches dir;
/// returns the file name on success.
fn save_discard_patch(
    dir: &Path,
    label: &str,
    head_before: &Option<String>,
    text: &str,
) -> Option<String> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let head7: String = head_before
        .as_deref()
        .unwrap_or("nohead")
        .chars()
        .take(7)
        .collect();
    let name = format!("{label}-{ts}-{head7}.patch");
    let _ = std::fs::create_dir_all(dir);
    std::fs::write(dir.join(&name), text).ok().map(|_| name)
}

/// Parse `git branch -a --format=%(refname)` output (already sorted by
/// recency): map full refs to plain branch names, drop HEAD pointers,
/// keep the first (freshest) occurrence of each branch. Short-form
/// lines are tolerated for robustness.
/// Parse `git log --format=%H%x09%h%x09%ct%x09%s%x09%D` lines.
/// Split into at most 5 fields so decorations stay in the last one.
fn parse_commits(out: &str) -> Vec<CommitInfo> {
    let mut v = Vec::new();
    for line in out.lines() {
        let mut parts = line.splitn(5, '\t');
        let (Some(sha), Some(short), Some(ts)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Ok(ts) = ts.trim().parse::<i64>() else {
            continue;
        };
        let subject = parts.next().unwrap_or("").to_string();
        let label = parts.next().and_then(|d| {
            d.split(',')
                .map(|x| x.trim())
                .find(|x| !x.is_empty() && !x.starts_with("HEAD") && !x.contains("->"))
                .map(|x| x.strip_prefix("tag: ").unwrap_or(x).to_string())
        });
        v.push(CommitInfo {
            sha: sha.trim().to_string(),
            short: short.trim().to_string(),
            subject,
            ts,
            label,
        });
    }
    v
}

/// Lines of `name<TAB>track` where track contains "[gone]".
fn parse_gone_branches(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|line| {
            let (name, track) = line.split_once('\t')?;
            if track.contains("[gone]") {
                Some(name.trim().to_string())
            } else {
                None
            }
        })
        .collect()
}

fn parse_branches(out: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for line in out.lines() {
        let s = line.trim();
        let name: &str = if let Some(rest) = s.strip_prefix("refs/heads/") {
            rest
        } else if let Some(rest) = s.strip_prefix("refs/remotes/") {
            // "<remote>/<branch>"; drop the remote's HEAD pointer.
            match rest.split_once('/') {
                Some((_, b)) if b != "HEAD" => b,
                _ => continue,
            }
        } else if s.is_empty() || s == "HEAD" || s == "origin" || s.ends_with("/HEAD") {
            // Short form: `%(refname:short)` of refs/remotes/origin/HEAD
            // is the bare remote name ("origin") — not a branch.
            continue;
        } else {
            s.strip_prefix("origin/").unwrap_or(s)
        };
        if !name.is_empty() && !v.iter().any(|x| x == name) {
            v.push(name.to_string());
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_keep_order_and_dedupe() {
        // Input is sorted newest-first by git; the remote twin of a local
        // branch (and vice versa) must not create a duplicate.
        let out = "feature/new\norigin/main\nmain\norigin/feature/new\nold\n";
        assert_eq!(parse_branches(out), ["feature/new", "main", "old"]);
    }

    #[test]
    fn branches_skip_head_and_blank_lines() {
        let out = "\norigin/HEAD\nmain\nremotes/origin/HEAD\n";
        assert_eq!(parse_branches(out), ["main"]);
        assert!(parse_branches("").is_empty());
    }
    #[test]
    fn branches_full_refnames() {
        // %(refname) output: local + remote twins dedupe, the remote
        // HEAD pointer is dropped, non-origin remotes are stripped.
        let out = "refs/heads/feature/new\nrefs/remotes/origin/main\nrefs/heads/main\nrefs/remotes/origin/HEAD\nrefs/remotes/upstream/dev\nrefs/heads/old\n";
        assert_eq!(parse_branches(out), ["feature/new", "main", "dev", "old"]);
        // Short form (older git output shapes): bare "origin" is the
        // shortened origin/HEAD, never a branch.
        assert_eq!(parse_branches("origin\nmain\n"), ["main"]);
        assert_eq!(parse_branches("HEAD\nmain\n"), ["main"]);
    }

    #[test]
    fn gone_branches_parse() {
        let out = "main\t\nfeature/x\t[gone]\ndev\t[behind 2]\nold\t[gone]\n";
        assert_eq!(parse_gone_branches(out), ["feature/x", "old"]);
        assert!(parse_gone_branches("").is_empty());
        assert!(parse_gone_branches("main\t\n").is_empty());
    }
    #[test]
    fn commits_parse() {
        let out = "abc123\tabc123\t1700000000\tFix the thing\tHEAD -> main, origin/main\n                   def456\tdef456\t1699900000\tOlder\ttag: v1.0\n                   aaa111\taaa111\t1699700000\tThird\tfeature/x\n                   broken line\n";
        let v = parse_commits(out);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].sha, "abc123");
        assert_eq!(v[0].ts, 1700000000);
        assert_eq!(v[0].label.as_deref(), Some("origin/main"));
        assert_eq!(v[1].label.as_deref(), Some("v1.0"));
        assert_eq!(v[2].subject, "Third");
        assert_eq!(v[2].label.as_deref(), Some("feature/x"));
        assert!(parse_commits("").is_empty());
    }
    fn git_in(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn sync_repo_keep_saves_insurance_patch() {
        let base = std::env::temp_dir().join(format!("labshub-patch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let origin = base.join("origin");
        let clone = base.join("clone");
        std::fs::create_dir_all(&origin).unwrap();
        git_in(&origin, &["init", "-b", "main"]);
        git_in(&origin, &["config", "user.email", "t@t.t"]);
        git_in(&origin, &["config", "user.name", "t"]);
        std::fs::write(origin.join("f.txt"), "v1").unwrap();
        git_in(&origin, &["add", "."]);
        git_in(&origin, &["commit", "-m", "v1"]);
        git_in(
            &base,
            &["clone", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        // Upstream moves; the clone gains a local edit + a local commit.
        std::fs::write(origin.join("f.txt"), "v2").unwrap();
        git_in(&origin, &["commit", "-am", "v2"]);
        std::fs::write(clone.join("f.txt"), "local edit").unwrap();
        std::fs::write(clone.join("mine.txt"), "mine").unwrap();
        git_in(&clone, &["config", "user.email", "t@t.t"]);
        git_in(&clone, &["config", "user.name", "t"]);
        git_in(&clone, &["add", "mine.txt"]);
        git_in(&clone, &["commit", "-m", "local work"]);
        let git = Git::new("");
        let patch_dir = base.join("patches");
        let out = git.sync_repo_keep(&clone, true, Some(&patch_dir), "clone");
        assert!(out.discarded);
        let name = out.saved_patch.expect("patch saved");
        let text = std::fs::read_to_string(patch_dir.join(&name)).unwrap();
        assert!(text.contains("local edit"), "{text}");
        assert!(text.contains("local work"), "{text}");
        // The copy itself now mirrors upstream.
        assert_eq!(std::fs::read_to_string(clone.join("f.txt")).unwrap(), "v2");
        // A clean sync afterwards discards nothing and saves no patch.
        let out2 = git.sync_repo_keep(&clone, true, Some(&patch_dir), "clone");
        assert!(!out2.discarded);
        assert!(out2.saved_patch.is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sync_repo_keep_relinks_variant_branch_upstream() {
        // A branch-variant copy has no upstream tracking. Mirror-mode sync
        // must re-link `@{u}` to origin/main and reset --hard, discarding the
        // local (tracked) change — instead of bailing out with "dirty".
        let base = std::env::temp_dir().join(format!("labshub-variant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let origin = base.join("origin");
        let clone = base.join("clone");
        std::fs::create_dir_all(&origin).unwrap();
        git_in(&origin, &["init", "-b", "main"]);
        git_in(&origin, &["config", "user.email", "t@t.t"]);
        git_in(&origin, &["config", "user.name", "t"]);
        std::fs::write(origin.join("f.txt"), "v1").unwrap();
        git_in(&origin, &["add", "."]);
        git_in(&origin, &["commit", "-m", "v1"]);
        git_in(
            &base,
            &["clone", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        // Simulate a variant: drop the upstream, then dirty the working tree.
        git_in(&clone, &["branch", "--unset-upstream", "main"]);
        std::fs::write(clone.join("f.txt"), "local edit").unwrap();
        // Confirm the upstream is really gone (this is the variant's state).
        let up = std::process::Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
            .current_dir(&clone)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("run git");
        assert!(
            !up.status.success(),
            "upstream should be unset before the sync"
        );
        let git = Git::new("");
        let out = git.sync_repo_keep(&clone, true, None, "variant");
        assert!(out.upstream, "variant must be re-linked to origin/main");
        assert!(out.discarded, "local tracked change must be discarded");
        assert!(!out.dirty, "tree is clean after the reset");
        assert_eq!(out.behind, 0);
        assert_eq!(std::fs::read_to_string(clone.join("f.txt")).unwrap(), "v1");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn gc_runs_on_a_real_repo() {
        let base = std::env::temp_dir().join(format!("labshub-gc-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        git_in(&base, &["init", "-b", "main"]);
        git_in(&base, &["config", "user.email", "t@t.t"]);
        git_in(&base, &["config", "user.name", "t"]);
        std::fs::write(base.join("f.txt"), "v1").unwrap();
        git_in(&base, &["add", "."]);
        git_in(&base, &["commit", "-m", "v1"]);
        let git = Git::new("");
        assert!(git.gc(&base).is_ok());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn root_commit_shared_by_clones_only() {
        let base = std::env::temp_dir().join(format!("labshub-root-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let origin = base.join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git_in(&origin, &["init", "-b", "main"]);
        git_in(&origin, &["config", "user.email", "t@t.t"]);
        git_in(&origin, &["config", "user.name", "t"]);
        std::fs::write(origin.join("f.txt"), "v1").unwrap();
        git_in(&origin, &["add", "."]);
        git_in(&origin, &["commit", "-m", "v1"]);
        std::fs::write(origin.join("f.txt"), "v2").unwrap();
        git_in(&origin, &["commit", "-am", "v2"]);
        let clone = base.join("clone");
        git_in(
            &base,
            &["clone", origin.to_str().unwrap(), clone.to_str().unwrap()],
        );
        let other = base.join("other");
        std::fs::create_dir_all(&other).unwrap();
        git_in(&other, &["init", "-b", "main"]);
        git_in(&other, &["config", "user.email", "t@t.t"]);
        git_in(&other, &["config", "user.name", "t"]);
        std::fs::write(other.join("g.txt"), "x").unwrap();
        git_in(&other, &["add", "."]);
        git_in(&other, &["commit", "-m", "x"]);
        let git = Git::new("");
        let r_origin = git.root_commit(&origin).expect("root of origin");
        assert_eq!(git.root_commit(&clone).as_deref(), Some(r_origin.as_str()));
        assert_ne!(git.root_commit(&other).as_deref(), Some(r_origin.as_str()));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sync_repo_force_resets_dirty_to_upstream() {
        let base = std::env::temp_dir().join(format!("labshub-git-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let origin = base.join("origin");
        let clone = base.join("clone");
        std::fs::create_dir_all(&origin).unwrap();
        git_in(&origin, &["init", "-b", "main"]);
        git_in(&origin, &["config", "user.email", "t@t.t"]);
        git_in(&origin, &["config", "user.name", "t"]);
        std::fs::write(origin.join("f.txt"), "v1").unwrap();
        git_in(&origin, &["add", "."]);
        git_in(&origin, &["commit", "-m", "v1"]);
        let out = std::process::Command::new("git")
            .args([
                "clone",
                origin.to_string_lossy().as_ref(),
                clone.to_string_lossy().as_ref(),
            ])
            .output()
            .expect("clone");
        assert!(out.status.success());
        git_in(&clone, &["config", "user.email", "t@t.t"]);
        git_in(&clone, &["config", "user.name", "t"]);
        // Upstream advances; the clone gains a local tracked edit.
        std::fs::write(origin.join("f.txt"), "v2").unwrap();
        git_in(&origin, &["commit", "-am", "v2"]);
        std::fs::write(clone.join("f.txt"), "local edit").unwrap();

        let git = Git::new("");
        // Cautious mode: dirty blocks the update, edit survives.
        let out = git.sync_repo(&clone, false);
        assert!(!out.updated && out.dirty && !out.discarded && out.behind == 1);
        assert_eq!(
            std::fs::read_to_string(clone.join("f.txt")).unwrap(),
            "local edit"
        );
        // Fetch-only mode: reports the lag, touches nothing.
        let out = git.fetch_state(&clone);
        assert!(!out.updated && out.dirty && !out.discarded && out.behind == 1);
        assert_eq!(
            std::fs::read_to_string(clone.join("f.txt")).unwrap(),
            "local edit"
        );
        // Mirror mode: local edit discarded, copy matches upstream.
        let out = git.sync_repo(&clone, true);
        assert!(out.updated && !out.dirty && out.discarded && out.behind == 0);
        assert_eq!(std::fs::read_to_string(clone.join("f.txt")).unwrap(), "v2");
        // Idempotent afterwards.
        let out = git.sync_repo(&clone, true);
        assert!(!out.updated && !out.discarded && !out.dirty);
        // Lockfile moved upstream → deps flagged stale; a docs-only
        // commit does not flag.
        std::fs::write(origin.join("package-lock.json"), "{}").unwrap();
        git_in(&origin, &["add", "."]);
        git_in(&origin, &["commit", "-m", "lock"]);
        let out = git.sync_repo(&clone, true);
        assert!(out.updated && out.deps_changed);
        assert_eq!(out.new_commits, ["lock"]);
        assert_eq!(out.new_count, 1);
        std::fs::write(origin.join("f.txt"), "v3").unwrap();
        git_in(&origin, &["commit", "-am", "code only"]);
        let out = git.sync_repo(&clone, true);
        assert!(out.updated && !out.deps_changed);
        // Upstream-gone detection: alive now, gone once the
        // remote-tracking ref disappears (branch deleted remotely).
        assert!(!git.upstream_gone(&clone));
        git_in(&clone, &["update-ref", "-d", "refs/remotes/origin/main"]);
        assert!(git.upstream_gone(&clone));
        // Diff between the last two commits: f.txt v2 -> v3.
        let diff = git.diff_numstat(&clone, "HEAD~1", "HEAD").expect("diff");
        assert_eq!(
            diff,
            [NumStat {
                path: "f.txt".to_string(),
                added: Some(1),
                deleted: Some(1),
            }]
        );
        let dtext = git
            .diff_file(&clone, "HEAD~1", "HEAD", "f.txt")
            .expect("diff file");
        assert!(dtext.contains("-v2") && dtext.contains("+v3"), "{dtext}");
        let _ = std::fs::remove_dir_all(&base);
    }
    #[test]
    fn deps_touched_matches_basenames() {
        assert!(deps_touched(&["package-lock.json".to_string()]));
        assert!(deps_touched(&["desktop/Cargo.lock".to_string()]));
        assert!(deps_touched(&[
            "src/main.rs".into(),
            "requirements.txt".into()
        ]));
        assert!(!deps_touched(&[
            "README.md".to_string(),
            "src/lib.rs".into()
        ]));
        assert!(!deps_touched(&[]));
    }

    #[test]
    fn porcelain_names_parse() {
        let out = " M src/main.rs\nM  package.json\nR  old.txt -> new.txt\n";
        assert_eq!(
            parse_porcelain_names(out),
            ["src/main.rs", "package.json", "new.txt"]
        );
        assert!(parse_porcelain_names("").is_empty());
    }
    #[test]
    fn numstat_parse() {
        let out = "12\t3\tsrc/main.rs\n-\t-\timg/logo.png\n0\t7\told.txt\n";
        let v = parse_numstat(out);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].added, Some(12));
        assert_eq!(v[0].deleted, Some(3));
        assert_eq!(v[1].added, None);
        assert_eq!(v[2].path, "old.txt");
        assert!(parse_numstat("").is_empty());
    }
}
