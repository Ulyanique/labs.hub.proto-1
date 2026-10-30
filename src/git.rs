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

pub struct SyncOutcome {
    pub branch: Option<String>,
    pub dirty: bool,
    pub updated: bool,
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
                    "--format=%(refname:short)",
                    "--sort=-committerdate",
                ],
            )
            .unwrap_or_default();
        parse_branches(&out)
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
        }
    }
}

/// Parse `git branch -a --format=%(refname:short)` output (already sorted
/// by recency): strip the remote prefix, drop HEAD pointers, keep the
/// first (freshest) occurrence of each branch.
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
        if s.is_empty() || s == "origin/HEAD" || s.ends_with("/HEAD") {
            continue;
        }
        let s = s.strip_prefix("origin/").unwrap_or(s).to_string();
        if !v.contains(&s) {
            v.push(s);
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
    fn gone_branches_parse() {
        let out = "main\t\nfeature/x\t[gone]\ndev\t[behind 2]\nold\t[gone]\n";
        assert_eq!(parse_gone_branches(out), ["feature/x", "old"]);
        assert!(parse_gone_branches("").is_empty());
        assert!(parse_gone_branches("main\t\n").is_empty());
    }
}
