use crate::github::RepoInfo;
use crate::project::Project;
use std::path::PathBuf;

/// Everything background threads report back to the UI thread.
pub enum Msg {
    Scanned(Vec<Project>),
    Repos(Result<Vec<RepoInfo>, String>),
    SyncDone,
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
    },
    Installed {
        id: String,
        result: Result<(), String>,
    },
    Branches {
        id: String,
        branches: Vec<String>,
    },
    CheckedOut {
        id: String,
        result: Result<String, String>,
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
    /// Result of a token diagnostics request (sync or «Проверить»).
    TokenChecked(Result<crate::github::TokenInfo, String>),
    Toast(String),
}
