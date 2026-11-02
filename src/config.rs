use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Saved main-window geometry: outer position + inner size (points),
/// restored on startup so the hub reopens where it was closed.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowGeom {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Config {
    /// GitHub Personal Access Token (classic, scope "repo").
    #[serde(default)]
    pub token: String,
    /// Folder where all projects are cloned.
    #[serde(default)]
    pub projects_dir: String,
    /// Only show / clone repos whose name contains this substring (empty = all).
    #[serde(default)]
    pub repo_filter: String,
    /// Clone newly discovered repos automatically during sync.
    /// Off (default): downloads happen only on explicit request
    /// (project-page button, bulk download, menus).
    #[serde(default)]
    pub auto_clone: bool,
    /// Mirror mode: updates reset local copies to the exact GitHub
    /// state, discarding local tracked changes and local commits.
    /// Labs Hub is a viewer/runner — editing happens in a real git
    /// client. Off = cautious fast-forward-only sync that skips
    /// dirty trees.
    #[serde(default = "yes")]
    pub force_sync: bool,
    /// Update every installed copy to its GitHub state on each sync
    /// cycle automatically. Off: sync only fetches and refreshes the
    /// ↓N badges; updates are applied manually (badge/counter click).
    #[serde(default = "yes")]
    pub auto_update: bool,
    /// Rebuild + restart into a new Labs Hub version automatically
    /// as soon as a newer commit is detected (the build itself
    /// still waits for a quiet moment). Off: self-updates are
    /// manual via Settings -> LABS HUB.
    #[serde(default = "yes")]
    pub auto_self_update: bool,
    /// Commit whose self-update build already failed once: never
    /// auto-retried (a newer commit unblocks; the manual button
    /// always retries on demand).
    #[serde(default)]
    pub skip_update_sha: String,
    /// The main window was closed to the tray on the last run: restore
    /// straight into the tray (window created hidden, no flash) instead of
    /// popping the window back on top — so a self-update restart keeps the
    /// app out of the way exactly where the user left it.
    #[serde(default)]
    pub in_tray: bool,
    /// After the first successful sync of a session, clean build
    /// artifacts from copies not launched in over 90 days.
    #[serde(default = "yes")]
    pub auto_clean_artifacts: bool,
    /// Heads-up threshold: warn once when all local copies together
    /// exceed this many GB on disk (0 = off).
    #[serde(default)]
    pub disk_budget_gb: u32,
    /// Clone with --filter=blob:none (faster; old blobs fetch lazily).
    #[serde(default)]
    pub partial_clone: bool,
    /// First-run wizard completed or skipped.
    #[serde(default)]
    pub welcomed: bool,
    /// Install npm-locked Node projects with pnpm too (hard-linked
    /// shared store instead of a full node_modules copy per project).
    #[serde(default = "yes")]
    pub pnpm_for_npm: bool,
    /// One CARGO_TARGET_DIR per Rust repo family: dependency rlibs
    /// compile once and are reused by every copy/variant.
    #[serde(default = "yes")]
    pub shared_rust_target: bool,
    /// Repo bases where a pnpm install failed and npm took over
    /// (learned automatically; npm-first from then on).
    #[serde(default)]
    pub npm_fallback: Vec<String>,
    /// Auto-fetch + fast-forward every N minutes (0 = off).
    #[serde(default = "def_interval")]
    pub update_interval_min: u32,
    /// Dev servers get ports starting from here.
    #[serde(default = "def_port")]
    pub base_port: u16,
    /// auto | pnpm | npm | yarn | bun
    #[serde(default = "def_pm")]
    pub package_manager: String,
    #[serde(default = "yes")]
    pub open_browser_on_run: bool,
    /// Gallery order: freshest first (true) or by name (false).
    #[serde(default = "yes")]
    pub sort_fresh: bool,
    /// Gallery order override: biggest first (wins over sort_fresh).
    #[serde(default)]
    pub sort_size: bool,
    /// Gallery order override: most recently launched first.
    #[serde(default)]
    pub sort_runs: bool,
    /// Re-run whatever was running when Labs Hub last closed
    /// (including across a self-update restart).
    #[serde(default = "yes")]
    pub resume_running: bool,
    /// Project ids running at last exit (persisted on every start/stop).
    #[serde(default)]
    pub running_ids: Vec<String>,
    /// Repository base names pinned to the top of the gallery.
    #[serde(default)]
    pub pinned: Vec<String>,
    /// Repository base names hidden from the gallery (see the
    /// «Скрытые» filter to bring them back).
    #[serde(default)]
    pub hidden: Vec<String>,
    /// Project ids whose dependencies are stale (a sync changed a
    /// lockfile/manifest); the next run reinstalls them first.
    #[serde(default)]
    pub stale_deps: Vec<String>,
    /// Free-form user notes per repository base name ("what is this
    /// prototype and what state is it in"), shown on the project page.
    #[serde(default)]
    pub notes: std::collections::BTreeMap<String, String>,
    /// Triage status per repository base name: "work" (В работе),
    /// "done" (Готово), "dead" (Брошено). Absent = no status.
    #[serde(default)]
    pub statuses: std::collections::BTreeMap<String, String>,
    /// Free-form user tags per repository base ("ui", "parser"…):
    /// normalized lowercase, sorted, deduplicated (see add_tag).
    #[serde(default)]
    pub tags: std::collections::BTreeMap<String, Vec<String>>,
    /// Additional folders scanned for projects besides the primary
    /// projects_dir (clones still land in the primary folder).
    #[serde(default)]
    pub extra_dirs: Vec<String>,
    /// Machine-local run overrides per repository base (command,
    /// port, env) — win over hub.json, never touch the repo.
    #[serde(default)]
    pub overrides: std::collections::BTreeMap<String, RunOverride>,
    /// Launch scenes: scene name -> repository bases run together.
    #[serde(default)]
    pub scenes: std::collections::BTreeMap<String, Vec<String>>,
    /// Persisted gallery filters (restored at startup): stack kind
    /// label, triage status key, tag.
    #[serde(default)]
    pub filter_kind: Option<String>,
    #[serde(default)]
    pub filter_status: Option<String>,
    #[serde(default)]
    pub filter_tag: Option<String>,
    /// Scene to launch automatically once after hub start ("" = none).
    #[serde(default)]
    pub startup_scene: String,
    /// Saved gallery filter presets ("smart collections").
    #[serde(default)]
    pub filter_presets: Vec<FilterPreset>,
    /// Gallery rendering: compact list rows instead of the card grid.
    #[serde(default)]
    pub view_list: bool,
    /// Run a branch/commit copy immediately after it is installed
    /// (created). Off by default: installing only prepares the copy.
    #[serde(default)]
    pub run_after_install: bool,
    /// Last main-window geometry; restored on startup.
    #[serde(default)]
    pub window: Option<WindowGeom>,
    /// project id → unix time of the last run (frecency for sorting).
    #[serde(default)]
    pub recent_runs: std::collections::BTreeMap<String, i64>,
}

fn yes() -> bool {
    true
}
fn def_interval() -> u32 {
    5
}
fn def_port() -> u16 {
    4200
}
fn def_pm() -> String {
    "auto".to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            token: String::new(),
            projects_dir: default_projects_dir().to_string_lossy().to_string(),
            repo_filter: String::new(),
            auto_clone: false,
            force_sync: true,
            auto_update: true,
            auto_self_update: true,
            skip_update_sha: String::new(),
            in_tray: false,
            auto_clean_artifacts: true,
            disk_budget_gb: 0,
            partial_clone: false,
            welcomed: false,
            pnpm_for_npm: true,
            shared_rust_target: true,
            npm_fallback: Vec::new(),
            update_interval_min: def_interval(),
            base_port: def_port(),
            package_manager: def_pm(),
            open_browser_on_run: true,
            sort_fresh: true,
            sort_size: false,
            sort_runs: false,
            resume_running: true,
            running_ids: Vec::new(),
            pinned: Vec::new(),
            hidden: Vec::new(),
            stale_deps: Vec::new(),
            notes: Default::default(),
            statuses: Default::default(),
            tags: Default::default(),
            extra_dirs: Vec::new(),
            overrides: Default::default(),
            scenes: Default::default(),
            filter_kind: None,
            filter_status: None,
            filter_tag: None,
            startup_scene: String::new(),
            filter_presets: Vec::new(),
            view_list: false,
            run_after_install: false,
            window: None,
            recent_runs: Default::default(),
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let main = config_path();
        if Self::read_at(&main).is_some() || Self::read_at(&backup_path()).is_some() {
            return Self::load_from(&main, &backup_path());
        }
        // Both unreadable: last resort is the newest daily snapshot.
        if let Some(p) = newest_daily_backup() {
            if let Some(c) = Self::read_at(&p) {
                return Self::fixup(c);
            }
        }
        Config::default()
    }

    fn load_from(main: &std::path::Path, bak: &std::path::Path) -> Self {
        // A torn/corrupt main file falls back to the one-generation
        // backup written by save() instead of losing all curation
        // (hidden/statuses/notes/pins for the whole collection).
        match Self::read_at(main).or_else(|| Self::read_at(bak)) {
            Some(c) => Self::fixup(c),
            None => Config::default(),
        }
    }

    fn fixup(mut c: Self) -> Self {
        if c.projects_dir.trim().is_empty() {
            c.projects_dir = Config::default().projects_dir;
        }
        if c.package_manager.trim().is_empty() {
            c.package_manager = def_pm();
        }
        c
    }

    fn read_at(p: &std::path::Path) -> Option<Self> {
        let txt = std::fs::read_to_string(p).ok()?;
        serde_json::from_str(&txt).ok()
    }

    pub fn save(&self) {
        let p = config_path();
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(txt) = serde_json::to_string_pretty(self) {
            // Rotate the previous good config into the backup slot,
            // then replace atomically: a crash mid-write can no
            // longer truncate the only copy of the user's curation.
            if Self::read_at(&p).is_some() {
                let _ = std::fs::copy(&p, backup_path());
                // One snapshot per day (the state being replaced),
                // last 7 kept: covers slow corruption a single
                // .bak generation cannot.
                let stamp = crate::util::date_stamp(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0),
                );
                let daily = backups_dir().join(format!("config-{stamp}.json"));
                if !daily.exists() {
                    let _ = std::fs::copy(&p, &daily);
                }
                if let Ok(rd) = std::fs::read_dir(backups_dir()) {
                    let names: Vec<String> = rd
                        .flatten()
                        .map(|e| e.file_name().to_string_lossy().to_string())
                        .filter(|n| n.starts_with("config-") && n.ends_with(".json"))
                        .collect();
                    for old in crate::util::prune_daily(names, 7) {
                        let _ = std::fs::remove_file(backups_dir().join(old));
                    }
                }
            }
            let _ = write_atomic(&p, &txt);
        }
    }

    pub fn projects_path(&self) -> PathBuf {
        PathBuf::from(&self.projects_dir)
    }

    /// All scan roots: the primary projects folder first, then the
    /// extra folders (trimmed, non-empty, de-duplicated).
    pub fn projects_paths(&self) -> Vec<PathBuf> {
        let mut out = vec![self.projects_path()];
        for d in &self.extra_dirs {
            let d = d.trim();
            if d.is_empty() {
                continue;
            }
            let p = PathBuf::from(d);
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// A saved gallery filter combination ("smart collection"):
/// stack kind label / triage status key / tag, all optional.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct FilterPreset {
    pub name: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
}

/// Machine-local run overrides for one repository (Settings are
/// never committed to the repo): each non-empty field beats the
/// corresponding hub.json value when plans are built.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct RunOverride {
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub install: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
}

/// Parse "KEY=value" lines (the override editor's env field).
/// Blank lines and #-comments are skipped; Err names the bad line.
pub fn parse_env_lines(text: &str) -> Result<std::collections::BTreeMap<String, String>, String> {
    let mut out = std::collections::BTreeMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once('=') {
            Some((k, v)) if !k.trim().is_empty() => {
                out.insert(k.trim().to_string(), v.trim().to_string());
            }
            _ => return Err(line.to_string()),
        }
    }
    Ok(out)
}

/// Exportable curation metadata (Settings → «Экспорт разметки»):
/// everything the user marked by hand, keyed by repository base
/// name, so the curation of a big collection survives ~/.labshub.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Curation {
    #[serde(default)]
    pub hidden: Vec<String>,
    #[serde(default)]
    pub pinned: Vec<String>,
    #[serde(default)]
    pub statuses: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub notes: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub tags: std::collections::BTreeMap<String, Vec<String>>,
}

impl Config {
    pub fn export_curation(&self) -> Curation {
        Curation {
            hidden: self.hidden.clone(),
            pinned: self.pinned.clone(),
            statuses: self.statuses.clone(),
            notes: self.notes.clone(),
            tags: self.tags.clone(),
        }
    }

    /// Merge imported curation: lists are unioned, maps overwritten
    /// per key, tags unioned per repo. Returns (hidden added,
    /// pinned added, statuses set, notes set, repos tagged).
    pub fn import_curation(&mut self, c: Curation) -> (usize, usize, usize, usize, usize) {
        let mut h = 0;
        for x in c.hidden {
            if !self.hidden.contains(&x) {
                self.hidden.push(x);
                h += 1;
            }
        }
        let mut p = 0;
        for x in c.pinned {
            if !self.pinned.contains(&x) {
                self.pinned.push(x);
                p += 1;
            }
        }
        let s = c.statuses.len();
        self.statuses.extend(c.statuses);
        let n = c.notes.len();
        self.notes.extend(c.notes);
        // Tags union per repository (re-normalized defensively:
        // the file may have been hand-edited).
        let mut tg = 0;
        for (base, list) in c.tags {
            let mut changed = false;
            for raw in &list {
                if self.add_tag(&base, raw) {
                    changed = true;
                }
            }
            if changed {
                tg += 1;
            }
        }
        (h, p, s, n, tg)
    }
}

/// Canonical tag form: trimmed, lowercase, no leading '#', first
/// whitespace-separated token, at most 32 bytes. None = unusable.
pub fn normalize_tag(raw: &str) -> Option<String> {
    let t = raw.trim().trim_start_matches('#').trim().to_lowercase();
    let t = t.split_whitespace().next().unwrap_or("");
    if t.is_empty() || t.len() > 32 {
        None
    } else {
        Some(t.to_string())
    }
}

impl Config {
    /// Add a tag to a repo (normalized, deduped, kept sorted).
    /// Returns true when the set actually changed.
    pub fn add_tag(&mut self, base: &str, raw: &str) -> bool {
        let Some(tag) = normalize_tag(raw) else {
            return false;
        };
        let list = self.tags.entry(base.to_string()).or_default();
        if list.contains(&tag) {
            return false;
        }
        list.push(tag);
        list.sort();
        true
    }

    /// Remove a tag; empty entries are dropped. True when changed.
    pub fn remove_tag(&mut self, base: &str, tag: &str) -> bool {
        let Some(list) = self.tags.get_mut(base) else {
            return false;
        };
        let before = list.len();
        list.retain(|t| t != tag);
        let changed = list.len() != before;
        if list.is_empty() {
            self.tags.remove(base);
        }
        changed
    }
}

/// ~/.labshub — config, preview cache, shared dependency stores.
pub fn data_dir() -> PathBuf {
    let d = home_dir().join(".labshub");
    let _ = std::fs::create_dir_all(&d);
    d
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// Daily config snapshots (config-YYYYMMDD.json, last 7 kept).
pub fn backups_dir() -> PathBuf {
    let d = data_dir().join("backups");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Insurance patches saved just before a mirror reset threw
/// local work away (see Git::sync_repo_keep).
pub fn discarded_dir() -> PathBuf {
    let d = data_dir().join("discarded");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Persistent activity journal (JSON Lines, rotated to ~500).
pub fn journal_path() -> PathBuf {
    data_dir().join("journal.jsonl")
}

/// Full operational log of the hub itself (startup, sync, self-update,
/// errors) — as opposed to the per-project run logs. Fed into the
/// diagnostics report the app can push for remote debugging.
pub fn hub_log_path() -> PathBuf {
    data_dir().join("labshub.log")
}

pub fn previews_dir() -> PathBuf {
    let d = data_dir().join("previews");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Last measured folder sizes (project id → bytes), persisted so
/// cards and the Disk window have numbers immediately at startup.
/// Values are re-measured in the background each session anyway.
/// One-generation backup of the main config (see Config::save/load).
pub fn backup_path() -> PathBuf {
    data_dir().join("config.json.bak")
}

/// Write via a sibling temp file + rename, so a crash mid-write
/// can never truncate the previous good file.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Newest daily config snapshot, if any.
fn newest_daily_backup() -> Option<PathBuf> {
    let rd = std::fs::read_dir(backups_dir()).ok()?;
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| {
                    let n = n.to_string_lossy();
                    n.starts_with("config-") && n.ends_with(".json")
                })
                .unwrap_or(false)
        })
        .max()
}

pub fn load_sizes() -> std::collections::HashMap<String, u64> {
    let path = data_dir().join("sizes.json");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_sizes(sizes: &std::collections::HashMap<String, u64>) {
    if let Ok(text) = serde_json::to_string(sizes) {
        let _ = write_atomic(&data_dir().join("sizes.json"), &text);
    }
}

/// Legacy shared dir under ~/.labshub. Dependency stores proper
/// now live next to the projects folder (see store_root); this
/// remains the fallback and the old pnpm store's location.
pub fn shared_dir() -> PathBuf {
    let d = data_dir().join("shared");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Dependency-store root on the SAME volume as the projects folder.
/// Hard links don't cross volumes, so a store under ~/.labshub
/// silently degrades pnpm/uv to copying files when projects live
/// on another drive. The store sits next to the projects folder
/// as `.labshub-shared` (pnpm-store, uv/pip caches, cargo target).
pub fn store_root(cfg: &Config) -> PathBuf {
    let d = store_root_for(&cfg.projects_path());
    let _ = std::fs::create_dir_all(&d);
    d
}

fn store_root_for(projects: &std::path::Path) -> PathBuf {
    match projects.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(".labshub-shared"),
        _ => shared_dir(),
    }
}

pub fn default_projects_dir() -> PathBuf {
    home_dir().join("LabsHub")
}

#[cfg(test)]
mod curation_tests {
    use super::*;

    #[test]
    fn curation_import_merges() {
        let mut cfg = Config::default();
        cfg.hidden.push("a".into());
        cfg.statuses.insert("a".into(), "work".into());
        let mut incoming = Curation {
            hidden: vec!["a".into(), "b".into()],
            pinned: vec!["b".into()],
            ..Curation::default()
        };
        incoming.statuses.insert("a".into(), "done".into());
        incoming.notes.insert("b".into(), "hi".into());
        incoming
            .tags
            .insert("b".into(), vec!["Ui".into(), "ui".into()]);
        let counts = cfg.import_curation(incoming);
        assert_eq!(counts, (1, 1, 1, 1, 1));
        assert_eq!(cfg.hidden, ["a", "b"]);
        assert_eq!(cfg.statuses.get("a").map(|s| s.as_str()), Some("done"));
        // Export keeps the merged data (roundtrip).
        let back = cfg.export_curation();
        assert_eq!(back.notes.get("b").map(|s| s.as_str()), Some("hi"));
        // Tags were normalized + deduplicated on import.
        assert_eq!(back.tags.get("b"), Some(&vec!["ui".to_string()]));
        assert_eq!(back.pinned, ["b"]);
        // And it survives JSON.
        let text = serde_json::to_string(&back).unwrap();
        let parsed: Curation = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.hidden, ["a", "b"]);
    }

    #[test]
    fn tags_normalize_sort_dedup() {
        let mut cfg = Config::default();
        assert!(cfg.add_tag("repo", "  #UI "));
        assert!(!cfg.add_tag("repo", "ui")); // duplicate after normalize
        assert!(cfg.add_tag("repo", "Parser"));
        assert!(!cfg.add_tag("repo", "   "));
        assert!(!cfg.add_tag("repo", "#"));
        assert_eq!(cfg.tags["repo"], ["parser", "ui"]);
        assert!(cfg.remove_tag("repo", "ui"));
        assert!(!cfg.remove_tag("repo", "ui"));
        assert!(cfg.remove_tag("repo", "parser"));
        assert!(!cfg.tags.contains_key("repo")); // empty entry dropped
        assert_eq!(normalize_tag("  #Two Words "), Some("two".to_string()));
        assert_eq!(normalize_tag(""), None);
    }
}

#[cfg(test)]
mod store_tests {
    use super::*;

    #[test]
    fn store_root_sits_next_to_projects() {
        let p = std::path::Path::new("/data/projects/LabsHub");
        assert_eq!(
            store_root_for(p),
            std::path::Path::new("/data/projects/.labshub-shared")
        );
        // A bare relative folder has no usable parent: fall back.
        let rel = std::path::Path::new("LabsHub");
        assert_eq!(store_root_for(rel), shared_dir());
    }

    #[test]
    fn env_lines_parse() {
        let m = parse_env_lines("A=1\n# comment\n\n B = two \n").unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(m["B"], "two");
        assert!(parse_env_lines("NOPE").is_err());
        assert!(parse_env_lines("=v").is_err());
        assert!(parse_env_lines("").unwrap().is_empty());
    }

    #[test]
    fn projects_paths_primary_first_dedup() {
        let cfg = Config {
            projects_dir: "/data/main".into(),
            extra_dirs: vec![
                "/data/extra".into(),
                "/data/main".into(),
                "  ".into(),
                "/data/extra".into(),
                " /data/third ".into(),
            ],
            ..Config::default()
        };
        let paths = cfg.projects_paths();
        assert_eq!(
            paths,
            [
                PathBuf::from("/data/main"),
                PathBuf::from("/data/extra"),
                PathBuf::from("/data/third")
            ]
        );
    }

    #[test]
    fn smart_defaults_are_on() {
        let c = Config::default();
        assert!(c.pnpm_for_npm);
        assert!(c.shared_rust_target);
        assert!(c.auto_clean_artifacts);
        assert!(c.auto_self_update);
        assert!(!c.auto_clone);
        assert!(c.npm_fallback.is_empty());
        // Fields missing from an old config.json take the same
        // defaults (when the struct parses from an empty object).
        if let Ok(parsed) = serde_json::from_str::<Config>("{}") {
            assert!(parsed.pnpm_for_npm && parsed.shared_rust_target);
            assert!(parsed.auto_clean_artifacts);
            assert!(parsed.auto_self_update);
            assert!(!parsed.auto_clone);
        }
    }
}

#[cfg(test)]
mod io_tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("labshub-io-{}-{name}", std::process::id()))
    }

    #[test]
    fn write_atomic_replaces_and_leaves_no_tmp() {
        let p = temp_file("atomic.json");
        let _ = std::fs::remove_file(&p);
        write_atomic(&p, "one").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "one");
        write_atomic(&p, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "two");
        assert!(!p.with_extension("tmp").exists());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn load_falls_back_to_backup_when_main_is_corrupt() {
        let main = temp_file("config.json");
        let bak = temp_file("config.json.bak");
        let good = Config {
            repo_filter: "keepme".into(),
            ..Config::default()
        };
        std::fs::write(&bak, serde_json::to_string(&good).unwrap()).unwrap();
        std::fs::write(&main, "{ torn write").unwrap();
        let loaded = Config::load_from(&main, &bak);
        assert_eq!(loaded.repo_filter, "keepme");
        // A readable main file wins over the backup.
        let newer = Config {
            repo_filter: "main".into(),
            ..Config::default()
        };
        std::fs::write(&main, serde_json::to_string(&newer).unwrap()).unwrap();
        assert_eq!(Config::load_from(&main, &bak).repo_filter, "main");
        let _ = std::fs::remove_file(&main);
        let _ = std::fs::remove_file(&bak);
    }
}
