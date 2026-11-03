use crate::config::{previews_dir, Config};
use crate::git::Git;
use crate::github::{parse_full_name, RepoInfo};
use crate::util::{exe_exists, slug};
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

#[derive(Clone)]
pub enum CmdSpec {
    Shell(String),
    Args(String, Vec<String>),
}

#[derive(Clone)]
pub enum ServerPlan {
    Cmd(CmdSpec),
    /// Serve this folder with the built-in static server.
    Static(PathBuf),
}

#[derive(Clone, Copy, PartialEq)]
pub enum InstallAuto {
    No,
    /// Install automatically when node_modules is missing.
    IfModulesMissing,
    /// Install once per app session before the first run.
    OncePerSession,
}

#[derive(Clone)]
pub struct Plans {
    pub install: Option<CmdSpec>,
    pub auto: InstallAuto,
    pub server: ServerPlan,
    /// Extra env for the server process (plan-specific, then hub.json —
    /// later entries win). `{port}` is substituted at spawn time.
    pub env: Vec<(String, String)>,
}

pub fn build_plans(p: &Project, cfg: &Config, shared: &Path, port: u16) -> Result<Plans, String> {
    match build_plans_inner(p, cfg, shared, port) {
        Ok(plans) => Ok(plans),
        Err(e) => {
            // Last resort: many (generated) projects ship their own
            // start script that knows exactly how to build+run them —
            // layouts our detectors can't guess. When detection fails
            // but such a script exists, run it instead of erroring.
            if p.hub.run.is_none() {
                if let Some(root) = p.path.as_deref() {
                    if let Some(spec) = start_script_spec(root) {
                        let mut plans = Plans {
                            install: p.hub.install.clone().map(CmdSpec::Shell),
                            auto: InstallAuto::OncePerSession,
                            server: ServerPlan::Cmd(spec),
                            env: Vec::new(),
                        };
                        if let Some(env) = &p.hub.env {
                            plans
                                .env
                                .extend(env.iter().map(|(k, v)| (k.clone(), v.clone())));
                        }
                        return Ok(plans);
                    }
                }
            }
            Err(e)
        }
    }
}

/// The project's own start script (start.ps1 / run.ps1 / start.cmd /
/// start.sh ...), as a runnable spec, when one exists at the root.
fn start_script_spec(root: &Path) -> Option<CmdSpec> {
    #[cfg(windows)]
    {
        for name in ["start.ps1", "run.ps1"] {
            if root.join(name).is_file() {
                let ps = if exe_exists("pwsh") {
                    "pwsh"
                } else {
                    "powershell"
                };
                return Some(CmdSpec::Args(
                    ps.into(),
                    vec![
                        "-NoProfile".into(),
                        "-ExecutionPolicy".into(),
                        "Bypass".into(),
                        "-File".into(),
                        name.into(),
                    ],
                ));
            }
        }
        for name in ["start.cmd", "start.bat", "run.cmd", "run.bat"] {
            if root.join(name).is_file() {
                return Some(CmdSpec::Shell(name.into()));
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        for name in ["start.sh", "run.sh"] {
            if root.join(name).is_file() {
                return Some(CmdSpec::Args("sh".into(), vec![name.into()]));
            }
        }
        None
    }
}

fn build_plans_inner(p: &Project, cfg: &Config, shared: &Path, port: u16) -> Result<Plans, String> {
    let root = p
        .path
        .as_ref()
        .ok_or_else(|| "Проект ещё не скачан".to_string())?;

    // Effective run/install: hub.json, overridden field-by-field
    // by the machine-local override (cfg.overrides, never in repo).
    let base = folder_base(root);
    let ov = cfg.overrides.get(&base);
    let eff_run = ov
        .and_then(|o| o.run.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| p.hub.run.clone());
    let eff_install = ov
        .and_then(|o| o.install.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| p.hub.install.clone());
    let mut plans = if let Some(run) = &eff_run {
        Plans {
            install: eff_install.clone().map(CmdSpec::Shell),
            auto: InstallAuto::OncePerSession,
            server: ServerPlan::Cmd(CmdSpec::Shell(run.clone())),
            env: Vec::new(),
        }
    } else {
        match p.kind {
            Kind::Node => node_plans(root, cfg, shared, port).or_else(|e| {
                // package.json without a usable script but with an index.html
                match static_root(root, &p.hub) {
                    Some(sr) => Ok(static_plans(sr)),
                    None => Err(e),
                }
            })?,
            Kind::Deno => deno_plans(root)?,
            Kind::Bun => bun_plans(root, cfg, shared, port)?,
            Kind::Static => match static_root(root, &p.hub) {
                Some(sr) => static_plans(sr),
                None => return Err("Не найден index.html".to_string()),
            },
            Kind::Python => python_plans(root, shared, port)?,
            Kind::Php => php_plans(root, port),
            Kind::Ruby => ruby_plans(root, port)?,
            Kind::Rust => rust_plans(root, cfg, shared)?,
            Kind::Go => Plans {
                install: None,
                auto: InstallAuto::No,
                server: ServerPlan::Cmd(CmdSpec::Args("go".into(), vec!["run".into(), ".".into()])),
                env: Vec::new(),
            },
            Kind::DotNet => dotnet_plans(root, port)?,
            Kind::Custom => return Err("В hub.json нет команды \"run\"".to_string()),
            Kind::Unknown => {
                return Err(
                    "Не знаю, как запускать этот проект. Добавьте hub.json с командой \"run\"."
                        .to_string(),
                )
            }
        }
    };

    // A local install override replaces the detected one too
    // (custom commands run once per session, like hub.json's).
    if eff_run.is_none() {
        if let Some(inst) = &eff_install {
            plans.install = Some(CmdSpec::Shell(inst.clone()));
            plans.auto = InstallAuto::OncePerSession;
        }
    }
    // hub.json "env" applies to every kind and overrides plan defaults.
    if let Some(env) = &p.hub.env {
        plans
            .env
            .extend(env.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    // Local override env wins over hub.json (later entries win).
    if let Some(ov) = ov {
        if !ov.env.is_empty() {
            plans
                .env
                .extend(ov.env.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
    }
    Ok(plans)
}

/// Rust run plan, from most to least conventional layout:
/// 1. binary in the root crate -> plain `cargo run`;
/// 2. workspace whose root has no binary -> `cargo run -p <member>`
///    (found via `cargo metadata`);
/// 3. binary crate in a first-level subfolder that is NOT a workspace
///    member (`desktop/`, `app/`, ...) -> `cargo run --manifest-path`;
/// 4. metadata worked but there is no binary anywhere -> a friendly
///    error instead of cargo's cryptic one;
/// 5. metadata unavailable -> plain `cargo run`, cargo explains.
fn rust_plans(root: &Path, cfg: &Config, shared: &Path) -> Result<Plans, String> {
    let args = rust_run_args(root)?;
    let mut env: Vec<(String, String)> = Vec::new();
    if cfg.shared_rust_target {
        // One target dir per repository family (folder name before
        // the "@variant" suffix): dependency rlibs compile once and
        // are reused by the main copy and every branch/commit
        // variant, instead of each copy carrying its own target/.
        let target = shared.join("cargo-target").join(slug(&folder_base(root)));
        env.push((
            "CARGO_TARGET_DIR".into(),
            target.to_string_lossy().to_string(),
        ));
        if exe_exists("sccache") {
            env.push(("RUSTC_WRAPPER".into(), "sccache".into()));
        }
    }
    Ok(Plans {
        install: None,
        auto: InstallAuto::No,
        server: ServerPlan::Cmd(CmdSpec::Args("cargo".into(), args)),
        env,
    })
}

fn rust_run_args(root: &Path) -> Result<Vec<String>, String> {
    if crate_has_bin(root) {
        return Ok(vec!["run".into()]);
    }
    match cargo_bin_packages(root) {
        Some(bins) if !bins.is_empty() => {
            Ok(vec!["run".into(), "-p".into(), pick_bin_package(&bins, root)])
        }
        Some(_) => match subdir_bin_args(root) {
            Some(args) => Ok(args),
            None => Err(
                "В Rust-проекте нет бинарного таргета (только библиотека и/или воркспейс без бинарников). Задайте команду запуска в hub.json: {\"run\": \"...\"}"
                    .to_string(),
            ),
        },
        None => Ok(subdir_bin_args(root).unwrap_or_else(|| vec!["run".into()])),
    }
}

/// Does the crate in `dir` produce a binary (main.rs / [[bin]] /
/// src/bin/*)? Cheap filesystem check, no cargo invocation.
fn crate_has_bin(dir: &Path) -> bool {
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
    dir.join("src/main.rs").is_file()
        || manifest.contains("[[bin]]")
        || std::fs::read_dir(dir.join("src/bin"))
            .map(|mut d| d.next().is_some())
            .unwrap_or(false)
}

/// `cargo run --manifest-path <sub>/Cargo.toml` for a first-level
/// subfolder holding a binary crate outside the root workspace.
fn subdir_bin_args(root: &Path) -> Option<Vec<String>> {
    let pick = pick_subdir_bin(&find_subdir_bin_crates(root), root)?;
    Some(vec![
        "run".into(),
        "--manifest-path".into(),
        format!("{pick}/Cargo.toml"),
    ])
}

/// First-level subfolders that are binary crates (sorted).
fn find_subdir_bin_crates(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root) {
        for e in rd.flatten() {
            let path = e.path();
            if !path.is_dir() {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "target" {
                continue;
            }
            if path.join("Cargo.toml").is_file() && crate_has_bin(&path) {
                out.push(name);
            }
        }
    }
    out.sort();
    out
}

fn pick_subdir_bin(cands: &[String], root: &Path) -> Option<String> {
    if cands.is_empty() {
        return None;
    }
    if cands.len() == 1 {
        return Some(cands[0].clone());
    }
    // A crate named like the project folder wins.
    let folder = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let base: String = folder
        .split('@')
        .next()
        .unwrap_or("")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    for c in cands {
        let manifest = std::fs::read_to_string(root.join(c).join("Cargo.toml")).unwrap_or_default();
        if let Some(name) = toml_package_name(&manifest) {
            if name.replace('-', "_") == base {
                return Some(c.clone());
            }
        }
    }
    // Then the conventional "the app lives here" folder names.
    for pref in [
        "desktop", "app", "gui", "client", "bin", "cli", "server", "web",
    ] {
        if let Some(c) = cands.iter().find(|c| c.eq_ignore_ascii_case(pref)) {
            return Some(c.clone());
        }
    }
    Some(cands[0].clone())
}

/// Minimal `[package] name = "..."` extraction (no toml crate).
fn toml_package_name(manifest: &str) -> Option<String> {
    let mut in_pkg = false;
    for line in manifest.lines() {
        let ln = line.trim();
        if ln.starts_with('[') {
            in_pkg = ln == "[package]";
            continue;
        }
        if in_pkg && ln.starts_with("name") {
            let (_, v) = ln.split_once('=')?;
            let v = v.trim();
            let q = v.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            let end = v[1..].find(q)?;
            let name = &v[1..1 + end];
            if !name.is_empty() {
                return Some(name.to_string());
            }
            return None;
        }
    }
    None
}

/// Workspace packages that produce a binary, per `cargo metadata`.
/// None when cargo or its output is unavailable/unparsable.
fn cargo_bin_packages(root: &Path) -> Option<Vec<String>> {
    let mut cmd = std::process::Command::new("cargo");
    cmd.args([
        "metadata",
        "--no-deps",
        "--offline",
        "--format-version",
        "1",
    ])
    .current_dir(root);
    crate::util::no_window(&mut cmd);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_bin_packages(&out.stdout)
}

/// Pure part of cargo_bin_packages (testable without cargo).
fn parse_bin_packages(json: &[u8]) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    let mut bins = Vec::new();
    for pkg in v.get("packages")?.as_array()? {
        let targets = pkg.get("targets")?.as_array()?;
        let has_bin = targets.iter().any(|tg| {
            tg.get("kind")
                .and_then(|k| k.as_array())
                .map(|ks| ks.iter().any(|x| x.as_str() == Some("bin")))
                .unwrap_or(false)
        });
        if has_bin {
            bins.push(pkg.get("name")?.as_str()?.to_string());
        }
    }
    Some(bins)
}

fn pick_bin_package(bins: &[String], root: &Path) -> String {
    // Prefer a package named like the project folder (the part
    // before "@" for variants), dashes/underscores normalized.
    let folder = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let base = folder.split('@').next().unwrap_or("").replace('-', "_");
    for b in bins {
        if b.replace('-', "_") == base {
            return b.clone();
        }
    }
    bins[0].clone()
}

fn static_plans(root: PathBuf) -> Plans {
    Plans {
        install: None,
        auto: InstallAuto::No,
        server: ServerPlan::Static(root),
        env: Vec::new(),
    }
}

/// Package manager for an npm-locked project. With the opt-in
/// "pnpm for npm projects" setting and pnpm (or corepack's shim)
/// available, pnpm wins: its shared store hard-links packages
/// instead of copying a full node_modules into every project.
fn pm_for_npm_lock(pnpm_opt_in: bool, has_pnpm: bool, has_corepack: bool) -> &'static str {
    if pnpm_opt_in {
        if has_pnpm {
            return "pnpm";
        }
        if has_corepack {
            return "corepack";
        }
    }
    "npm"
}

/// Install command for a Node project. pnpm gets the shared store
/// (one content-addressable store next to the projects folder:
/// packages download once and hard-link into each project, so
/// node_modules cost ~no extra disk). `import_first` converts an
/// npm lockfile via `pnpm import` before installing.
fn node_install_spec(
    pm: &str,
    prefix: Vec<String>,
    is_pnpm: bool,
    import_first: bool,
    shared: &Path,
) -> CmdSpec {
    let store = shared.join("pnpm-store").to_string_lossy().to_string();
    if import_first {
        let head = if pm == "corepack" {
            "corepack pnpm"
        } else {
            pm
        };
        return CmdSpec::Shell(format!(
            "{head} import && {head} install --store-dir \"{store}\""
        ));
    }
    let mut args = prefix;
    args.push("install".into());
    if is_pnpm {
        args.push("--store-dir".into());
        args.push(store);
    }
    CmdSpec::Args(pm.to_string(), args)
}

fn node_plans(root: &Path, cfg: &Config, shared: &Path, port: u16) -> Result<Plans, String> {
    let txt = std::fs::read_to_string(root.join("package.json")).map_err(|e| e.to_string())?;
    let v: serde_json::Value =
        serde_json::from_str(&txt).map_err(|e| format!("package.json: {e}"))?;

    let scripts = v.get("scripts").and_then(|s| s.as_object());
    let mut script: Option<String> = None;
    if let Some(s) = scripts {
        for k in ["dev", "start", "preview", "serve"] {
            if s.contains_key(k) {
                script = Some(k.to_string());
                break;
            }
        }
    }
    let script = match script {
        Some(s) => s,
        None => return Err("В package.json нет скриптов dev / start / preview".to_string()),
    };
    let script_cmd = scripts
        .and_then(|s| s.get(&script))
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();

    let mut deps: Vec<String> = Vec::new();
    for key in ["dependencies", "devDependencies"] {
        if let Some(o) = v.get(key).and_then(|d| d.as_object()) {
            deps.extend(o.keys().cloned());
        }
    }

    let pm = pick_pm(root, cfg);
    // "corepack" acts as pnpm via `corepack pnpm ...` (Node's built-in
    // shim when pnpm itself is not installed).
    let is_pnpm = pm == "pnpm" || pm == "corepack";
    let prefix: Vec<String> = if pm == "corepack" {
        vec!["pnpm".into()]
    } else {
        Vec::new()
    };
    let mut run_args: Vec<String> = prefix.clone();
    run_args.extend(["run".into(), script.clone()]);

    let is_vite = deps.iter().any(|d| d == "vite") || script_cmd.contains("vite");
    let is_next = deps.iter().any(|d| d == "next") && script_cmd.contains("next");
    if pm == "npm" || is_pnpm {
        if is_vite {
            run_args.extend([
                "--".into(),
                "--port".into(),
                port.to_string(),
                "--strictPort".into(),
                "--host".into(),
                "127.0.0.1".into(),
            ]);
        } else if is_next {
            run_args.extend(["--".into(), "-p".into(), port.to_string()]);
        }
    }

    // Opt-in pnpm for npm-locked projects: convert the lockfile once
    // (`pnpm import` keeps the pinned versions), then install.
    let import_first = cfg.pnpm_for_npm
        && is_pnpm
        && root.join("package-lock.json").exists()
        && !root.join("pnpm-lock.yaml").exists();
    let install = node_install_spec(&pm, prefix, is_pnpm, import_first, shared);

    Ok(Plans {
        install: Some(install),
        auto: InstallAuto::IfModulesMissing,
        server: ServerPlan::Cmd(CmdSpec::Args(pm, run_args)),
        env: Vec::new(),
    })
}

/// Repository-group key of a copy folder: the part before the
/// "@variant" suffix (main copies have no suffix).
fn folder_base(root: &Path) -> String {
    let folder = root
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".into());
    folder.split('@').next().unwrap_or("repo").to_string()
}

fn pick_pm(root: &Path, cfg: &Config) -> String {
    if cfg.package_manager != "auto" && !cfg.package_manager.is_empty() {
        return cfg.package_manager.clone();
    }
    // Learned the hard way: pnpm failed on this repo before.
    if cfg.npm_fallback.iter().any(|b| *b == folder_base(root)) {
        return "npm".into();
    }
    if root.join("pnpm-lock.yaml").exists() {
        return "pnpm".into();
    }
    if root.join("yarn.lock").exists() {
        return "yarn".into();
    }
    if root.join("bun.lockb").exists() || root.join("bun.lock").exists() {
        return "bun".into();
    }
    if root.join("package-lock.json").exists() {
        return pm_for_npm_lock(cfg.pnpm_for_npm, exe_exists("pnpm"), exe_exists("corepack"))
            .into();
    }
    // Prefer pnpm: its global store makes dependencies shared across projects.
    if exe_exists("pnpm") {
        return "pnpm".into();
    }
    // Node ships corepack, which can run pnpm without a global install.
    if exe_exists("corepack") {
        return "corepack".into();
    }
    "npm".into()
}

fn python_plans(root: &Path, shared: &Path, port: u16) -> Result<Plans, String> {
    let py = if exe_exists("python") {
        "python"
    } else if exe_exists("python3") {
        "python3"
    } else if exe_exists("py") {
        "py"
    } else {
        "python"
    };

    let mut entry: Option<String> = None;
    for f in ["main.py", "app.py", "server.py", "run.py", "manage.py"] {
        if root.join(f).is_file() {
            entry = Some(f.to_string());
            break;
        }
    }
    let entry = match entry {
        Some(e) => e,
        None => {
            return Err("Не найдена точка входа Python (main.py / app.py / server.py)".to_string())
        }
    };

    let mut args: Vec<String> = vec![entry.clone()];
    if entry == "manage.py" {
        args.push("runserver".into());
        args.push(format!("127.0.0.1:{port}"));
        args.push("--noreload".into());
    }

    // Projects with declared dependencies get an isolated .venv so
    // versions never clash between projects. Package downloads come
    // from shared pip/uv caches on this volume (wired below) —
    // fetched once for all projects; uv additionally hard-links
    // installed files out of its cache instead of copying per .venv.
    let has_reqs = root.join("requirements.txt").is_file();
    let has_pyproject = root.join("pyproject.toml").is_file();
    let venv = root.join(".venv");
    let venv_py = if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    };
    let venv_exists = venv_py.is_file();
    let use_venv = has_reqs || has_pyproject || venv_exists;

    if !use_venv {
        return Ok(Plans {
            install: None,
            auto: InstallAuto::OncePerSession,
            server: ServerPlan::Cmd(CmdSpec::Args(py.into(), args)),
            env: Vec::new(),
        });
    }

    let has_uv = exe_exists("uv");
    let req_arg: Vec<String> = if has_reqs {
        vec!["-r".into(), "requirements.txt".into()]
    } else if has_uv {
        vec!["-r".into(), "pyproject.toml".into()]
    } else {
        vec![".".into()]
    };
    let pip_cache = shared.join("pip-cache").to_string_lossy().to_string();
    let uv_cache = shared.join("uv-cache").to_string_lossy().to_string();
    let install = if !has_reqs && !has_pyproject {
        None
    } else if venv_exists && !has_uv {
        Some(CmdSpec::Args(
            venv_py.to_string_lossy().to_string(),
            [
                vec![
                    "-m".into(),
                    "pip".into(),
                    "install".into(),
                    "--cache-dir".into(),
                    pip_cache.clone(),
                ],
                req_arg.clone(),
            ]
            .concat(),
        ))
    } else if venv_exists {
        Some(CmdSpec::Args(
            "uv".into(),
            [
                vec![
                    "pip".into(),
                    "install".into(),
                    "--cache-dir".into(),
                    uv_cache.clone(),
                    "--python".into(),
                    ".venv".into(),
                ],
                req_arg.clone(),
            ]
            .concat(),
        ))
    } else if has_uv {
        Some(CmdSpec::Shell(format!(
            "uv venv .venv && uv pip install --cache-dir \"{uv_cache}\" --python .venv {}",
            req_arg.join(" ")
        )))
    } else {
        let rel = if cfg!(windows) {
            ".venv\\Scripts\\python.exe"
        } else {
            ".venv/bin/python"
        };
        Some(CmdSpec::Shell(format!(
            "{py} -m venv .venv && {rel} -m pip install --cache-dir \"{pip_cache}\" {}",
            req_arg.join(" ")
        )))
    };

    Ok(Plans {
        install,
        auto: InstallAuto::OncePerSession,
        server: ServerPlan::Cmd(CmdSpec::Args(venv_py.to_string_lossy().to_string(), args)),
        env: Vec::new(),
    })
}

fn deno_plans(root: &Path) -> Result<Plans, String> {
    let mut server: Option<CmdSpec> = None;

    // Prefer a task from deno.json ("deno.jsonc" may hold comments —
    // a failed parse simply falls through to the entry-file branch).
    if let Ok(txt) = std::fs::read_to_string(root.join("deno.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
            if let Some(tasks) = v.get("tasks").and_then(|t| t.as_object()) {
                for k in ["dev", "start", "serve"] {
                    if tasks.contains_key(k) {
                        server = Some(CmdSpec::Args("deno".into(), vec!["task".into(), k.into()]));
                        break;
                    }
                }
            }
        }
    }

    if server.is_none() {
        for f in [
            "main.ts",
            "main.tsx",
            "server.ts",
            "app.ts",
            "index.ts",
            "main.js",
            "index.js",
        ] {
            if root.join(f).is_file() {
                server = Some(CmdSpec::Args(
                    "deno".into(),
                    vec!["run".into(), "-A".into(), f.into()],
                ));
                break;
            }
        }
    }

    match server {
        Some(s) => Ok(Plans {
            install: None,
            auto: InstallAuto::No,
            server: ServerPlan::Cmd(s),
            env: Vec::new(),
        }),
        None => Err(
            "Не найдена задача dev/start в deno.json и нет точки входа (main.ts / server.ts)"
                .to_string(),
        ),
    }
}

fn bun_plans(root: &Path, cfg: &Config, shared: &Path, port: u16) -> Result<Plans, String> {
    if root.join("package.json").is_file() {
        // pick_pm returns "bun" thanks to the lockfile (unless the user
        // forced another package manager in settings).
        return node_plans(root, cfg, shared, port);
    }
    for f in [
        "index.ts",
        "main.ts",
        "server.ts",
        "app.ts",
        "index.js",
        "main.js",
    ] {
        if root.join(f).is_file() {
            return Ok(Plans {
                install: None,
                auto: InstallAuto::No,
                server: ServerPlan::Cmd(CmdSpec::Args("bun".into(), vec!["run".into(), f.into()])),
                env: Vec::new(),
            });
        }
    }
    Err("Не найден package.json и нет точки входа Bun (index.ts / main.ts)".to_string())
}

fn php_plans(root: &Path, port: u16) -> Plans {
    let server = if root.join("artisan").is_file() {
        // Laravel
        CmdSpec::Args(
            "php".into(),
            vec![
                "artisan".into(),
                "serve".into(),
                "--host=127.0.0.1".into(),
                format!("--port={port}"),
            ],
        )
    } else {
        let docroot = if root.join("public").is_dir() {
            "public"
        } else {
            "."
        };
        CmdSpec::Args(
            "php".into(),
            vec![
                "-S".into(),
                format!("127.0.0.1:{port}"),
                "-t".into(),
                docroot.into(),
            ],
        )
    };
    let install = if root.join("composer.json").is_file() {
        Some(CmdSpec::Args("composer".into(), vec!["install".into()]))
    } else {
        None
    };
    Plans {
        install,
        auto: InstallAuto::OncePerSession,
        server: ServerPlan::Cmd(server),
        env: Vec::new(),
    }
}

fn ruby_plans(root: &Path, port: u16) -> Result<Plans, String> {
    let bind = "127.0.0.1".to_string();
    let server = if root.join("bin/rails").is_file() {
        CmdSpec::Args(
            "bundle".into(),
            vec![
                "exec".into(),
                "rails".into(),
                "server".into(),
                "-b".into(),
                bind,
                "-p".into(),
                port.to_string(),
            ],
        )
    } else if root.join("config.ru").is_file() {
        CmdSpec::Args(
            "bundle".into(),
            vec![
                "exec".into(),
                "rackup".into(),
                "-o".into(),
                bind,
                "-p".into(),
                port.to_string(),
            ],
        )
    } else {
        let mut found: Option<CmdSpec> = None;
        for f in ["main.rb", "app.rb", "server.rb"] {
            if root.join(f).is_file() {
                found = Some(CmdSpec::Args("ruby".into(), vec![f.into()]));
                break;
            }
        }
        match found {
            Some(s) => s,
            None => {
                return Err(
                    "Не найдена точка входа Ruby (bin/rails / config.ru / app.rb)".to_string(),
                )
            }
        }
    };
    Ok(Plans {
        install: Some(CmdSpec::Args("bundle".into(), vec!["install".into()])),
        auto: InstallAuto::OncePerSession,
        server: ServerPlan::Cmd(server),
        env: Vec::new(),
    })
}

fn dotnet_plans(root: &Path, port: u16) -> Result<Plans, String> {
    let proj = find_dotnet_project(root)
        .ok_or_else(|| "Не найден файл проекта .NET (*.csproj)".to_string())?;
    Ok(Plans {
        install: None,
        auto: InstallAuto::No,
        server: ServerPlan::Cmd(CmdSpec::Args(
            "dotnet".into(),
            vec!["run".into(), "--project".into(), proj],
        )),
        // ASP.NET Core listens where ASPNETCORE_URLS says (PORT is not
        // read by Kestrel). hub.json "env" can override this.
        env: vec![("ASPNETCORE_URLS".into(), format!("http://127.0.0.1:{port}"))],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
