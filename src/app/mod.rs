//! Labs Hub application state and frame orchestration.
//!
//! Feature areas live in the submodules below; each holds a
//! slice of `impl App` (or the free helpers it needs).

use crate::config::Config;
use crate::git::Git;
use crate::github::RepoInfo;
use crate::msg::Msg;
use crate::preview;
use crate::project::{
    build_plans, detect, has_own_preview, load_local, resolve_preview, scan_dir, CmdSpec,
    InstallAuto, Kind, Project, ServerPlan, State,
};
use crate::runner::{
    build_command, free_port, new_log_buf, push_log, run_captured, spawn_server, LogBuf, Running,
};
use crate::util::{find_exe, par_for_each, slug};
use egui::{
    Align2, Color32, FontId, Pos2, Rect, RichText, Rounding, Sense, Stroke, TextureHandle, Vec2,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

mod cards;
mod chrome;
mod compare;
mod disk;
mod diskops;
mod dispatch;
mod gallery;
mod gitops;
mod groups;
mod helpers;
mod previews;
mod project_page;
mod run;
mod selfupd;
mod settings;
mod sync;
mod theme;
mod windows;

pub(crate) use self::cards::*;
pub(crate) use self::helpers::*;
pub(crate) use self::theme::*;

#[derive(PartialEq, Clone, Copy)]
enum Filter {
    All,
    Running,
    Recent,
    Local,
    Cloud,
    Dirty,
    Updates,
    Stale,
    Hidden,
}

/// Gallery filter buttons in order, with their labels.
const FILTERS: [(Filter, &str); 9] = [
    (Filter::All, "Все"),
    (Filter::Running, "Запущенные"),
    (Filter::Recent, "Недавние"),
    (Filter::Local, "Локальные"),
    (Filter::Cloud, "Облачные"),
    (Filter::Dirty, "С изменениями"),
    (Filter::Updates, "Есть обновления"),
    (Filter::Stale, "Давно не трогали"),
    (Filter::Hidden, "Скрытые"),
];

/// A repository group counts as stale when its newest known commit
/// is older than this (and there is a known commit at all).
const STALE_AFTER_SECS: i64 = 60 * 86_400;

fn is_stale_group(members: &[&Project], now_ts: i64) -> bool {
    members
        .iter()
        .filter_map(|p| p.last_commit_ts)
        .max()
        .is_some_and(|ts| now_ts - ts > STALE_AFTER_SECS)
}

/// One applied update for the «Что нового» digest (session-scoped).
struct WhatsNewEntry {
    id: String,
    name: String,
    base: String,
    subjects: Vec<String>,
    total: usize,
    at: i64,
}

#[derive(PartialEq, Clone, Copy)]
enum DiskSort {
    /// Biggest repo groups first.
    Size,
    /// Least recently active first (cleanup candidates).
    Stale,
}

/// UI intents collected during rendering, executed afterwards.
pub(crate) enum Action {
    CardClicked(String),
    /// Ctrl+click / Space: toggle a gallery group in the multi-selection.
    ToggleMulti(String),
    Run(String),
    Stop(String),
    Restart(String),
    OpenBrowser(String),
    OpenFolder(String),
    OpenEditor(String),
    /// Open a terminal in the project folder.
    OpenTerminal(String),
    OpenGitHub(String),
    /// Open an arbitrary URL in the browser (e.g. a commit page).
    OpenUrl(String),
    Clone(String),
    Pull(String),
    /// Pull every behind local copy of this repo group (badge click).
    PullGroup(String),
    Install(String),
    LoadBranches(String),
    RefreshBranches(String),
    LoadCommits(String, String),
    SelectHistoryBranch(String, String),
    LoadCloudBranches(String),
    /// Download a cloud repo and prepare this branch (no auto-run).
    CloneBranch(String, String),
    OpenCommit(String, crate::git::CommitInfo),
    MeasureSize(String),
    CleanArtifacts(String),
    OpenBranch(String, String),
    EnterProject(String),
    RefreshPreview(String),
    ToggleLogs(String),
    AskDelete(String),
    /// Pin/unpin a repository (by base name) to the top of the gallery.
    TogglePin(String),
    /// Hide/show a repository (by base name) in the gallery.
    ToggleHide(String),
    /// Hide every other version of this repository's name family.
    HideFamilySiblings(String),
    /// Pick a copy for diff comparison (first pick arms, second runs).
    ComparePick(String),
    /// Open the note editor for a repository (by base name).
    EditNote(String),
    /// Open the local run-override editor for a repository.
    EditOverride(String),
    /// Open the built-in README viewer for a project id.
    ShowReadme(String),
    /// Set/clear a repository triage status ("" = clear).
    SetStatus(String, &'static str),
    /// Run an extra hub.json command by index (build/test/…).
    RunExtra(String, usize),
    /// Select a not-yet-downloaded branch card (anchor id, branch);
    /// downloading itself needs the explicit button on the card.
    SelectGhost(String, String),
}

/// A network operation requested while GitHub was unreachable;
/// replayed automatically once a sync succeeds again.
pub(crate) enum QueuedOp {
    Clone(String),
    CloneBranch(String, String),
    Pull(String),
    PullGroup(String),
}

/// Draft of the local run-override editor (all text; parsed on save).
#[derive(Clone)]
struct OverrideDraft {
    run: String,
    install: String,
    port: String,
    env: String,
}

type ReadmeState = (String, String, Option<Result<String, String>>);

pub struct App {
    cfg: Config,
    egui_ctx: egui::Context,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    projects: Vec<Project>,
    running: HashMap<String, Running>,
    logs: HashMap<String, LogBuf>,
    previews: HashMap<String, TextureHandle>,
    preview_tried: HashSet<String>,
    /// Last frame each loaded preview was on screen (LRU eviction).
    preview_seen: HashMap<String, u64>,
    frame_no: u64,
    branches: HashMap<String, Vec<String>>,
    branches_loading: HashSet<String>,
    /// Base name of the repository whose branch page is open (None = gallery).
    open_repo: Option<String>,
    /// anchor id → branches deleted on the remote.
    gone: HashMap<String, Vec<String>>,
    /// (anchor id, branch) → recent commits of that branch.
    commits: HashMap<(String, String), Vec<crate::git::CommitInfo>>,
    commits_loading: HashSet<(String, String)>,
    /// Branch chosen in the history section: (repo base, branch).
    history_sel: Option<(String, String)>,
    /// base name → branches of a not-yet-cloned repo (GitHub API).
    cloud_branches: HashMap<String, Result<Vec<String>, String>>,
    cloud_branches_loading: HashSet<String>,
    /// repo name → branch to prepare right after its clone lands
    /// (a cloud page branch pick).
    branch_after_clone: HashMap<String, String>,
    /// project id → measured folder size in bytes.
    dir_sizes: HashMap<String, u64>,
    /// Ids measured this session (dir_sizes may hold last session's
    /// persisted values until the background refresh lands).
    sizes_fresh: HashSet<String>,
    /// Persisted size cache needs flushing (debounced in update).
    sizes_dirty: bool,
    sizes_saved_at: Instant,
    /// Copy to re-clone right after its deletion lands (diagnostics
    /// «Скачать заново» repair for broken copies).
    pending_reclone: Option<String>,
    /// Copies whose in-flight install runs on pnpm (a failure gets
    /// one automatic npm retry, remembered per repository).
    install_pnpm: HashSet<String>,
    /// Selected ghost branch card on the project page:
    /// (anchor project id, branch). Selection alone downloads
    /// nothing — the card's button does.
    ghost_sel: Option<(String, String)>,
    /// Last sync probe could not reach GitHub (or the token
    /// failed): network operations queue instead of erroring out.
    offline: bool,
    /// Operations waiting for connectivity (drained on next OK sync).
    op_queue: Vec<QueuedOp>,
    /// Human-readable GitHub access problem from the last sync
    /// probe; shown as a slim banner while it lasts.
    token_broken: Option<String>,
    /// Store prune worker is running (button disabled meanwhile).
    pruning_stores: bool,
    /// Disk-budget heads-up already shown this session.
    budget_warned: bool,
    /// Crashed servers waiting for an automatic restart: (id, when).
    pending_restarts: Vec<(String, Instant)>,
    /// Auto-restart attempts spent per server: id -> (count, last try).
    auto_restarts: HashMap<String, (u8, Instant)>,
    /// Log panel: show only error lines.
    log_errors_only: bool,
    /// Active gallery tag filter.
    tag_filter: Option<String>,
    /// Project-page tag input draft: (repo base it belongs to, text).
    tag_draft: (String, String),
    /// Open local run-override editor: (repo base, draft).
    override_edit: Option<(String, OverrideDraft)>,
    /// Project-page "new scene" name input.
    scene_draft: String,
    /// "Create from template" dialog state.
    template_open: bool,
    template_pick: Option<String>,
    template_name: String,
    template_owner: String,
    template_private: bool,
    template_busy: bool,
    /// Open this base's page as soon as it appears locally
    /// (template creation landing): (base, when requested).
    pending_open_base: Option<(String, Instant)>,
    /// Keyboard-selected gallery group (base), arrows + Enter.
    gallery_sel: Option<String>,
    /// Multi-selected gallery groups (bases) for bulk actions.
    gallery_multi: std::collections::HashSet<String>,
    /// Bulk "add tag" draft in the selection bar.
    bulk_tag_draft: Option<String>,
    /// Grid columns from the last gallery frame (keyboard math).
    gallery_cols: usize,
    /// Card height from the last gallery frame (scroll stride).
    gallery_card_h: f32,
    /// Pending one-shot scroll offset for the gallery (keyboard follow).
    gallery_scroll: Option<f32>,
    /// Startup scene already launched this session.
    startup_scene_done: bool,
    /// Command palette (Ctrl+K) state.
    palette_open: bool,
    palette_query: String,
    palette_sel: usize,
    /// Full-text content search window state.
    content_open: bool,
    content_query: String,
    content_busy: bool,
    content_hits: Vec<(String, crate::util::FileHit)>,
    /// Query the current hits belong to (stale results dropped).
    content_done_query: String,
    /// Activity journal window state (events loaded lazily on open).
    journal_open: bool,
    journal_events: Vec<crate::util::JournalEvent>,
    journal_filter: String,
    journal_dirty: bool,
    journal_count: u64,
    /// Filename-search hits of the last content search: (id, rel path).
    content_name_hits: Vec<(String, String)>,
    /// "Find in log" filter text of the log panel.
    log_find: String,
    /// New filter-preset name being typed in the top bar.
    preset_draft: Option<String>,
    /// Folder-name collisions from the latest scan:
    /// (folder, root that won, root that was skipped).
    scan_collisions: Vec<(String, String, String)>,
    /// System tray icon + its event channel (None if unavailable).
    tray: Option<crate::tray::Tray>,
    /// Tray creation attempted this session.
    tray_tried: bool,
    /// Running-server count last pushed into the tray tooltip.
    tray_count: usize,
    /// Window hidden to the tray (close-to-tray); unhidden by tray Show.
    window_hidden: bool,
    /// A real quit is in progress (self-update restart or tray "Выйти"):
    /// let the window actually close instead of cancelling it into the tray.
    force_close: bool,
    /// Unix seconds of the last UI frame; the self-heal watchdog reads this to
    /// tell a live app from a frozen one (0 until the first frame runs).
    ui_tick: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Folder-watch fingerprint of the scan roots (names only).
    roots_sig: u64,
    /// Last folder-watch poll.
    last_roots_poll: Instant,
    /// Artifact autopilot already ran this session.
    auto_cleaned: bool,
    /// First-run wizard dialog state.
    welcome_open: bool,
    welcome_dir: String,
    welcome_token: String,
    /// GitHub API quota (remaining, limit) from the last repo fetch.
    api_rate: Option<(u32, u32)>,
    measuring: HashSet<String>,
    /// Cloud repos whose README preview fetch was attempted this session.
    cloud_preview_tried: HashSet<String>,
    /// Cloud cards currently on screen waiting for a README preview.
    cloud_preview_queue: std::collections::VecDeque<(String, crate::github::RepoInfo)>,
    cloud_preview_busy: bool,
    /// Measured shared-cache sizes for Settings (label, bytes).
    cache_sizes: Vec<(String, u64)>,
    /// Settings → Диагностика: last environment probe results.
    diag: Option<Vec<crate::util::ToolInfo>>,
    diag_busy: bool,
    /// Restart-previous-servers pass already did its job.
    resume_done: bool,
    /// Repository bases visible in the gallery last frame (after
    /// search + filter) — the target set for bulk actions.
    visible_bases: Vec<String>,
    /// Window geometry waiting to become stable before it is saved.
    geom_pending: Option<(crate::config::WindowGeom, Instant)>,
    search: String,
    /// Query the extra search index below was built for.
    search_index_q: String,
    /// Bases matching the current query via note/README text.
    search_extra: HashSet<String>,
    filter: Filter,
    settings_open: bool,
    disk_open: bool,
    disk_sort: DiskSort,
    draft: Config,
    show_token: bool,
    /// Last token diagnostics (from sync or the «Проверить» button).
    token_info: Option<crate::github::TokenInfo>,
    token_checking: bool,
    token_status: Option<String>,
    /// Private repos in the latest sync response (for the token hint).
    last_sync_private: Option<usize>,
    private_hint_shown: bool,
    /// Newer commit of Labs Hub itself on GitHub, if any.
    update_latest: Option<String>,
    update_checking: bool,
    update_status: Option<String>,
    update_hint_shown: bool,
    /// Update requested: waiting for background work to go quiet.
    update_pending: bool,
    /// Update worker (pull + build) is running.
    update_building: bool,
    log_target: Option<String>,
    confirm_delete: Option<String>,
    /// «Очистить артефакты везде» in progress: (copies left, bytes
    /// freed so far) — per-copy toasts are folded into one summary.
    bulk_clean: Option<(usize, u64)>,
    /// Disk window: repo bases selected for bulk copy deletion.
    disk_selected: HashSet<String>,
    /// Disk window: bulk delete armed (awaiting confirmation click).
    disk_delete_armed: bool,
    /// Bulk copy deletion in progress: (copies left, total).
    bulk_delete: Option<(usize, usize)>,
    toasts: Vec<(String, Instant)>,
    last_sync: Instant,
    syncing: bool,
    open_when_ready: HashSet<String>,
    run_after_clone: HashSet<String>,
    run_after_install: HashSet<String>,
    installed_once: HashSet<String>,
    /// Projects whose last run/install failed this session (red
    /// «ошибка» chip on the card; click opens the log). Tracked
    /// separately because State::Error gets wiped by state changes.
    failed_runs: HashSet<String>,
    /// «Что нового»: applied updates this session, newest first.
    whatsnew: Vec<WhatsNewEntry>,
    whatsnew_unseen: usize,
    whatsnew_open: bool,
    /// Copy picked as the diff base («Сравнить с другой копией…»).
    compare_from: Option<String>,
    /// Pair currently being compared/shown: (a, b) copy ids.
    compare_pair: Option<(String, String)>,
    compare_lines: Option<Result<Vec<crate::git::NumStat>, String>>,
    compare_open: bool,
    /// File opened inside the compare window: (path, loaded diff).
    compare_file: Option<(String, Option<Result<String, String>>)>,
    /// README viewer state: (project id, title, loaded text).
    readme: Option<ReadmeState>,
    /// Running-servers overview window is open.
    servers_open: bool,
    /// Unix time of the last completed sync cycle (top-bar hint).
    last_sync_ok_ts: Option<i64>,
    /// Gallery stack filter (None = all stacks).
    kind_filter: Option<Kind>,
    /// Note editor state: (repo base, draft text).
    note_edit: Option<(String, String)>,
    /// Gallery triage-status filter (None = any status).
    status_filter: Option<&'static str>,
    /// (checked, total) of the running sync check pass, if any.
    sync_progress: Option<(usize, usize)>,
    /// full_names from the last successful GitHub repo list —
    /// local copies absent from it count as missing on GitHub.
    github_names: Option<HashSet<String>>,
    started: bool,
    /// CI screenshot mode (`--screenshot <path> --frames N`).
    shot: Option<Shot>,
}

/// State for the one-shot CI screenshot: after `after` frames, request a
/// viewport screenshot, save it as PNG and exit the app.
struct Shot {
    path: std::path::PathBuf,
    after: u32,
    frame: u32,
    requested: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_style(&cc.egui_ctx);
        let cfg = Config::load();
        let draft = cfg.clone();
        let first_run = cfg.token.is_empty();
        let in_tray = cfg.in_tray;
        let (tx, rx) = channel();
        let ui_tick = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        // Independent of the UI loop: lets a frozen app still self-update
        // (see selfupd::start_selfheal).
        selfupd::start_selfheal(ui_tick.clone());
        Self {
            cfg,
            ui_tick,
            egui_ctx: cc.egui_ctx.clone(),
            tx,
            rx,
            projects: Vec::new(),
            running: HashMap::new(),
            logs: HashMap::new(),
            previews: HashMap::new(),
            preview_seen: HashMap::new(),
            frame_no: 0,
            preview_tried: HashSet::new(),
            branches: HashMap::new(),
            branches_loading: HashSet::new(),
            open_repo: None,
            gone: HashMap::new(),
            commits: HashMap::new(),
            commits_loading: HashSet::new(),
            history_sel: None,
            cloud_branches: HashMap::new(),
            cloud_branches_loading: HashSet::new(),
            branch_after_clone: HashMap::new(),
            dir_sizes: crate::config::load_sizes(),
            sizes_fresh: HashSet::new(),
            sizes_dirty: false,
            sizes_saved_at: Instant::now(),
            pending_reclone: None,
            install_pnpm: HashSet::new(),
            ghost_sel: None,
            offline: false,
            op_queue: Vec::new(),
            token_broken: None,
            pruning_stores: false,
            budget_warned: false,
            pending_restarts: Vec::new(),
            auto_restarts: HashMap::new(),
            log_errors_only: false,
            tag_filter: None,
            tag_draft: (String::new(), String::new()),
            override_edit: None,
            scene_draft: String::new(),
            template_open: false,
            template_pick: None,
            template_name: String::new(),
            template_owner: String::new(),
            template_private: true,
            template_busy: false,
            pending_open_base: None,
            gallery_sel: None,
            gallery_multi: std::collections::HashSet::new(),
            bulk_tag_draft: None,
            gallery_cols: 1,
            gallery_card_h: CARD_H,
            gallery_scroll: None,
            startup_scene_done: false,
            palette_open: false,
            palette_query: String::new(),
            palette_sel: 0,
            content_open: false,
            content_query: String::new(),
            content_busy: false,
            content_hits: Vec::new(),
            content_done_query: String::new(),
            journal_open: false,
            journal_events: Vec::new(),
            journal_filter: String::new(),
            journal_dirty: true,
            journal_count: 0,
            content_name_hits: Vec::new(),
            log_find: String::new(),
            preset_draft: None,
            scan_collisions: Vec::new(),
            tray: None,
            tray_tried: false,
            tray_count: usize::MAX,
            window_hidden: in_tray,
            force_close: false,
            roots_sig: 0,
            last_roots_poll: Instant::now(),
            auto_cleaned: false,
            welcome_open: false,
            welcome_dir: String::new(),
            welcome_token: String::new(),
            api_rate: None,
            measuring: HashSet::new(),
            cloud_preview_tried: HashSet::new(),
            cloud_preview_queue: Default::default(),
            cloud_preview_busy: false,
            cache_sizes: Vec::new(),
            diag: None,
            diag_busy: false,
            resume_done: false,
            visible_bases: Vec::new(),
            geom_pending: None,
            search: String::new(),
            search_index_q: String::new(),
            search_extra: HashSet::new(),
            filter: Filter::All,
            settings_open: first_run,
            disk_open: false,
            disk_sort: DiskSort::Size,
            draft,
            show_token: false,
            token_info: None,
            token_checking: false,
            token_status: None,
            last_sync_private: None,
            private_hint_shown: false,
            update_latest: None,
            update_checking: false,
            update_status: None,
            update_hint_shown: false,
            update_pending: false,
            update_building: false,
            log_target: None,
            confirm_delete: None,
            bulk_clean: None,
            disk_selected: HashSet::new(),
            disk_delete_armed: false,
            bulk_delete: None,
            toasts: Vec::new(),
            last_sync: Instant::now(),
            syncing: false,
            open_when_ready: HashSet::new(),
            run_after_clone: HashSet::new(),
            run_after_install: HashSet::new(),
            installed_once: HashSet::new(),
            failed_runs: HashSet::new(),
            whatsnew: Vec::new(),
            whatsnew_unseen: 0,
            whatsnew_open: false,
            compare_from: None,
            compare_pair: None,
            compare_lines: None,
            compare_open: false,
            compare_file: None,
            readme: None,
            servers_open: false,
            last_sync_ok_ts: None,
            kind_filter: None,
            note_edit: None,
            status_filter: None,
            sync_progress: None,
            github_names: None,
            started: false,
            shot: None,
        }
    }

    /// `--screenshot <path> --frames N`: render N frames, save PNG, exit.
    pub fn arm_screenshot(&mut self, path: std::path::PathBuf, after: u32) {
        self.settings_open = false; // keep the gallery visible in the shot
        self.shot = Some(Shot {
            path,
            after,
            frame: 0,
            requested: false,
        });
    }

    fn screenshot_tick(&mut self, ctx: &egui::Context) {
        if self.shot.is_none() {
            return;
        }
        let shot_event = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = shot_event {
            if let Some(shot) = &self.shot {
                let [w, h] = image.size;
                let mut bytes = Vec::with_capacity(w * h * 4);
                for px in &image.pixels {
                    bytes.extend_from_slice(&px.to_srgba_unmultiplied());
                }
                if let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                    let _ = img.save(&shot.path);
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if let Some(shot) = &mut self.shot {
            shot.frame += 1;
            ctx.request_repaint();
            if shot.frame >= shot.after && !shot.requested {
                shot.requested = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
            }
            if shot.frame > shot.after + 900 {
                // Never hang CI even if the screenshot event gets lost.
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    // -- small helpers ------------------------------------------------------

    fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    fn project_mut(&mut self, id: &str) -> Option<&mut Project> {
        self.projects.iter_mut().find(|p| p.id == id)
    }

    fn set_state(&mut self, id: &str, s: State) {
        if let Some(p) = self.project_mut(id) {
            p.state = s;
        }
    }

    fn log_buf(&mut self, id: &str) -> LogBuf {
        self.logs
            .entry(id.to_string())
            .or_insert_with(new_log_buf)
            .clone()
    }

    fn toast(&mut self, msg: impl Into<String>) {
        let mut msg = msg.into();
        // Toasts are a glance channel: cap monster texts (git
        // errors) so they stay a few readable lines.
        if msg.chars().count() > 300 {
            msg = msg.chars().take(300).collect::<String>() + "…";
        }
        self.toasts.push((msg, Instant::now()));
        while self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    fn spawn<F>(&self, f: F)
    where
        F: FnOnce(Sender<Msg>, egui::Context) + Send + 'static,
    {
        let tx = self.tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || f(tx, ctx));
    }

    fn sort_projects(&mut self) {
        let running = &self.running;
        self.projects.sort_by(|a, b| {
            let rank = |p: &Project| {
                if running.contains_key(&p.id) {
                    0
                } else if p.is_local() {
                    1
                } else {
                    2
                }
            };
            rank(a)
                .cmp(&rank(b))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }

    fn upsert(&mut self, p: Project) {
        if let Some(old) = self.projects.iter_mut().find(|x| x.id == p.id) {
            *old = p;
        } else {
            self.projects.push(p);
        }
        self.sort_projects();
    }

    // -- background jobs ----------------------------------------------------

    /// Persist which servers are running right now so they can be
    /// resumed after a restart (including a self-update restart).
    /// Current OS-window geometry, if sane (not minimized/degenerate).
    fn current_window_geom(&self, ctx: &egui::Context) -> Option<crate::config::WindowGeom> {
        if self.shot.is_some() {
            return None; // CI screenshot size must not overwrite the user's
        }
        ctx.input(|i| {
            let v = i.viewport();
            if v.minimized == Some(true) {
                return None;
            }
            let maximized = v.maximized == Some(true);
            let outer = v.outer_rect?;
            let inner = v.inner_rect?;
            if !maximized && (inner.width() < 300.0 || inner.height() < 200.0) {
                return None;
            }
            Some(if maximized {
                // Keep the last windowed rect; remember only the flag.
                match self.cfg.window {
                    Some(mut prev) => {
                        prev.maximized = true;
                        prev
                    }
                    None => crate::config::WindowGeom {
                        x: outer.left(),
                        y: outer.top(),
                        w: inner.width(),
                        h: inner.height(),
                        maximized,
                    },
                }
            } else {
                crate::config::WindowGeom {
                    x: outer.left(),
                    y: outer.top(),
                    w: inner.width(),
                    h: inner.height(),
                    maximized,
                }
            })
        })
    }

    /// Persist the main-window size/position, debounced: write once
    /// the rect stays unchanged for a moment so drag-resizing does
    /// not spam config writes.
    fn track_window_geom(&mut self, ctx: &egui::Context) {
        match self.current_window_geom(ctx) {
            Some(g) if Some(g) != self.cfg.window => {
                let stable = matches!(&self.geom_pending, Some((p, since)) if *p == g && since.elapsed() > Duration::from_millis(600));
                if stable {
                    self.cfg.window = Some(g);
                    self.cfg.save();
                    self.geom_pending = None;
                } else if self.geom_pending.as_ref().map(|(p, _)| *p) != Some(g) {
                    self.geom_pending = Some((g, Instant::now()));
                    ctx.request_repaint_after(Duration::from_millis(650));
                }
            }
            _ => self.geom_pending = None,
        }
    }

    fn save_window_geom_now(&mut self) {
        let ctx = self.egui_ctx.clone();
        if let Some(g) = self.current_window_geom(&ctx) {
            if Some(g) != self.cfg.window {
                self.cfg.window = Some(g);
                self.cfg.save();
            }
        }
    }

    fn draw_toasts(&self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        // Explicit column width: without it the auto-sized Area
        // collapses wrapping labels to their longest word.
        let w = dialog_w(ctx, 380.0);
        egui::Area::new(egui::Id::new("toasts"))
            .anchor(Align2::LEFT_BOTTOM, Vec2::new(14.0, -34.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width(w);
                for (msg, _) in &self.toasts {
                    egui::Frame::none()
                        .fill(C_CARD_HOVER)
                        .rounding(Rounding::same(2.0))
                        .stroke(Stroke::new(1.0_f32, C_BORDER_HOVER))
                        .inner_margin(egui::Margin::symmetric(10 as _, 6 as _))
                        .show(ui, |ui| {
                            ui.label(RichText::new(msg.as_str()).size(12.5).color(C_TEXT));
                        });
                    ui.add_space(6.0);
                }
            });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Liveness for the self-heal watchdog: proves the UI loop is ticking.
        self.ui_tick.store(
            crate::self_update::now_secs(),
            std::sync::atomic::Ordering::Relaxed,
        );
        if !self.started {
            self.started = true;
            // Probe the environment once in the background (health scan); the
            // result feeds Settings → Диагностика and the gallery readiness.
            self.ensure_diag_tools();
            // Paint the cloud gallery from the on-disk repo list
            // right away (and have «нет на GitHub» data offline);
            // the sync that follows revalidates it.
            if let Some(cache) = crate::github::load_repo_cache() {
                self.last_sync_private = Some(cache.repos.iter().filter(|r| r.private).count());
                self.github_names = Some(cache.repos.iter().map(|r| r.full_name.clone()).collect());
                self.merge_repos(cache.repos);
            }
            // Restore the persisted gallery filters.
            self.status_filter = match self.cfg.filter_status.as_deref() {
                Some("work") => Some("work"),
                Some("done") => Some("done"),
                Some("dead") => Some("dead"),
                _ => None,
            };
            self.kind_filter = self
                .cfg
                .filter_kind
                .as_deref()
                .and_then(crate::project::Kind::from_label);
            self.tag_filter = self.cfg.filter_tag.clone();
            self.start_scan();
            if !self.cfg.welcomed {
                if self.cfg.token.is_empty() {
                    self.welcome_open = true;
                    self.welcome_dir = self.cfg.projects_dir.clone();
                    self.welcome_token = self.cfg.token.clone();
                } else {
                    // A working setup from before the wizard existed.
                    self.cfg.welcomed = true;
                    self.cfg.save();
                }
            }
        }
        self.handle_msgs(ctx);
        self.frame_no += 1;
        // Keep GPU memory bounded: drop preview textures that have
        // been off-screen for a while (they reload from disk cache).
        if self.previews.len() > 240 {
            let now = self.frame_no;
            let stale: Vec<String> = self
                .previews
                .keys()
                .filter(|id| {
                    self.preview_seen
                        .get(id.as_str())
                        .is_none_or(|f| *f + 3 < now)
                })
                .cloned()
                .collect();
            for id in stale {
                self.previews.remove(&id);
                self.preview_tried.remove(&id);
                self.preview_seen.remove(&id);
            }
        }
        // Flush the persisted folder-size cache (debounced).
        if self.sizes_dirty && self.sizes_saved_at.elapsed() > Duration::from_secs(5) {
            self.sizes_saved_at = Instant::now();
            self.sizes_dirty = false;
            crate::config::save_sizes(&self.dir_sizes);
        }
        self.maybe_begin_update();
        self.tick_restarts(ctx);
        // Folder watch: notice projects added/removed externally
        // (e.g. cloned via GitHub Desktop) between syncs.
        if self.last_roots_poll.elapsed() > Duration::from_secs(20) {
            self.last_roots_poll = Instant::now();
            let sig = crate::util::roots_signature(&self.cfg.projects_paths());
            if self.roots_sig == 0 {
                self.roots_sig = sig;
            } else if sig != self.roots_sig {
                self.roots_sig = sig;
                self.start_scan();
            }
        }
        // Ctrl+K / Cmd+K toggles the command palette.
        if ctx.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::K)) {
            self.palette_open = !self.palette_open;
            if self.palette_open {
                self.palette_query.clear();
                self.palette_sel = 0;
                ctx.memory_mut(|m| m.request_focus(egui::Id::new("palette_search")));
            }
        }
        // Ctrl+F / Cmd+F jumps into the gallery search.
        if ctx.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::F)) {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("hub_search")));
        }
        // Drag-and-drop: dropped folders are copied into the
        // projects folder in the background.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            self.handle_dropped(dropped);
        }

        if self.cfg.update_interval_min > 0
            && !self.cfg.token.is_empty()
            && self.last_sync.elapsed()
                >= Duration::from_secs(self.cfg.update_interval_min as u64 * 60)
        {
            self.start_sync();
        }

        let busy = self.syncing
            || !self.running.is_empty()
            || self
                .projects
                .iter()
                .any(|p| matches!(p.state, State::Busy(_)));
        if busy
            || self.log_target.is_some()
            || !self.toasts.is_empty()
            || self.update_pending
            || self.update_building
        {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
        self.toasts
            .retain(|(_, t)| t.elapsed() < Duration::from_secs(4));

        let mut actions: Vec<Action> = Vec::new();
        self.top_bar(ctx);
        self.status_bar(ctx);
        self.log_panel(ctx, &mut actions);
        self.gallery(ctx, &mut actions);
        self.settings_window(ctx);
        self.delete_window(ctx);
        self.disk_window(ctx, &mut actions);
        self.whatsnew_window(ctx, &mut actions);
        self.compare_window(ctx);
        self.servers_window(ctx, &mut actions);
        self.note_window(ctx);
        self.override_window(ctx);
        self.content_search_window(ctx);
        self.palette_window(ctx);
        self.journal_window(ctx);
        // Template creation landing: once the fresh clone shows up
        // as a local project, open its page (give up after 10 min).
        if let Some((base, since)) = self.pending_open_base.clone() {
            if self
                .projects
                .iter()
                .any(|p| p.is_local() && base_of_project(p) == base)
            {
                self.pending_open_base = None;
                self.open_repo = Some(base);
            } else if since.elapsed() > Duration::from_secs(600) {
                self.pending_open_base = None;
            }
        }
        self.template_window(ctx);
        // Template creation landing: once the fresh clone shows up
        // as a local project, open its page (give up after 10 min).
        if let Some((base, since)) = self.pending_open_base.clone() {
            if self
                .projects
                .iter()
                .any(|p| p.is_local() && base_of_project(p) == base)
            {
                self.pending_open_base = None;
                self.open_repo = Some(base);
            } else if since.elapsed() > Duration::from_secs(600) {
                self.pending_open_base = None;
            }
        }
        // Close-to-tray: the X button MINIMIZES the window instead of
        // quitting; only the tray "Выйти" (TrayCmd::Quit) actually closes.
        // Screenshot mode keeps its deterministic close. egui 0.29 signals a
        // close via the viewport's close_requested(); we cancel the exit and
        // minimize (NOT hide — a hidden window stops WM_PAINT on Windows, so
        // eframe would never call update() again and tray clicks would be
        // lost). State is remembered so a restart restores it.
        if self.shot.is_none() && !self.force_close && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.window_hidden = true;
            self.cfg.in_tray = true;
            self.cfg.save();
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        // System tray: created once on the first frame (never in
        // screenshot mode), then polled for menu/click commands.
        if !self.tray_tried {
            self.tray_tried = true;
            crate::util::hub_log(&format!(
                "[startup] Labs Hub {} ({} {}) launched",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ));
            if self.shot.is_none() {
                self.tray = crate::tray::Tray::new(self.egui_ctx.clone());
            }
            // Restored straight to the tray (was minimized before a
            // restart): minimize now so the render loop keeps running and
            // tray commands stay responsive.
            if self.shot.is_none() && self.window_hidden {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }
        if self.tray.is_some() {
            let cmds: Vec<crate::tray::TrayCmd> = match &self.tray {
                Some(t) => {
                    let mut v = Vec::new();
                    while let Ok(cmd) = t.rx.try_recv() {
                        v.push(cmd);
                    }
                    v
                }
                None => Vec::new(),
            };
            for cmd in cmds {
                match cmd {
                    crate::tray::TrayCmd::Show => {
                        if self.window_hidden {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                            self.window_hidden = false;
                            self.cfg.in_tray = false;
                            self.cfg.save();
                        }
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus)
                    }
                    crate::tray::TrayCmd::StopAll => {
                        let ids: Vec<String> = self.running.keys().cloned().collect();
                        let n = ids.len();
                        for id in ids {
                            self.do_stop(&id);
                        }
                        if n > 0 {
                            self.toast(format!("Остановлено серверов: {n}"));
                        }
                    }
                    crate::tray::TrayCmd::SendLog => {
                        self.toast("Собираю и отправляю диагностику…");
                        // Prefer the repo around the running exe; fall back to
                        // the working tree inside push_diagnostics.
                        let exe_root = std::env::current_exe()
                            .ok()
                            .and_then(|e| crate::self_update::find_repo_root_upwards(&e));
                        self.spawn(move |_tx, _ctx| {
                            match crate::util::push_diagnostics(
                                exe_root.as_deref(),
                                "manual (tray)",
                            ) {
                                Ok(()) => crate::util::hub_log("[diagnostics] pushed (manual)"),
                                Err(e) => {
                                    crate::util::hub_log(&format!("[diagnostics] push failed: {e}"))
                                }
                            }
                        });
                    }
                    crate::tray::TrayCmd::Quit => {
                        self.force_close = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                    }
                }
            }
            if let Some(t) = &self.tray {
                let n = self.running.len();
                if n != self.tray_count {
                    self.tray_count = n;
                    t.set_count(n);
                }
            }
        }
        self.readme_window(ctx);
        self.welcome_window(ctx);
        self.draw_toasts(ctx);
        for a in actions {
            self.execute(a);
        }
        self.track_window_geom(ctx);
        self.screenshot_tick(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_window_geom_now();
        self.persist_running();
        for r in self.running.values() {
            r.stop();
        }
    }
}
