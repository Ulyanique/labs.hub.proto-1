/// Clone / fetch / pull / branch-switch / upstream sync for a copy.
use super::{deps_touched, parse_branches, save_discard_patch, Git, SyncOutcome};
use std::path::Path;

impl Git {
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
    pub(crate) fn discard_patch_text(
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
    pub(crate) fn ensure_upstream(&self, dir: &Path) -> bool {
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
