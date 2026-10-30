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
    pub dirty: bool,
    pub updated: bool,
    /// Commits the upstream still has that this copy lacks (after the
    /// sync attempt: >0 only when dirty or the FF pull failed).
    pub behind: usize,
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

    pub fn clone_repo(&self, url: &str, dest: &Path) -> Result<(), String> {
        let dest_s = crate::util::git_path_string(dest);
        self.run(None, &["clone", url, &dest_s]).map(|_| ())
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

    /// fetch + fast-forward, but only when the working tree is clean.
    /// Local changes are NEVER touched.
    pub fn sync_repo(&self, dir: &Path) -> SyncOutcome {
        let branch = self.current_branch(dir);
        let _ = self.fetch(dir);
        let dirty = !self.is_clean(dir);
        let mut updated = false;
        if !dirty && self.behind_count(dir) > 0 {
            updated = self.pull_ff(dir).is_ok();
        }
        SyncOutcome {
            branch,
            dirty,
            updated,
            behind: self.behind_count(dir),
        }
    }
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
}
