/// Commit / branch / revision / diff queries for a copy.
use super::{
    parse_commits, parse_gone_branches, parse_numstat, parse_porcelain_names, CommitInfo, Git,
    NumStat,
};
use std::path::Path;

impl Git {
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

    pub(crate) fn head_sha(&self, dir: &Path) -> Option<String> {
        self.run(Some(dir), &["rev-parse", "HEAD"])
            .ok()
            .filter(|s| !s.is_empty())
    }

    /// True when the current branch tracks an upstream. Detached
    /// rollback copies ("name@<sha>") have none — they are frozen on
    /// purpose and sync must never reset them.
    pub(crate) fn has_upstream(&self, dir: &Path) -> bool {
        self.run(
            Some(dir),
            &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
        )
        .map(|s| !s.is_empty())
        .unwrap_or(false)
    }

    pub(crate) fn is_ancestor(&self, dir: &Path, anc: &str, desc: &str) -> bool {
        self.run(Some(dir), &["merge-base", "--is-ancestor", anc, desc])
            .is_ok()
    }

    /// Subjects of commits in `from..to`, newest first.
    pub(crate) fn subjects_between(
        &self,
        dir: &Path,
        from: &str,
        to: &str,
        limit: usize,
    ) -> Vec<String> {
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

    pub(crate) fn count_between(&self, dir: &Path, from: &str, to: &str) -> usize {
        let range = format!("{from}..{to}");
        self.run(Some(dir), &["rev-list", "--count", &range])
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }

    /// Tracked files with uncommitted changes.
    pub(crate) fn changed_files(&self, dir: &Path) -> Vec<String> {
        self.run(
            Some(dir),
            &["status", "--porcelain", "--untracked-files=no"],
        )
        .map(|out| parse_porcelain_names(&out))
        .unwrap_or_default()
    }
}
