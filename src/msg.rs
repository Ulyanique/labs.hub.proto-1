use crate::project::Project;
use std::path::PathBuf;

/// Everything background threads report back to the UI thread.
pub enum Msg {
    Scanned(Vec<Project>),
    Repos(Result<crate::github::ReposFetch, String>),
    SyncDone,
    /// Sync check-pass progress (copies checked so far / total).
    SyncProgress {
        done: usize,
        total: usize,
    },
    /// A lazy cloud-preview batch finished; pump the next one.
    CloudPreviewBatchDone,
    CloneStarted(String),
    Cloned {
        key: String,
        result: Result<Project, String>,
    },
    Checked {
        id: String,
        updated: bool,
        dirty: bool,
        branch: Option<String>,
        /// Commits the upstream still has that this copy lacks.
        behind: usize,
        /// Local tracked changes/commits were discarded by a forced
        /// reset to the GitHub state.
        discarded: bool,
        /// Insurance patch saved before a forced reset discarded work.
        saved_patch: Option<String>,
        /// The sync changed a dependency manifest/lockfile.
        deps_changed: bool,
        /// Subjects of commits the sync brought in (digest).
        new_commits: Vec<String>,
        /// Total commits brought in.
        new_count: usize,
    },
    Installed {
        id: String,
        result: Result<(), String>,
    },
    /// An extra hub.json command finished (build/test/…).
    CommandDone {
        id: String,
        label: String,
        result: Result<(), String>,
    },
    Branches {
        id: String,
        branches: Vec<String>,
        /// Local branches whose upstream is gone on the remote.
        gone: Vec<String>,
    },
    Commits {
        id: String,
        /// Branch this history belongs to (histories are per-branch).
        branch: String,
        commits: Vec<crate::git::CommitInfo>,
    },
    /// Branch list of a not-yet-cloned repo, fetched from GitHub.
    CloudBranches {
        base: String,
        result: Result<Vec<String>, String>,
    },
    /// (label, bytes) for the shared dependency caches in Settings.
    CacheSizes(Vec<(String, u64)>),
    /// Settings → Диагностика: detected external tools.
    DiagReady(Vec<crate::util::ToolInfo>),
    DirSize {
        id: String,
        bytes: u64,
    },
    ArtifactsCleaned {
        id: String,
        freed: u64,
        names: Vec<String>,
    },
    VariantCreated {
        source: String,
        result: Result<Project, String>,
    },
    Deleted {
        id: String,
        result: Result<(), String>,
    },
    PreviewReady {
        id: String,
        path: PathBuf,
    },
    UrlDetected {
        id: String,
        url: String,
    },
    Exited {
        id: String,
        code: Option<i32>,
        requested: bool,
    },
    /// Self-update check: the reason to (not) update (see `UpdateCheck`).
    UpdateChecked(Result<crate::self_update::UpdateCheck, String>),
    /// Human-readable self-update progress for the Settings window.
    UpdateStatus(String),
    /// New binary built; Ok(path) → hand over to the updater script.
    UpdateBuilt(Result<PathBuf, String>),
    /// Result of a token diagnostics request (sync or «Проверить»).
    TokenChecked(Result<crate::github::TokenInfo, String>),
    /// README text loaded for the built-in viewer.
    ReadmeReady {
        id: String,
        result: Result<String, String>,
    },
    /// Unified diff text of one file between two copies.
    DiffTextReady {
        a: String,
        b: String,
        path: String,
        result: Result<String, String>,
    },
    /// diff --numstat between two copies (ids a → b).
    DiffReady {
        a: String,
        b: String,
        result: Result<Vec<crate::git::NumStat>, String>,
    },
    Toast(String),
    /// Folders dropped onto the window finished copying in (count).
    Dropped(usize),
    /// Store prune worker finished (re-enable the button, refresh sizes).
    StorePruneDone,
    /// A GitHub archive request finished for this repo base.
    ArchivedOnGitHub {
        base: String,
        result: Result<(), String>,
    },
    /// Folder-name collisions from the latest scan:
    /// (folder, root that won, root that was skipped).
    ScanCollisions(Vec<(String, String, String)>),
    /// Full-text content search finished (flat hits: (id, hit);
    /// name_hits: (id, relative path) filename matches).
    ContentSearchDone {
        query: String,
        hits: Vec<(String, crate::util::FileHit)>,
        name_hits: Vec<(String, String)>,
    },
    /// Template generation finished: new repo's (name, clone_url).
    TemplateCreated {
        name: String,
        result: Result<(String, String), String>,
    },
}
