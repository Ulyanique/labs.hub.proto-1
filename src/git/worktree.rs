/// Worktree (variant) operations: add / checkout / remove / prune.
use super::Git;
use std::path::Path;

impl Git {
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
}
