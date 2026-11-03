use crate::config::previews_dir;
use crate::git::Git;
use crate::github::{parse_full_name, RepoInfo};
use crate::util::slug;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Node,
    Deno,
    Bun,
    Static,
    Python,
    Php,
    Ruby,
    Rust,
    Go,
    DotNet,
    Custom,
    Unknown,
}

impl Kind {
    /// All filterable kinds in combo order (no Custom/Unknown tail:
    /// Custom is included, Unknown is the absence of a kind).
    pub const ALL: [Kind; 11] = [
        Kind::Node,
        Kind::Static,
        Kind::Python,
        Kind::Rust,
        Kind::Go,
        Kind::Deno,
        Kind::Bun,
        Kind::Php,
        Kind::Ruby,
        Kind::DotNet,
        Kind::Custom,
    ];

    /// Inverse of label(): persisted filter restore.
    pub fn from_label(label: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.label() == label)
    }

    /// External tools running this stack needs (preflight chips
    /// on the project page; names match detect_tools entries).
    pub fn needed_tools(&self) -> &'static [&'static str] {
        match self {
            Kind::Node => &["node", "npm"],
            Kind::Rust => &["cargo"],
            Kind::Python => &["python"],
            Kind::Go => &["go"],
            Kind::Deno => &["deno"],
            Kind::Bun => &["bun"],
            Kind::Php => &["php"],
            Kind::Ruby => &["ruby"],
            Kind::DotNet => &["dotnet"],
            _ => &[],
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Kind::Node => "Node.js",
            Kind::Deno => "Deno",
            Kind::Bun => "Bun",
            Kind::Static => "HTML / JS",
            Kind::Python => "Python",
            Kind::Php => "PHP",
            Kind::Ruby => "Ruby",
            Kind::Rust => "Rust",
            Kind::Go => "Go",
            Kind::DotNet => ".NET",
            Kind::Custom => "Custom",
            Kind::Unknown => "Project",
        }
    }
}

/// Whether a stack's required external tools are available in the detected
/// environment — the per-project half of the environment health scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolchainStatus {
    /// The stack needs no external tool (static pages, unknown, custom).
    None,
    /// Every required tool is present on PATH.
    Ready,
    /// These required tools are missing from the environment.
    Missing(Vec<&'static str>),
}

/// Cross-check a stack's required tools against the detected environment.
/// A tool counts as present when it was found AND reported a version.
pub fn toolchain_status(kind: Kind, tools: &[crate::util::ToolInfo]) -> ToolchainStatus {
    let needed = kind.needed_tools();
    if needed.is_empty() {
        return ToolchainStatus::None;
    }
    let missing: Vec<&'static str> = needed
        .iter()
        .filter(|name| {
            !tools
                .iter()
                .any(|t| t.name == **name && t.version.is_some())
        })
        .copied()
        .collect();
    if missing.is_empty() {
        ToolchainStatus::Ready
    } else {
        ToolchainStatus::Missing(missing)
    }
}

/// Aggregate, across the local projects, which required tools are missing from
/// the environment and how many local projects each one blocks — the
/// environment half of the health scan (shown in Settings → Диагностика).
pub fn env_missing(tools: &[crate::util::ToolInfo], projects: &[Project]) -> Vec<(String, usize)> {
    let mut map: std::collections::BTreeMap<&'static str, usize> =
        std::collections::BTreeMap::new();
    for p in projects.iter().filter(|p| p.is_local()) {
        match toolchain_status(p.kind, tools) {
            ToolchainStatus::Missing(missing) => {
                for name in missing {
                    *map.entry(name).or_default() += 1;
                }
            }
            ToolchainStatus::Ready | ToolchainStatus::None => {}
        }
    }
    map.into_iter().map(|(n, c)| (n.to_string(), c)).collect()
}

/// A local copy's readiness to run, predicted from metadata alone (no launch):
/// the stack's tools are present AND its dependencies are installed. Drives the
/// gallery "ready-to-run" inference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Readiness {
    /// Tools present and dependencies installed — can run now.
    Ready,
    /// Tools present, but dependencies need installing before the first run.
    NeedsInstall,
    /// The stack requires external tools that are not installed.
    MissingTools,
}

/// Predict whether a local copy can run right now, purely from its metadata
/// (kind + on-disk dependency artifacts + the detected environment). Stacks
/// with no external tools (static pages) are simply `Ready`; `Custom`/`Unknown`
/// stacks have no inferable readiness.
pub fn run_readiness(p: &Project, tools: &[crate::util::ToolInfo]) -> Option<Readiness> {
    if !p.is_local() || p.kind == Kind::Custom || p.kind == Kind::Unknown {
        return None;
    }
    match toolchain_status(p.kind, tools) {
        ToolchainStatus::Missing(_) => return Some(Readiness::MissingTools),
        ToolchainStatus::Ready | ToolchainStatus::None => {}
    }
    let root = p.path.as_deref()?;
    let (marker, artifact) = match p.kind {
        Kind::Node => ("package.json", "node_modules"),
        Kind::Deno | Kind::Bun => ("deno.json", "node_modules"),
        Kind::Rust => ("Cargo.toml", "target"),
        Kind::Go => ("go.mod", "go.sum"),
        Kind::Php => ("composer.json", "vendor"),
        Kind::Ruby => ("Gemfile", "vendor"),
        Kind::Python => ("requirements.txt", ".venv"),
        _ => return Some(Readiness::Ready),
    };
    if !root.join(marker).is_file() {
        // No dependency manifest for this kind: nothing to install.
        return Some(Readiness::Ready);
    }
    if root.join(artifact).exists() {
        Some(Readiness::Ready)
    } else {
        Some(Readiness::NeedsInstall)
    }
}

/// Aggregate "insight" over the collection: which local copies are waiting on
/// an update, which have uncommitted changes, and which look abandoned. Drives
/// the Settings → Диагностика project summary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InsightStats {
    pub local_copies: usize,
    /// Copies with an upstream commit they lack (behind > 0).
    pub need_update: Vec<String>,
    /// Copies with local uncommitted changes.
    pub dirty: Vec<String>,
    /// (copy id, days since last activity) for copies untouched for a while.
    pub stale: Vec<(String, i64)>,
}

/// Compute the collection insight from the project list and the current epoch
/// seconds. Pure (harness-testable): no network or filesystem beyond what the
/// `Project` fields already carry. ("Needs install" is shown per-copy by the
/// gallery's ready-to-run inference, so it is not re-aggregated here.)
pub fn project_insights(projects: &[Project], now: i64) -> InsightStats {
    let mut s = InsightStats::default();
    const STALE_SECS: i64 = 14 * 24 * 3600;
    let local: Vec<&Project> = projects.iter().filter(|p| p.is_local()).collect();
    s.local_copies = local.len();
    for p in &local {
        if p.behind > 0 {
            s.need_update.push(p.id.clone());
        }
        if p.dirty {
            s.dirty.push(p.id.clone());
        }
        if let Some(ts) = p.last_commit_ts {
            let age = now.saturating_sub(ts);
            if age >= STALE_SECS {
                s.stale.push((p.id.clone(), age / (24 * 3600)));
            }
        }
    }
    s
}

#[derive(Clone, PartialEq)]
pub enum State {
    Idle,
    Busy(&'static str),
    Error(String),
}

/// One extra named shell command from hub.json ("commands" list):
/// one-shot jobs like build/test/lint, run with logs like installs.
#[derive(Clone, Default, Deserialize)]
pub struct HubCommand {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub run: String,
}

/// Optional per-project override file: `hub.json` in the project root.
/// Every field is optional:
/// { "name": "...", "run": "...", "install": "...", "port": 3000,
///   "path": "/admin", "root": "public",
///   "env": { "DEBUG": "1", "ORIGIN": "http://127.0.0.1:{port}" } }
/// Plus "commands": [{ "name": "Тесты", "run": "npm test" }] — extra
/// one-shot commands offered in the card's context menu.
#[derive(Clone, Default, Deserialize)]
pub struct HubFile {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub install: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    /// Extra path appended to the URL when opening in the browser.
    #[serde(default)]
    pub path: Option<String>,
    /// Subfolder to serve for static projects.
    #[serde(default)]
    pub root: Option<String>,
    /// Extra environment variables for the server process.
    /// `{port}` inside a value is replaced with the assigned port.
    #[serde(default)]
    pub env: Option<std::collections::BTreeMap<String, String>>,
    /// Extra named one-shot commands (context menu «Команды»).
    #[serde(default)]
    pub commands: Vec<HubCommand>,
}

pub struct Project {
    /// Folder name for local projects, repo name for cloud ones.
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub path: Option<PathBuf>,
    pub repo: Option<RepoInfo>,
    pub repo_full_name: Option<String>,
    pub kind: Kind,
    pub language: Option<String>,
    pub branch: Option<String>,
    pub dirty: bool,
    /// Commits the upstream has that this copy lacks ("update
    /// available" badge). Refreshed by every sync/pull check.
    pub behind: usize,
    /// This copy's branch was deleted on the remote (upstream gone
    /// after fetch --prune). Computed at scan time.
    pub upstream_gone: bool,
    /// A sync changed a dependency manifest/lockfile after the last
    /// install — the next run reinstalls dependencies first.
    pub deps_stale: bool,
    /// HEAD does not resolve (empty or damaged repository; detached
    /// rollback copies resolve fine and are not flagged).
    pub git_broken: bool,
    /// Some(base folder name) if this folder is a "name@branch" variant.
    pub variant_of: Option<String>,
    pub is_git: bool,
    pub hub: HubFile,
    /// Newest activity we know of: local HEAD commit or GitHub pushed_at.
    pub last_commit_ts: Option<i64>,
    /// Root commit hash (duplicate-repo detection), local git copies only.
    pub root_commit: Option<String>,
    pub state: State,
    pub preview_path: Option<PathBuf>,
}

impl Project {
    pub fn is_local(&self) -> bool {
        self.path.is_some()
    }

    /// Gallery stack filter: detected kind for local projects; for
    /// cloud ones (nothing detected yet) fall back to the GitHub
    /// language for the unambiguous stacks.
    pub fn matches_kind(&self, k: Kind) -> bool {
        if self.kind != Kind::Unknown {
            return self.kind == k;
        }
        matches!(
            (k, self.language.as_deref()),
            (Kind::Rust, Some("Rust"))
                | (Kind::Python, Some("Python"))
                | (Kind::Go, Some("Go"))
                | (Kind::Node, Some("JavaScript" | "TypeScript"))
        )
    }

    pub fn display_language(&self) -> String {
        if self.kind != Kind::Unknown {
            return self.kind.label().to_string();
        }
        self.language
            .clone()
            .unwrap_or_else(|| "Project".to_string())
    }

    pub fn folder_name(&self) -> Option<String> {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
    }
}

// ---------------------------------------------------------------------------
// Scanning / detection
// ---------------------------------------------------------------------------

const PREVIEW_FILES: &[&str] = &[
    "preview.png",
    "preview.jpg",
    "screenshot.png",
    "screenshot.jpg",
    ".github/preview.png",
    "docs/preview.png",
    "docs/screenshot.png",
    "assets/preview.png",
    "assets/screenshot.png",
];

pub fn has_own_preview(root: &Path) -> bool {
    PREVIEW_FILES.iter().any(|f| root.join(f).is_file()) || readme_preview(root).is_some()
}

/// Image targets referenced from a README, in order of appearance
/// (markdown `![..](..)` and HTML `<img src=..>`), remote included.
/// Badge/counter images and formats we cannot decode (SVG…) are
/// skipped: READMEs lead with them, shadowing the real screenshot.
pub fn readme_image_targets(text: &str) -> Vec<String> {
    let mut found: Vec<(usize, String)> = Vec::new();
    // Markdown images
    let mut from = 0;
    while let Some(pos) = text[from..].find("![") {
        let start = from + pos;
        let Some(close) = text[start..].find("](") else {
            break;
        };
        let target_start = start + close + 2;
        let Some(end) = text[target_start..].find(')') else {
            break;
        };
        let raw = text[target_start..target_start + end].trim();
        // Strip an optional "title" part and <...> wrapping.
        let raw = raw.trim_start_matches('<').trim_end_matches('>');
        let target = raw.split_whitespace().next().unwrap_or("");
        if !target.is_empty() {
            found.push((start, target.to_string()));
        }
        from = target_start + end + 1;
        if found.len() >= 16 {
            break;
        }
    }
    // HTML images
    let lower = text.to_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("<img") {
        let tag_start = from + pos;
        let Some(src_pos) = lower[tag_start..].find("src") else {
            break;
        };
        let after = tag_start + src_pos + 3;
        let rest = &text[after.min(text.len())..];
        let rest = rest.trim_start().trim_start_matches('=').trim_start();
        let quote = rest.chars().next();
        if let Some(q @ ('"' | '\'')) = quote {
            if let Some(end) = rest[1..].find(q) {
                found.push((tag_start, rest[1..1 + end].to_string()));
            }
        }
        from = after;
        if found.len() >= 16 {
            break;
        }
    }
    found.sort_by_key(|f| f.0);
    found
        .into_iter()
        .map(|f| f.1)
        .filter(|t| !is_badge_target(t))
        .collect()
}

/// CI badges, view counters and images our decoder cannot handle
/// (SVG/GIF/WebP/…) — useless as previews.
fn is_badge_target(target: &str) -> bool {
    let low = target.to_lowercase();
    const MARKERS: [&str; 12] = [
        "shields.io",
        "badgen",
        "forthebadge",
        "badge",
        "travis-ci",
        "codecov",
        "coveralls",
        "appveyor",
        "circleci",
        "/actions/workflows/",
        "komarev.com",
        "hits.seeyoufarm",
    ];
    if MARKERS.iter().any(|m| low.contains(m)) {
        return true;
    }
    let path = low.split(['?', '#']).next().unwrap_or("");
    [".svg", ".gif", ".webp", ".ico", ".avif", ".bmp"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

/// True for targets that point at a local file inside the repo.
fn is_local_target(s: &str) -> bool {
    let low = s.to_lowercase();
    !low.starts_with("http://")
        && !low.starts_with("https://")
        && !low.starts_with("//")
        && !low.starts_with("data:")
        && !s.starts_with('/')
}

/// Cached auto/cloud preview for a project id, if present on disk.
pub fn cached_preview(id: &str) -> Option<PathBuf> {
    for ext in ["png", "jpg"] {
        let p = previews_dir().join(format!("{}.{ext}", slug(id)));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// First existing PNG/JPEG referenced from the project's README.
fn readme_preview(root: &Path) -> Option<PathBuf> {
    use std::io::Read;
    let mut text: Option<String> = None;
    for name in [
        "README.md",
        "readme.md",
        "README.MD",
        "Readme.md",
        "README.markdown",
    ] {
        let path = root.join(name);
        if let Ok(mut f) = std::fs::File::open(&path) {
            let mut buf = String::new();
            if f.by_ref().take(1 << 18).read_to_string(&mut buf).is_ok() {
                text = Some(buf);
                break;
            }
        }
    }
    let text = text?;
    for cand in readme_image_targets(&text)
        .into_iter()
        .filter(|s| is_local_target(s))
    {
        let clean = cand
            .split(['#', '?'])
            .next()
            .unwrap_or("")
            .replace("%20", " ");
        if clean.is_empty() {
            continue;
        }
        let low = clean.to_lowercase();
        if !(low.ends_with(".png") || low.ends_with(".jpg") || low.ends_with(".jpeg")) {
            continue;
        }
        let p = root.join(&clean);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Preview priority: preview file in the repo > first README image >
/// auto-screenshot cache.
pub fn resolve_preview(id: &str, root: &Path) -> Option<PathBuf> {
    for cand in PREVIEW_FILES {
        let p = root.join(cand);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(p) = readme_preview(root) {
        return Some(p);
    }
    cached_preview(id)
}

/// Rebuildable heavy folders a project can regenerate on demand.
/// Cleaning them frees disk; the next run reinstalls what's needed.
pub const ARTIFACT_DIRS: [&str; 7] = [
    "node_modules",
    "target",
    "target-update",
    ".next",
    ".turbo",
    "dist",
    "build",
];

pub fn artifact_dirs(root: &Path) -> Vec<PathBuf> {
    ARTIFACT_DIRS
        .iter()
        .map(|d| root.join(d))
        .filter(|d| d.is_dir())
        .collect()
}

/// Delete artifact folders; returns (bytes freed, folder names removed).
pub fn clean_artifacts(root: &Path) -> (u64, Vec<String>) {
    let mut freed = 0u64;
    let mut names = Vec::new();
    for dir in artifact_dirs(root) {
        let size = crate::util::dir_size(&dir);
        if std::fs::remove_dir_all(&dir).is_ok() {
            freed += size;
            if let Some(n) = dir.file_name() {
                names.push(n.to_string_lossy().to_string());
            }
        }
    }
    (freed, names)
}

pub fn scan_dir(dir: &Path, git: &Git) -> Vec<Project> {
    let mut out = Vec::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return out,
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        paths.push(p);
    }
    paths.sort();
    // Loading a project runs several git processes; with hundreds of
    // folders that is the slowest part of startup — fan out.
    let workers = crate::util::worker_count().min(paths.len().max(1));
    if workers <= 1 {
        for p in paths {
            out.push(load_local(p, git));
        }
        return out;
    }
    let chunk = paths.len().div_ceil(workers);
    let parts: Vec<Vec<Project>> = std::thread::scope(|s| {
        let mut handles = Vec::new();
        for part in paths.chunks(chunk) {
            handles.push(s.spawn(move || {
                part.iter()
                    .map(|p| load_local(p.clone(), git))
                    .collect::<Vec<Project>>()
            }));
        }
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    for part in parts {
        out.extend(part);
    }
    out
}

pub fn load_local(path: PathBuf, git: &Git) -> Project {
    let folder = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let (kind, hub) = detect(&path);
    let is_git = Git::is_repo(&path);
    let branch = if is_git {
        git.current_branch(&path)
    } else {
        None
    };
    let last_commit_ts = if is_git {
        git.last_commit_ts(&path)
    } else {
        None
    };
    let root_commit = if is_git { git.root_commit(&path) } else { None };
    // From the last fetched refs — refreshed properly by the next sync.
    let behind = if is_git { git.behind_count(&path) } else { 0 };
    let upstream_gone = is_git && git.upstream_gone(&path);
    let git_broken = is_git && branch.is_none() && git.rev_parse(&path, "HEAD").is_none();
    let repo_full_name = if is_git {
        git.remote_url(&path).and_then(|u| parse_full_name(&u))
    } else {
        None
    };
    let variant_of = folder.split_once('@').map(|(a, _)| a.to_string());
    let name = hub.name.clone().unwrap_or_else(|| folder.clone());
    let preview_path = resolve_preview(&folder, &path);
    Project {
        id: folder,
        name,
        description: None,
        path: Some(path),
        repo: None,
        repo_full_name,
        kind,
        language: None,
        branch,
        dirty: false,
        behind,
        upstream_gone,
        deps_stale: false,
        git_broken,
        variant_of,
        is_git,
        hub,
        last_commit_ts,
        root_commit,
        state: State::Idle,
        preview_path,
    }
}

pub fn detect(path: &Path) -> (Kind, HubFile) {
    let hub = read_hub_file(path);
    // Runtime markers (Deno/Bun/Laravel) win over a bare package.json:
    // those projects often ship one for tooling compatibility.
    let kind = if path.join("deno.json").is_file() || path.join("deno.jsonc").is_file() {
        Kind::Deno
    } else if path.join("bun.lockb").is_file()
        || path.join("bun.lock").is_file()
        || path.join("bunfig.toml").is_file()
    {
        Kind::Bun
    } else if path.join("artisan").is_file() {
        Kind::Php // Laravel (its package.json is only the frontend)
    } else if path.join("package.json").is_file() {
        Kind::Node
    } else if path.join("composer.json").is_file() {
        Kind::Php
    } else if find_dotnet_project(path).is_some() {
        Kind::DotNet
    } else if path.join("Gemfile").is_file() {
        Kind::Ruby
    } else if path.join("Cargo.toml").is_file() {
        Kind::Rust
    } else if path.join("go.mod").is_file() {
        Kind::Go
    } else if is_python(path) {
        Kind::Python
    } else if static_root(path, &hub).is_some() {
        Kind::Static
    } else if hub.run.is_some() {
        Kind::Custom
    } else {
        Kind::Unknown
    };
    (kind, hub)
}

/// First .NET project file (*.csproj / *.fsproj / *.vbproj) in the root.
/// Returns the bare file name (plans run with cwd = project root).
fn find_dotnet_project(root: &Path) -> Option<String> {
    let mut names: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_file() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            if lower.ends_with(".csproj")
                || lower.ends_with(".fsproj")
                || lower.ends_with(".vbproj")
            {
                names.push(name);
            }
        }
    }
    names.sort();
    names.into_iter().next()
}

fn is_python(path: &Path) -> bool {
    [
        "requirements.txt",
        "pyproject.toml",
        "main.py",
        "app.py",
        "server.py",
        "run.py",
        "manage.py",
    ]
    .iter()
    .any(|f| path.join(f).is_file())
}

pub fn static_root(path: &Path, hub: &HubFile) -> Option<PathBuf> {
    if let Some(r) = &hub.root {
        let p = path.join(r);
        if p.join("index.html").is_file() {
            return Some(p);
        }
    }
    for cand in ["", "public", "dist", "build", "www", "site"] {
        let p = if cand.is_empty() {
            path.to_path_buf()
        } else {
            path.join(cand)
        };
        if p.join("index.html").is_file() {
            return Some(p);
        }
    }
    None
}

fn read_hub_file(path: &Path) -> HubFile {
    if let Ok(txt) = std::fs::read_to_string(path.join("hub.json")) {
        if let Ok(h) = serde_json::from_str::<HubFile>(&txt) {
            return h;
        }
    }
    HubFile::default()
}

// ---------------------------------------------------------------------------
// Run plans
// ---------------------------------------------------------------------------

pub(crate) mod plans;

// Run plans (per-stack build/run/install) live in `plans`; the public

// API is re-exported here so `crate::project::{build_plans, Plans, …}`

// keeps working.
pub use plans::{build_plans, CmdSpec, InstallAuto, ServerPlan};

#[cfg(test)]
mod tests {
    use super::plans::*;
    use super::*;
    use crate::config::Config;
    use crate::util::exe_exists;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// Create a unique temp dir with the given relative files.
    #[test]
    fn pick_pm_respects_learned_npm_fallback() {
        let dir = tmp_proj(&[("pnpm-lock.yaml", ""), ("package.json", "{}")]);
        let mut cfg = Config::default();
        assert_eq!(pick_pm(&dir, &cfg), "pnpm");
        let base = dir.file_name().unwrap().to_string_lossy().to_string();
        cfg.npm_fallback.push(base);
        assert_eq!(pick_pm(&dir, &cfg), "npm");
        // An explicit user choice still wins over the learned fallback.
        cfg.package_manager = "pnpm".into();
        assert_eq!(pick_pm(&dir, &cfg), "pnpm");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pm_for_npm_lock_policy() {
        assert_eq!(pm_for_npm_lock(false, true, true), "npm");
        assert_eq!(pm_for_npm_lock(true, true, false), "pnpm");
        assert_eq!(pm_for_npm_lock(true, false, true), "corepack");
        assert_eq!(pm_for_npm_lock(true, false, false), "npm");
    }

    #[test]
    fn node_install_spec_shapes() {
        let shared = std::path::Path::new("/s");
        // npm: plain install, no store flags.
        match node_install_spec("npm", vec![], false, false, shared) {
            CmdSpec::Args(pm, args) => {
                assert_eq!(pm, "npm");
                assert_eq!(args.len(), 1);
                assert_eq!(args[0], "install");
            }
            _ => panic!("npm spec must be Args"),
        }
        // pnpm: --store-dir into the shared root.
        match node_install_spec("pnpm", vec![], true, false, shared) {
            CmdSpec::Args(pm, args) => {
                assert_eq!(pm, "pnpm");
                assert!(args.iter().any(|a| a == "--store-dir"));
                assert!(args.iter().any(|a| a.ends_with("pnpm-store")));
            }
            _ => panic!("pnpm spec must be Args"),
        }
        // import path (plain pnpm and via corepack): one shell line
        // converting the npm lockfile first.
        match node_install_spec("pnpm", vec![], true, true, shared) {
            CmdSpec::Shell(s) => {
                assert!(s.starts_with("pnpm import"), "{s}");
                assert!(s.contains("--store-dir"), "{s}");
            }
            _ => panic!("import spec must be Shell"),
        }
        match node_install_spec("corepack", vec!["pnpm".into()], true, true, shared) {
            CmdSpec::Shell(s) => assert!(s.starts_with("corepack pnpm import"), "{s}"),
            _ => panic!("corepack import spec must be Shell"),
        }
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn rust_shared_target_env() {
        let dir = tmp_proj(&[
            ("Cargo.toml", "[package]\nname=\"t\"\nversion=\"0.1.0\"\n"),
            ("src/main.rs", "fn main() {}"),
        ]);
        let mut p = load_local(dir.clone(), &crate::git::Git::new(""));
        p.kind = Kind::Rust;
        let shared = std::path::Path::new("/s");
        let mut cfg = Config::default();
        cfg.shared_rust_target = false;
        let plans = build_plans(&p, &cfg, shared, 4000).unwrap();
        assert!(plans.env.iter().all(|(k, _)| k != "CARGO_TARGET_DIR"));
        cfg.shared_rust_target = true;
        let plans = build_plans(&p, &cfg, shared, 4000).unwrap();
        let target = &plans
            .env
            .iter()
            .find(|(k, _)| k == "CARGO_TARGET_DIR")
            .expect("CARGO_TARGET_DIR set")
            .1;
        assert!(target.contains("cargo-target"), "{target}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn python_install_uses_shared_cache() {
        let dir = tmp_proj(&[
            ("requirements.txt", "flask\n"),
            ("main.py", "print('hi')\n"),
        ]);
        let mut p = load_local(dir.clone(), &crate::git::Git::new(""));
        p.kind = Kind::Python;
        let cfg = Config::default();
        let plans = build_plans(&p, &cfg, std::path::Path::new("/s"), 4000).unwrap();
        let joined = match &plans.install {
            Some(CmdSpec::Shell(s)) => s.clone(),
            Some(CmdSpec::Args(exe, args)) => format!("{exe} {}", args.join(" ")),
            None => String::new(),
        };
        assert!(joined.contains("--cache-dir"), "{joined}");
        assert!(
            joined.contains("pip-cache") || joined.contains("uv-cache"),
            "{joined}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_override_beats_hub_and_detection() {
        let dir = tmp_proj(&[
            ("package.json", "{\"scripts\":{\"dev\":\"vite\"}}"),
            ("hub.json", "{\"env\":{\"K\":\"hub\"}}"),
        ]);
        let p = proj_at(&dir);
        let base = dir.file_name().unwrap().to_string_lossy().to_string();
        let mut cfg = Config::default();
        cfg.overrides.insert(
            base,
            crate::config::RunOverride {
                run: Some("my cmd".into()),
                install: Some("my inst".into()),
                port: None,
                env: [("K".to_string(), "ov".to_string())].into_iter().collect(),
            },
        );
        let plans = build_plans(&p, &cfg, &dir, 4321).expect("plans");
        match &plans.server {
            ServerPlan::Cmd(CmdSpec::Shell(s)) => assert_eq!(s, "my cmd"),
            _ => panic!("override run must win"),
        }
        assert!(matches!(&plans.install, Some(CmdSpec::Shell(s)) if s == "my inst"));
        // Override env is appended after hub.env: last value wins.
        let last_k = plans
            .env
            .iter()
            .rev()
            .find(|(k, _)| k == "K")
            .map(|(_, v)| v.as_str());
        assert_eq!(last_k, Some("ov"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kind_label_roundtrip() {
        for k in Kind::ALL {
            assert_eq!(Kind::from_label(k.label()), Some(k));
        }
        assert_eq!(Kind::from_label("нет такого"), None);
    }

    fn ti(name: &'static str, found: bool) -> crate::util::ToolInfo {
        crate::util::ToolInfo {
            name,
            version: if found { Some("1.0.0".into()) } else { None },
        }
    }

    #[test]
    fn toolchain_status_ready_missing_none() {
        // All required tools present → Ready.
        let tools = vec![ti("node", true), ti("npm", true), ti("cargo", true)];
        assert_eq!(toolchain_status(Kind::Node, &tools), ToolchainStatus::Ready);
        assert_eq!(toolchain_status(Kind::Rust, &tools), ToolchainStatus::Ready);
        // A required tool is absent → Missing (names only, no versions).
        let tools = vec![ti("node", true)];
        assert_eq!(
            toolchain_status(Kind::Node, &tools),
            ToolchainStatus::Missing(vec!["npm"])
        );
        // Stacks that need no external tool → None.
        assert_eq!(toolchain_status(Kind::Static, &[]), ToolchainStatus::None);
        assert_eq!(toolchain_status(Kind::Unknown, &[]), ToolchainStatus::None);
        // A tool on PATH that failed --version (no version) still counts as missing.
        let tools = vec![ti("node", false), ti("npm", true)];
        assert_eq!(
            toolchain_status(Kind::Node, &tools),
            ToolchainStatus::Missing(vec!["node"])
        );
    }

    #[test]
    fn env_missing_aggregates_across_local_projects() {
        let dir = tmp_proj(&[("package.json", "{}")]);
        let mut n1 = proj_at(&dir);
        n1.kind = Kind::Node;
        let mut n2 = proj_at(&dir.clone());
        n2.kind = Kind::Node;
        let mut r1 = proj_at(&dir.clone());
        r1.kind = Kind::Rust;
        let mut s1 = proj_at(&dir.clone());
        s1.kind = Kind::Static;
        s1.path = None; // cloud project → must be ignored
                        // node present, npm + cargo missing.
        let tools = vec![ti("node", true), ti("npm", false), ti("cargo", false)];
        let m = env_missing(&tools, &[n1, n2, r1, s1]);
        assert_eq!(m, vec![("cargo".to_string(), 1), ("npm".to_string(), 2)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_readiness_infers_from_metadata() {
        let tools = vec![ti("node", true), ti("npm", true), ti("cargo", true)];
        // Node project, dependencies not installed yet → NeedsInstall.
        let dir = tmp_proj(&[("package.json", "{}")]);
        let p = proj_at(&dir);
        assert_eq!(run_readiness(&p, &tools), Some(Readiness::NeedsInstall));
        let _ = std::fs::remove_dir_all(&dir);
        // Same project with node_modules present → Ready.
        let dir = tmp_proj(&[("package.json", "{}"), ("node_modules/x.js", "")]);
        let p = proj_at(&dir);
        assert_eq!(run_readiness(&p, &tools), Some(Readiness::Ready));
        let _ = std::fs::remove_dir_all(&dir);
        // A required tool is missing → MissingTools (regardless of deps).
        let tools_no_node = vec![ti("npm", true), ti("cargo", true)];
        let dir = tmp_proj(&[("package.json", "{}")]);
        let p = proj_at(&dir);
        assert_eq!(
            run_readiness(&p, &tools_no_node),
            Some(Readiness::MissingTools)
        );
        let _ = std::fs::remove_dir_all(&dir);
        // Static needs no external tool → Ready; cloud / custom → None.
        let dir = tmp_proj(&[("index.html", "<html>")]);
        let mut s = proj_at(&dir);
        s.kind = Kind::Static;
        assert_eq!(run_readiness(&s, &[]), Some(Readiness::Ready));
        s.path = None;
        assert_eq!(run_readiness(&s, &[]), None);
        let mut c = proj_at(&dir);
        c.kind = Kind::Custom;
        assert_eq!(run_readiness(&c, &[]), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn with_state(
        mut p: Project,
        id: &str,
        dirty: bool,
        behind: usize,
        ts: Option<i64>,
    ) -> Project {
        p.id = id.to_string();
        p.dirty = dirty;
        p.behind = behind;
        p.last_commit_ts = ts;
        p
    }

    #[test]
    fn project_insights_aggregates_collection() {
        let dir = tmp_proj(&[("package.json", "{}")]);
        let now = 3_000_000;
        // a: local, behind, fresh (activity 100s ago) → needs update, not stale.
        let a = with_state(proj_at(&dir), "a", false, 3, Some(now - 100));
        // b: local, dirty, old (age 2,999,800s ≈ 34 days) → dirty AND stale.
        let b = with_state(proj_at(&dir.clone()), "b", true, 0, Some(200));
        let mut c = with_state(proj_at(&dir.clone()), "c", true, 2, Some(now - 50)); // cloud
        c.path = None;
        let s = project_insights(&[a, b, c], now);
        assert_eq!(s.local_copies, 2);
        assert_eq!(s.need_update, ["a".to_string()]);
        assert_eq!(s.dirty, ["b".to_string()]);
        assert_eq!(s.stale, [("b".to_string(), 34)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tmp_proj(files: &[(&str, &str)]) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("labshub-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (rel, content) in files {
            let p = dir.join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&p, content).unwrap();
        }
        dir
    }

    fn kind_of(files: &[(&str, &str)]) -> Kind {
        let dir = tmp_proj(files);
        let (kind, _) = detect(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        kind
    }

    #[test]
    fn detects_by_marker_files() {
        assert_eq!(kind_of(&[("package.json", "{}")]), Kind::Node);
        assert_eq!(kind_of(&[("Cargo.toml", "")]), Kind::Rust);
        assert_eq!(kind_of(&[("go.mod", "")]), Kind::Go);
        assert_eq!(kind_of(&[("requirements.txt", "")]), Kind::Python);
        assert_eq!(kind_of(&[("main.py", "")]), Kind::Python);
        assert_eq!(kind_of(&[("index.html", "<html>")]), Kind::Static);
        assert_eq!(kind_of(&[]), Kind::Unknown);
    }

    #[test]
    fn node_wins_over_rust() {
        // package.json has priority (hybrid repos are usually JS-driven).
        assert_eq!(
            kind_of(&[("package.json", "{}"), ("Cargo.toml", "")]),
            Kind::Node
        );
    }

    #[test]
    fn static_in_subfolder() {
        assert_eq!(kind_of(&[("public/index.html", "")]), Kind::Static);
        assert_eq!(kind_of(&[("dist/index.html", "")]), Kind::Static);
    }

    #[test]
    fn hub_json_custom_run() {
        assert_eq!(
            kind_of(&[("hub.json", r#"{"run": "make serve"}"#)]),
            Kind::Custom
        );
    }

    #[test]
    fn hub_json_root_override() {
        let dir = tmp_proj(&[("hub.json", r#"{"root": "web"}"#), ("web/index.html", "")]);
        let (kind, hub) = detect(&dir);
        assert_eq!(kind, Kind::Static);
        assert_eq!(hub.root.as_deref(), Some("web"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_hub_json_ignored() {
        assert_eq!(
            kind_of(&[("hub.json", "not json"), ("index.html", "")]),
            Kind::Static
        );
    }

    #[test]
    fn detects_new_kinds() {
        assert_eq!(kind_of(&[("deno.json", "{}")]), Kind::Deno);
        assert_eq!(kind_of(&[("deno.jsonc", "{}")]), Kind::Deno);
        assert_eq!(kind_of(&[("bunfig.toml", "")]), Kind::Bun);
        assert_eq!(
            kind_of(&[("package.json", "{}"), ("bun.lockb", "")]),
            Kind::Bun
        );
        assert_eq!(kind_of(&[("composer.json", "{}")]), Kind::Php);
        // Laravel: artisan wins over the frontend-only package.json.
        assert_eq!(
            kind_of(&[("artisan", ""), ("package.json", "{}")]),
            Kind::Php
        );
        assert_eq!(kind_of(&[("App.csproj", "<Project/>")]), Kind::DotNet);
        assert_eq!(kind_of(&[("Gemfile", "")]), Kind::Ruby);
    }

    #[test]
    fn deno_wins_over_node() {
        assert_eq!(
            kind_of(&[("deno.json", "{}"), ("package.json", "{}")]),
            Kind::Deno
        );
    }

    // -- plan building ----------------------------------------------------

    fn proj_at(dir: &Path) -> Project {
        let (kind, hub) = detect(dir);
        Project {
            id: "t".into(),
            name: "t".into(),
            description: None,
            path: Some(dir.to_path_buf()),
            repo: None,
            repo_full_name: None,
            kind,
            language: None,
            branch: None,
            dirty: false,
            behind: 0,
            upstream_gone: false,
            deps_stale: false,
            git_broken: false,
            variant_of: None,
            is_git: false,
            hub,
            last_commit_ts: None,
            root_commit: None,
            state: State::Idle,
            preview_path: None,
        }
    }

    fn plans_of(files: &[(&str, &str)]) -> (PathBuf, Plans) {
        let dir = tmp_proj(files);
        let p = proj_at(&dir);
        let plans = build_plans(&p, &Config::default(), &dir, 4321).expect("plans");
        (dir, plans)
    }

    fn args_of(spec: &CmdSpec) -> (String, Vec<String>) {
        match spec {
            CmdSpec::Args(prog, args) => (prog.clone(), args.clone()),
            CmdSpec::Shell(s) => panic!("expected Args, got Shell({s})"),
        }
    }

    fn server_args(plans: &Plans) -> (String, Vec<String>) {
        match &plans.server {
            ServerPlan::Cmd(spec) => args_of(spec),
            ServerPlan::Static(_) => panic!("expected Cmd server plan"),
        }
    }

    #[test]
    fn deno_task_and_entry_plans() {
        let (dir, plans) =
            plans_of(&[("deno.json", r#"{"tasks": {"dev": "deno run -A main.ts"}}"#)]);
        assert_eq!(
            server_args(&plans),
            ("Deno".to_lowercase(), vec!["task".into(), "dev".into()])
        );
        let _ = std::fs::remove_dir_all(&dir);

        let (dir, plans) = plans_of(&[("deno.json", "{}"), ("main.ts", "")]);
        let (prog, args) = server_args(&plans);
        assert_eq!(prog, "deno");
        assert_eq!(args, vec!["run".to_string(), "-A".into(), "main.ts".into()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bun_entry_fallback_without_package_json() {
        let (dir, plans) = plans_of(&[("bunfig.toml", ""), ("index.ts", "")]);
        let (prog, args) = server_args(&plans);
        assert_eq!(prog, "bun");
        assert_eq!(args, vec!["run".to_string(), "index.ts".into()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn php_plans_builtin_server_and_laravel() {
        let (dir, plans) = plans_of(&[("composer.json", "{}"), ("public/index.php", "")]);
        let (prog, args) = server_args(&plans);
        assert_eq!(prog, "php");
        assert!(args.iter().any(|a| a == "127.0.0.1:4321"));
        assert!(args.windows(2).any(|w| w == ["-t", "public"]));
        let inst = plans.install.as_ref().expect("composer install");
        assert_eq!(args_of(inst).0, "composer");
        let _ = std::fs::remove_dir_all(&dir);

        let (dir, plans) = plans_of(&[("artisan", ""), ("composer.json", "{}")]);
        let (_, args) = server_args(&plans);
        assert!(args.iter().any(|a| a == "artisan"));
        assert!(args.iter().any(|a| a == "--port=4321"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ruby_plans_rails() {
        let (dir, plans) = plans_of(&[("Gemfile", ""), ("bin/rails", "")]);
        let (prog, args) = server_args(&plans);
        assert_eq!(prog, "bundle");
        assert!(args.windows(3).any(|w| w == ["exec", "rails", "server"]));
        assert!(args.windows(2).any(|w| w == ["-p", "4321"]));
        let inst = plans.install.as_ref().expect("bundle install");
        assert_eq!(args_of(inst), ("bundle".into(), vec!["install".into()]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dotnet_plans_set_urls_env() {
        let (dir, plans) = plans_of(&[("App.csproj", "<Project/>")]);
        let (prog, args) = server_args(&plans);
        assert_eq!(prog, "dotnet");
        assert!(args.windows(2).any(|w| w == ["--project", "App.csproj"]));
        assert!(plans
            .env
            .iter()
            .any(|(k, v)| k == "ASPNETCORE_URLS" && v == "http://127.0.0.1:4321"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hub_json_env_parsed_and_attached() {
        // env lands on the plan of any kind; {port} stays raw here
        // (substitution happens in runner at spawn time).
        let (dir, plans) = plans_of(&[
            ("Cargo.toml", ""),
            (
                "hub.json",
                r#"{"env": {"DEBUG": "1", "ORIGIN": "http://127.0.0.1:{port}"}}"#,
            ),
        ]);
        assert!(plans.env.iter().any(|(k, v)| k == "DEBUG" && v == "1"));
        assert!(plans
            .env
            .iter()
            .any(|(k, v)| k == "ORIGIN" && v == "http://127.0.0.1:{port}"));
        let _ = std::fs::remove_dir_all(&dir);

        // …including the hub.json "run" branch.
        let (dir, plans) = plans_of(&[(
            "hub.json",
            r#"{"run": "make serve", "env": {"MODE": "dev"}}"#,
        )]);
        assert!(plans.env.iter().any(|(k, v)| k == "MODE" && v == "dev"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn readme_image_targets_parse() {
        let md = "# Hi\n\n![shot](docs/screen.png)\n\ntext ![a](http://x/y.png) more\n<img src='assets/pic.jpg' width='100'>\n";
        assert_eq!(
            readme_image_targets(md),
            ["docs/screen.png", "http://x/y.png", "assets/pic.jpg"]
        );
        // Title part is stripped.
        assert_eq!(readme_image_targets("![a](one.png \"title\")"), ["one.png"]);
        assert!(readme_image_targets("no images at all").is_empty());
        // Badges and undecodable formats are filtered out.
        let md2 = "![ci](https://github.com/o/r/actions/workflows/ci.yml/badge.svg)\n![cov](https://img.shields.io/codecov/c/github/o/r)\n![s](shot.png)\n![g](anim.gif)";
        assert_eq!(readme_image_targets(md2), ["shot.png"]);
    }

    #[test]
    fn readme_preview_resolution_order() {
        // README image used when no preview.png exists.
        let dir = tmp_proj(&[
            ("README.md", "![s](docs/shot.png)"),
            ("docs/shot.png", "PNG"),
        ]);
        let got = resolve_preview("labshub-unit-none-1", &dir);
        assert_eq!(got.as_deref(), Some(dir.join("docs/shot.png").as_path()));
        let _ = std::fs::remove_dir_all(&dir);

        // preview.png beats the README image.
        let dir = tmp_proj(&[
            ("README.md", "![s](docs/shot.png)"),
            ("docs/shot.png", "PNG"),
            ("preview.png", "PNG"),
        ]);
        let got = resolve_preview("labshub-unit-none-2", &dir);
        assert_eq!(got.as_deref(), Some(dir.join("preview.png").as_path()));
        let _ = std::fs::remove_dir_all(&dir);

        // Missing first candidate falls through to the next one.
        let dir = tmp_proj(&[
            ("README.md", "![a](gone.png) ![b](here.jpg)"),
            ("here.jpg", "JPG"),
        ]);
        let got = resolve_preview("labshub-unit-none-3", &dir);
        assert_eq!(got.as_deref(), Some(dir.join("here.jpg").as_path()));
        let _ = std::fs::remove_dir_all(&dir);

        // Remote images and SVGs are ignored.
        let dir = tmp_proj(&[
            ("README.md", "![a](https://x/y.png) ![b](icon.svg)"),
            ("icon.svg", "<svg/>"),
        ]);
        assert_eq!(resolve_preview("labshub-unit-none-4", &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn scan_dir_finds_folders_sorted() {
        let dir = tmp_proj(&[
            ("b-proj/package.json", "{}"),
            ("a-proj/Cargo.toml", ""),
            ("c-proj/index.html", ""),
            (".hidden/whatever.txt", ""),
        ]);
        let git = Git::new("");
        let got = scan_dir(&dir, &git);
        let ids: Vec<&str> = got.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a-proj", "b-proj", "c-proj"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn artifacts_are_found_and_cleaned() {
        let dir = tmp_proj(&[
            ("package.json", "{}"),
            ("node_modules/dep/index.js", "x".repeat(50).as_str()),
            ("target/debug/app", "y".repeat(30).as_str()),
            ("src/main.js", "keep me"),
        ]);
        assert_eq!(artifact_dirs(&dir).len(), 2);
        let (freed, names) = clean_artifacts(&dir);
        assert_eq!(freed, 80);
        assert_eq!(names, ["node_modules", "target"]);
        assert!(dir.join("src/main.js").is_file());
        assert!(!dir.join("node_modules").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn python_plans_use_venv_with_requirements() {
        let (dir, plans) = plans_of(&[("requirements.txt", "flask"), ("app.py", "")]);
        let (prog, _) = server_args(&plans);
        assert!(
            prog.contains(".venv"),
            "server python should be venv: {prog}"
        );
        assert!(plans.install.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn python_plans_plain_without_deps() {
        let (dir, plans) = plans_of(&[("main.py", "")]);
        let (prog, args) = server_args(&plans);
        assert!(!prog.contains(".venv"), "no venv without deps: {prog}");
        assert_eq!(args, ["main.py"]);
        assert!(plans.install.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn rust_root_bin_runs_plain() {
        let (dir, plans) = plans_of(&[
            (
                "Cargo.toml",
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("src/main.rs", "fn main() {}"),
        ]);
        let (prog, args) = server_args(&plans);
        assert_eq!(prog, "cargo");
        assert_eq!(args, ["run"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rust_workspace_picks_member_bin() {
        if !exe_exists("cargo") {
            return; // cargo metadata is the mechanism under test
        }
        let (dir, plans) = plans_of(&[
            ("Cargo.toml", "[workspace]\nmembers = [\"desktop\"]\n"),
            (
                "desktop/Cargo.toml",
                "[package]\nname = \"desktop-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("desktop/src/main.rs", "fn main() {}"),
        ]);
        let (prog, args) = server_args(&plans);
        assert_eq!(prog, "cargo");
        assert_eq!(args, ["run", "-p", "desktop-app"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rust_lib_only_is_friendly_error() {
        if !exe_exists("cargo") {
            return;
        }
        let dir = tmp_proj(&[
            (
                "Cargo.toml",
                "[package]\nname = \"xlib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("src/lib.rs", ""),
        ]);
        let p = proj_at(&dir);
        match build_plans(&p, &Config::default(), &dir, 4321) {
            Err(e) => assert!(e.contains("бинарного таргета"), "{e}"),
            Ok(_) => panic!("lib-only crate must not produce a run plan"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_bin_packages_from_metadata() {
        let json = br#"{"packages":[
            {"name":"core-lib","targets":[{"kind":["lib"]}]},
            {"name":"desktop","targets":[{"kind":["lib"]},{"kind":["bin"]}]},
            {"name":"tool","targets":[{"kind":["bin"]}]}
        ]}"#;
        assert_eq!(parse_bin_packages(json).unwrap(), ["desktop", "tool"]);
        assert!(parse_bin_packages(b"not json").is_none());
    }
    #[test]
    fn rust_subdir_bin_outside_workspace() {
        if !exe_exists("cargo") {
            return;
        }
        // Root is a lib-only package; the binary lives in desktop/,
        // which is NOT a workspace member (no [workspace] at all).
        let (dir, plans) = plans_of(&[
            (
                "Cargo.toml",
                "[package]\nname = \"core-lib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("src/lib.rs", ""),
            (
                "desktop/Cargo.toml",
                "[package]\nname = \"the-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
            ),
            ("desktop/src/main.rs", "fn main() {}"),
        ]);
        let (prog, args) = server_args(&plans);
        assert_eq!(prog, "cargo");
        assert_eq!(args, ["run", "--manifest-path", "desktop/Cargo.toml"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rust_subdir_scan_and_pick() {
        let dir = tmp_proj(&[
            ("bbb/Cargo.toml", "[package]\nname = \"b\"\n"),
            ("bbb/src/main.rs", "fn main() {}"),
            ("desktop/Cargo.toml", "[package]\nname = \"d\"\n"),
            ("desktop/src/main.rs", "fn main() {}"),
            ("core/Cargo.toml", "[package]\nname = \"c\"\n"),
            ("core/src/lib.rs", ""),
            ("target/Cargo.toml", "[package]\nname = \"t\"\n"),
            ("target/src/main.rs", "fn main() {}"),
            (".hidden/Cargo.toml", "[package]\nname = \"h\"\n"),
            (".hidden/src/main.rs", "fn main() {}"),
        ]);
        let cands = find_subdir_bin_crates(&dir);
        assert_eq!(cands, ["bbb", "desktop"]);
        // "desktop" wins over plain alphabetical order.
        assert_eq!(pick_subdir_bin(&cands, &dir).as_deref(), Some("desktop"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn toml_package_name_parse() {
        let m = "[workspace]\n[package]\nname = \"portativ\"\nversion = \"0.2.0\"\n[dependencies]\nname = \"nope\"\n";
        assert_eq!(toml_package_name(m).as_deref(), Some("portativ"));
        assert_eq!(
            toml_package_name("[package]\nname='sq'\n").as_deref(),
            Some("sq")
        );
        assert!(toml_package_name("[workspace]\nmembers=[]\n").is_none());
        assert!(toml_package_name("").is_none());
    }
    #[test]
    fn start_script_fallback_rescues_lib_only_rust() {
        if !exe_exists("cargo") {
            return;
        }
        // Cargo detection fails (lib-only), but the project's own
        // start script must take over instead of an error.
        let script = if cfg!(windows) {
            "start.ps1"
        } else {
            "start.sh"
        };
        let dir = tmp_proj(&[
            (
                "Cargo.toml",
                "[package]\nname = \"xlib2\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("src/lib.rs", ""),
            (script, "echo hi"),
        ]);
        let p = proj_at(&dir);
        let plans = build_plans(&p, &Config::default(), &dir, 4321).expect("start script fallback");
        match &plans.server {
            ServerPlan::Cmd(CmdSpec::Args(prog, args)) => {
                assert!(
                    ["sh", "pwsh", "powershell"].contains(&prog.as_str()),
                    "{prog}"
                );
                assert!(args.iter().any(|a| a == script), "{args:?}");
            }
            _ => panic!("expected the start script plan"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hub_run_wins_over_start_script() {
        let script = if cfg!(windows) {
            "start.ps1"
        } else {
            "start.sh"
        };
        let (dir, plans) = plans_of(&[
            ("hub.json", "{\"run\": \"echo custom\"}"),
            (script, "echo script"),
            (
                "Cargo.toml",
                "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("src/main.rs", "fn main() {}"),
        ]);
        match &plans.server {
            ServerPlan::Cmd(CmdSpec::Shell(s)) => assert_eq!(s, "echo custom"),
            _ => panic!("hub.json run must win over the start script"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_script_spec_none_without_script() {
        let dir = tmp_proj(&[("README.md", "x")]);
        assert!(start_script_spec(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn matches_kind_uses_language_for_cloud() {
        let dir = tmp_proj(&[]);
        let mut p = proj_at(&dir);
        p.kind = Kind::Node;
        assert!(p.matches_kind(Kind::Node));
        assert!(!p.matches_kind(Kind::Rust));
        p.kind = Kind::Unknown;
        p.language = Some("Rust".into());
        assert!(p.matches_kind(Kind::Rust));
        assert!(!p.matches_kind(Kind::Node));
        p.language = Some("TypeScript".into());
        assert!(p.matches_kind(Kind::Node));
    }
}
