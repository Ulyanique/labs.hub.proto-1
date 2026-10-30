use crate::config::{shared_dir, Config};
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

// ---------------------------------------------------------------------------
// Palette & geometry — strict dark minimalism
// ---------------------------------------------------------------------------

// ArtCraft-inspired: near-black surfaces, hairline strokes.
const C_BG: Color32 = Color32::from_rgb(10, 10, 11);
const C_CARD: Color32 = Color32::from_rgb(13, 13, 15);
const C_CARD_HOVER: Color32 = Color32::from_rgb(20, 20, 23);
const C_BORDER: Color32 = Color32::from_rgb(34, 34, 39);
const C_BORDER_HOVER: Color32 = Color32::from_rgb(66, 66, 74);
const C_TEXT: Color32 = Color32::from_rgb(238, 238, 240);
const C_DIM: Color32 = Color32::from_rgb(131, 131, 139);
const C_GREEN: Color32 = Color32::from_rgb(63, 185, 80);
const C_AMBER: Color32 = Color32::from_rgb(210, 153, 34);
const C_RED: Color32 = Color32::from_rgb(248, 81, 73);
const C_BLUE: Color32 = Color32::from_rgb(88, 166, 255);

const CARD_W: f32 = 292.0;
const PREVIEW_H: f32 = 128.0;
const CARD_H: f32 = PREVIEW_H + 180.0;
const GAP: f32 = 14.0;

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
enum Action {
    CardClicked(String),
    Run(String),
    Stop(String),
    Restart(String),
    OpenBrowser(String),
    OpenFolder(String),
    OpenEditor(String),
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
    /// Open the built-in README viewer for a project id.
    ShowReadme(String),
    /// Set/clear a repository triage status ("" = clear).
    SetStatus(String, &'static str),
    /// Run an extra hub.json command by index (build/test/…).
    RunExtra(String, usize),
}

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
    readme: Option<(String, String, Option<Result<String, String>>)>,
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
        let (tx, rx) = channel();
        Self {
            cfg,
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

    fn start_scan(&mut self) {
        let dir = self.cfg.projects_path();
        let token = self.cfg.token.clone();
        self.spawn(move |tx, ctx| {
            let _ = std::fs::create_dir_all(&dir);
            let git = Git::new(&token);
            let projects = scan_dir(&dir, &git);
            send(&tx, &ctx, Msg::Scanned(projects));
        });
    }

    /// Full sync: fetch repo list → clone missing → fast-forward clean repos.
    fn start_sync(&mut self) {
        if self.syncing {
            return;
        }
        if self.cfg.token.is_empty() {
            self.start_scan();
            return;
        }
        self.syncing = true;
        self.last_sync = Instant::now();
        self.sync_progress = None;
        let cfg = self.cfg.clone();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&cfg.token);
            let dir = cfg.projects_path();
            let _ = std::fs::create_dir_all(&dir);
            // Cheap account probe first: powers the "private repos missing"
            // diagnostics in Settings (one tiny extra request per sync).
            send(
                &tx,
                &ctx,
                Msg::TokenChecked(crate::github::check_token(&cfg.token)),
            );
            // Silent self-update probe against our own repo/branch.
            send(
                &tx,
                &ctx,
                Msg::UpdateChecked(crate::github::fetch_latest_commit(
                    &cfg.token,
                    crate::self_update::SELF_REPO,
                    crate::self_update::current_branch(),
                )),
            );
            // Conditional revalidation: an unchanged repo list costs
            // one 304 instead of re-downloading every page.
            let cache = crate::github::load_repo_cache();
            let etag = cache.as_ref().and_then(|c| c.etag.clone());
            match crate::github::fetch_repos(&cfg.token, etag.as_deref()) {
                Ok(fetch) => {
                    use crate::github::ReposFetch;
                    let repos = match fetch {
                        ReposFetch::Fresh { repos, etag, rate } => {
                            crate::github::save_repo_cache(etag.clone(), &repos);
                            send(
                                &tx,
                                &ctx,
                                Msg::Repos(Ok(ReposFetch::Fresh {
                                    repos: repos.clone(),
                                    etag,
                                    rate,
                                })),
                            );
                            repos
                        }
                        ReposFetch::NotModified { rate } => {
                            send(&tx, &ctx, Msg::Repos(Ok(ReposFetch::NotModified { rate })));
                            cache.map(|c| c.repos).unwrap_or_default()
                        }
                    };
                    if cfg.auto_clone {
                        let todo: Vec<&RepoInfo> = repos
                            .iter()
                            .filter(|r| {
                                filter_match(&cfg.repo_filter, &r.name)
                                    && !dir.join(&r.name).exists()
                            })
                            .collect();
                        for repo in &todo {
                            send(&tx, &ctx, Msg::CloneStarted(repo.name.clone()));
                        }
                        // A first sync over hundreds of repos is mostly
                        // network wait — clone a few in parallel.
                        let txc = tx.clone();
                        let ctxc = ctx.clone();
                        par_for_each(&todo, 3, |repo| {
                            let dest = dir.join(&repo.name);
                            let result = git
                                .clone_repo(&repo.clone_url, &dest, cfg.partial_clone)
                                .map(|_| attach_repo(load_local(dest.clone(), &git), repo));
                            send(
                                &txc,
                                &ctxc,
                                Msg::Cloned {
                                    key: repo.name.clone(),
                                    result,
                                },
                            );
                        });
                    }
                    let locals = scan_dir(&dir, &git);
                    let checks: Vec<(String, PathBuf)> = locals
                        .iter()
                        .filter_map(|lp| {
                            lp.path
                                .clone()
                                .filter(|p| Git::is_repo(p))
                                .map(|p| (lp.id.clone(), p))
                        })
                        .collect();
                    // fetch + ff-check every local repo, a few at a time.
                    let txc = tx.clone();
                    let ctxc = ctx.clone();
                    let force = cfg.force_sync;
                    let auto_update = cfg.auto_update;
                    let total = checks.len();
                    let done_counter = std::sync::atomic::AtomicUsize::new(0);
                    par_for_each(&checks, 4, |(id, path)| {
                        let out = if auto_update {
                            git.sync_repo(path, force)
                        } else {
                            git.fetch_state(path)
                        };
                        let n = done_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                        send(&txc, &ctxc, Msg::SyncProgress { done: n, total });
                        send(
                            &txc,
                            &ctxc,
                            Msg::Checked {
                                id: id.clone(),
                                updated: out.updated,
                                dirty: out.dirty,
                                branch: out.branch,
                                behind: out.behind,
                                discarded: out.discarded,
                                deps_changed: out.deps_changed,
                                new_commits: out.new_commits,
                                new_count: out.new_count,
                            },
                        );
                    });
                }
                Err(e) => send(&tx, &ctx, Msg::Repos(Err(e))),
            }
            send(&tx, &ctx, Msg::SyncDone);
        });
    }

    fn do_clone(&mut self, id: &str, then_run: bool) {
        let repo = match self.project(id).and_then(|p| p.repo.clone()) {
            Some(r) => r,
            None => return,
        };
        if then_run {
            self.run_after_clone.insert(id.to_string());
        }
        self.set_state(id, State::Busy("Клонирование"));
        let cfg = self.cfg.clone();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&cfg.token);
            let dir = cfg.projects_path();
            let _ = std::fs::create_dir_all(&dir);
            let dest = dir.join(&repo.name);
            let result = if dest.exists() {
                Ok(load_local(dest, &git))
            } else {
                git.clone_repo(&repo.clone_url, &dest, cfg.partial_clone)
                    .map(|_| load_local(dest, &git))
            };
            let result = result.map(|p| attach_repo(p, &repo));
            send(
                &tx,
                &ctx,
                Msg::Cloned {
                    key: repo.name.clone(),
                    result,
                },
            );
        });
    }

    // -- running projects ---------------------------------------------------

    fn do_run(&mut self, id: &str, open_browser: bool) {
        if self.running.contains_key(id) {
            return;
        }
        if matches!(self.project(id).map(|p| &p.state), Some(State::Busy(_))) {
            return;
        }
        let snap = self
            .project(id)
            .map(|p| (p.path.clone(), p.hub.port, p.name.clone()));
        let (path_opt, hub_port, name) = match snap {
            Some(s) => s,
            None => return,
        };
        let path = match path_opt {
            Some(p) => p,
            None => {
                self.do_clone(id, true);
                return;
            }
        };
        if open_browser {
            self.open_when_ready.insert(id.to_string());
        }
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.cfg.recent_runs.insert(id.to_string(), now_ts);
        self.cfg.save();
        let used: HashSet<u16> = self.running.values().map(|r| r.port).collect();
        let port = match hub_port.or_else(|| free_port(self.cfg.base_port, &used)) {
            Some(p) => p,
            None => {
                self.toast("Нет свободных портов");
                return;
            }
        };
        let plans = match self
            .project(id)
            .map(|p| build_plans(p, &self.cfg, &shared_dir(), port))
        {
            Some(Ok(pl)) => pl,
            Some(Err(e)) => {
                self.toast(format!("{name}: {e}"));
                let logs = self.log_buf(id);
                push_log(
                    &logs,
                    format!("[labshub] Не удалось подготовить запуск: {e}"),
                );
                self.failed_runs.insert(id.to_string());
                self.set_state(id, State::Error(e));
                return;
            }
            None => return,
        };
        let need_install = match (&plans.install, plans.auto) {
            (Some(_), InstallAuto::IfModulesMissing) => !path.join("node_modules").exists(),
            (Some(_), InstallAuto::OncePerSession) => !self.installed_once.contains(id),
            _ => false,
        };
        // A sync moved a lockfile/manifest: installed dependencies no
        // longer match the code — reinstall before this run. Without
        // an install step (cargo/go rebuild on their own) the run
        // itself consumes the flag.
        let stale = self.project(id).is_some_and(|p| p.deps_stale);
        let need_install = need_install || (stale && plans.install.is_some());
        if stale && plans.install.is_none() {
            self.clear_deps_stale(id);
        }
        if need_install {
            if let Some(spec) = plans.install.clone() {
                self.run_after_install.insert(id.to_string());
                self.start_install(id, spec, path);
                return;
            }
        }
        self.spawn_project_server(id, plans.server, plans.env, path, port);
    }

    fn start_install(&mut self, id: &str, spec: CmdSpec, path: PathBuf) {
        self.set_state(id, State::Busy("Установка"));
        let logs = self.log_buf(id);
        push_log(&logs, "[labshub] Установка зависимостей…".to_string());
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let result = run_captured(&spec, &path, &logs, &[]);
            send(&tx, &ctx, Msg::Installed { id: id2, result });
        });
    }

    /// Run one extra hub.json command (build/test/lint…) with live
    /// logs, mirroring installs. Refuses while the copy is busy.
    fn do_run_extra(&mut self, id: &str, idx: usize) {
        let Some(p) = self.project(id) else { return };
        if matches!(p.state, State::Busy(_)) {
            self.toast("Копия занята другой операцией");
            return;
        }
        let Some(path) = p.path.clone() else { return };
        let Some(cmd) = p
            .hub
            .commands
            .get(idx)
            .filter(|c| !c.run.trim().is_empty())
            .cloned()
        else {
            return;
        };
        let env: Vec<(String, String)> = p
            .hub
            .env
            .as_ref()
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        let label = if cmd.name.trim().is_empty() {
            cmd.run.clone()
        } else {
            cmd.name.clone()
        };
        let spec = CmdSpec::Shell(cmd.run.clone());
        self.log_target = Some(id.to_string());
        self.set_state(id, State::Busy("Команда"));
        let logs = self.log_buf(id);
        push_log(&logs, format!("[labshub] Команда «{label}»: {}", cmd.run));
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let result = run_captured(&spec, &path, &logs, &env);
            send(
                &tx,
                &ctx,
                Msg::CommandDone {
                    id: id2,
                    label,
                    result,
                },
            );
        });
    }

    /// Open the README viewer: local file first, GitHub as fallback.
    fn do_show_readme(&mut self, id: &str) {
        let Some(p) = self.project(id) else { return };
        let name = p.name.clone();
        let path = p.path.clone();
        let repo_full = p
            .repo_full_name
            .clone()
            .or_else(|| p.repo.as_ref().map(|r| r.full_name.clone()));
        self.readme = Some((id.to_string(), name, None));
        let token = self.cfg.token.clone();
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let result = (|| -> Result<String, String> {
                if let Some(dir) = &path {
                    for cand in [
                        "README.md",
                        "readme.md",
                        "Readme.md",
                        "README.txt",
                        "readme.txt",
                        "README",
                    ] {
                        if let Ok(txt) = std::fs::read_to_string(dir.join(cand)) {
                            return Ok(txt);
                        }
                    }
                }
                match &repo_full {
                    Some(full) => crate::github::fetch_readme_text(&token, full),
                    None => Err("README не найден ни локально, ни на GitHub".to_string()),
                }
            })();
            // Cap so a giant README can't stall rendering.
            let result = result.map(|txt| {
                if txt.len() > 200_000 {
                    let mut end = 200_000;
                    while end > 0 && !txt.is_char_boundary(end) {
                        end -= 1;
                    }
                    format!("{}\n\n[…обрезано…]", &txt[..end])
                } else {
                    txt
                }
            });
            send(&tx, &ctx, Msg::ReadmeReady { id: id2, result });
        });
    }

    fn do_install(&mut self, id: &str) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        let plans = match self
            .project(id)
            .map(|p| build_plans(p, &self.cfg, &shared_dir(), self.cfg.base_port))
        {
            Some(Ok(pl)) => pl,
            Some(Err(e)) => {
                self.toast(e);
                return;
            }
            None => return,
        };
        match plans.install {
            Some(spec) => {
                self.log_target = Some(id.to_string());
                self.start_install(id, spec, path);
            }
            None => self.toast("Для этого проекта установка не требуется"),
        }
    }

    fn spawn_project_server(
        &mut self,
        id: &str,
        plan: ServerPlan,
        env: Vec<(String, String)>,
        path: PathBuf,
        port: u16,
    ) {
        let logs = self.log_buf(id);
        match spawn_server(
            id,
            &plan,
            &env,
            &path,
            port,
            logs,
            self.tx.clone(),
            self.egui_ctx.clone(),
        ) {
            Ok(r) => {
                let url_now = r.url();
                self.running.insert(id.to_string(), r);
                self.failed_runs.remove(id);
                self.persist_running();
                self.set_state(id, State::Idle);
                self.sort_projects();
                if let Some(u) = url_now {
                    self.on_url_ready(id, &u);
                }
            }
            Err(e) => {
                self.toast(e.clone());
                let logs = self.log_buf(id);
                push_log(&logs, format!("[labshub] {e}"));
                self.failed_runs.insert(id.to_string());
                self.set_state(id, State::Error(e));
            }
        }
    }

    fn do_stop(&mut self, id: &str) {
        self.open_when_ready.remove(id);
        if let Some(r) = self.running.remove(id) {
            r.stop();
            self.set_state(id, State::Idle);
            self.persist_running();
            self.sort_projects();
        }
    }

    fn on_url_ready(&mut self, id: &str, url: &str) {
        if !self.running.contains_key(id) {
            return;
        }
        if self.open_when_ready.remove(id) && self.cfg.open_browser_on_run {
            let suffix = self
                .project(id)
                .and_then(|p| p.hub.path.clone())
                .unwrap_or_default();
            let full = format!("{}{}", url.trim_end_matches('/'), suffix);
            let _ = open::that(&full);
        }
        let has_own = self
            .project(id)
            .and_then(|p| p.path.as_ref())
            .map(|p| has_own_preview(p))
            .unwrap_or(false);
        if !has_own {
            self.capture_preview(id, url.to_string());
        }
    }

    fn capture_preview(&mut self, id: &str, url: String) {
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            std::thread::sleep(Duration::from_millis(1400));
            if let Some(browser) = preview::find_browser() {
                let out = preview::cache_path(&id2);
                if preview::capture(&browser, &url, &out).is_ok() {
                    send(&tx, &ctx, Msg::PreviewReady { id: id2, path: out });
                }
            }
        });
    }

    fn do_refresh_preview(&mut self, id: &str) {
        if let Some(u) = self.running.get(id).and_then(|r| r.url()) {
            self.capture_preview(id, u);
            return;
        }
        self.previews.remove(id);
        self.preview_tried.remove(id);
        let path = self.project(id).and_then(|p| p.path.clone());
        if let Some(path) = path {
            let found = resolve_preview(id, &path);
            if found.is_none() {
                self.toast("Запустите проект — превью снимется автоматически");
            }
            if let Some(p) = self.project_mut(id) {
                p.preview_path = found;
            }
        }
    }

    // -- git operations -----------------------------------------------------

    fn do_pull(&mut self, id: &str) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if !Git::is_repo(&path) {
            self.toast("Это не git-репозиторий");
            return;
        }
        self.set_state(id, State::Busy("Обновление"));
        let token = self.cfg.token.clone();
        let force = self.cfg.force_sync;
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let out = git.sync_repo(&path, force);
            let msg = if out.discarded {
                "Сброшено к состоянию GitHub (локальные изменения удалены)"
            } else if out.dirty {
                "Обновление пропущено: есть локальные изменения"
            } else if out.updated {
                "Обновлено до последней версии"
            } else {
                "Уже актуально"
            };
            send(&tx, &ctx, Msg::Toast(msg.to_string()));
            send(
                &tx,
                &ctx,
                Msg::Checked {
                    id: id2,
                    updated: out.updated,
                    dirty: out.dirty,
                    branch: out.branch,
                    behind: out.behind,
                    discarded: out.discarded,
                    deps_changed: out.deps_changed,
                    new_commits: out.new_commits,
                    new_count: out.new_count,
                },
            );
        });
    }

    fn load_branches(&mut self, id: &str) {
        if self.branches_loading.contains(id) {
            return;
        }
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if !Git::is_repo(&path) {
            return;
        }
        self.branches_loading.insert(id.to_string());
        let token = self.cfg.token.clone();
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let _ = git.fetch(&path);
            let branches = git.branches(&path);
            let gone = git.gone_branches(&path);
            send(
                &tx,
                &ctx,
                Msg::Branches {
                    id: id2,
                    branches,
                    gone,
                },
            );
        });
    }

    /// Repository groups for the gallery: every repository is ONE card,
    /// its local copies (main + branch variants) live inside, on the
    /// project page. Returns (base, representative index, local copies).
    /// Other repository bases in the same name family (iterations
    /// of one idea), freshest first, excluding `base` itself.
    fn family_siblings(&self, base: &str) -> Vec<String> {
        let key = crate::util::family_key(base);
        let mut seen: Vec<(String, i64)> = Vec::new();
        for p in &self.projects {
            let b = base_of_project(p);
            if b == base || crate::util::family_key(&b) != key {
                continue;
            }
            let ts = p.last_commit_ts.unwrap_or(0);
            match seen.iter_mut().find(|(x, _)| x == &b) {
                Some((_, t)) => *t = (*t).max(ts),
                None => seen.push((b, ts)),
            }
        }
        seen.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        seen.into_iter().map(|(b, _)| b).collect()
    }

    fn family_count(&self, base: &str) -> usize {
        self.family_siblings(base).len() + 1
    }

    /// Local copy whose GitHub repository vanished (deleted,
    /// renamed, or the token lost access), judged against the last
    /// successful repository list. Unknown until one arrives.
    fn missing_on_github(&self, p: &Project) -> bool {
        if !p.is_local() {
            return false;
        }
        let (Some(names), Some(full)) = (&self.github_names, &p.repo_full_name) else {
            return false;
        };
        !names.contains(full)
    }

    fn repo_groups(&self) -> Vec<(String, usize, usize)> {
        let mut groups: Vec<(String, usize, usize)> = Vec::new();
        // Base → position in `groups` (was: linear find per project).
        let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (i, p) in self.projects.iter().enumerate() {
            let base = base_of_project(p);
            // Prefer the main local copy as the face of the group,
            // then any local variant, then the cloud card.
            let score = if p.is_local() && p.variant_of.is_none() {
                0
            } else if p.is_local() {
                1
            } else {
                2
            };
            match index.get(&base).copied() {
                Some(gi) => {
                    let g = &mut groups[gi];
                    let cur = &self.projects[g.1];
                    let cur_score = if cur.is_local() && cur.variant_of.is_none() {
                        0
                    } else if cur.is_local() {
                        1
                    } else {
                        2
                    };
                    if score < cur_score {
                        g.1 = i;
                    }
                    if p.is_local() {
                        g.2 += 1;
                    }
                }
                None => {
                    index.insert(base.clone(), groups.len());
                    groups.push((base, i, usize::from(p.is_local())));
                }
            }
        }
        groups
    }

    /// Project id whose git repo provides the branch list for a group
    /// (the main copy if present, else any local copy).
    fn branch_anchor(&self, base: &str) -> Option<String> {
        let mut fallback: Option<String> = None;
        for p in &self.projects {
            if base_of_project(p) != base || !p.is_local() {
                continue;
            }
            if p.variant_of.is_none() {
                return Some(p.id.clone());
            }
            if fallback.is_none() {
                fallback = Some(p.id.clone());
            }
        }
        fallback
    }

    /// Measure every local project whose size is unknown (background,
    /// two walkers max — big node_modules/target trees are slow to walk).
    fn measure_missing_sizes(&mut self) {
        let todo: Vec<(String, PathBuf)> = self
            .projects
            .iter()
            .filter(|p| {
                p.is_local() && !self.sizes_fresh.contains(&p.id) && !self.measuring.contains(&p.id)
            })
            .filter_map(|p| p.path.clone().map(|path| (p.id.clone(), path)))
            .collect();
        if todo.is_empty() {
            return;
        }
        for (id, _) in &todo {
            self.measuring.insert(id.clone());
        }
        self.spawn(move |tx, ctx| {
            let txc = tx.clone();
            let ctxc = ctx.clone();
            par_for_each(&todo, 2, |(id, path)| {
                let bytes = crate::util::dir_size(path);
                send(
                    &txc,
                    &ctxc,
                    Msg::DirSize {
                        id: id.clone(),
                        bytes,
                    },
                );
            });
        });
    }

    /// Fetch README-based previews for cloud cards (no clone needed).
    /// Results are cached in the previews dir; repos without a usable
    /// image get a ".none" marker so we don't re-ask GitHub for a week.
    /// Queue a README-preview fetch for one cloud project whose
    /// card is on screen. Lazy on purpose: with hundreds of cloud
    /// repos, nothing downloads for cards nobody scrolls to.
    fn ensure_cloud_preview(&mut self, id: &str) {
        if self.cfg.token.is_empty() || self.cloud_preview_tried.contains(id) {
            return;
        }
        let Some(p) = self.project(id) else { return };
        if p.is_local() || p.preview_path.is_some() {
            return;
        }
        let Some(repo) = p.repo.clone() else { return };
        self.cloud_preview_tried.insert(id.to_string());
        // A fresh ".none" marker means "no usable image recently".
        let marker = crate::config::previews_dir().join(format!("{}.none", slug(id)));
        let week_ago = std::time::SystemTime::now()
            .checked_sub(std::time::Duration::from_secs(7 * 86_400))
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        let fresh_marker = std::fs::metadata(&marker)
            .and_then(|m| m.modified())
            .map(|m| m > week_ago)
            .unwrap_or(false);
        if fresh_marker {
            return;
        }
        self.cloud_preview_queue.push_back((id.to_string(), repo));
        self.pump_cloud_previews();
    }

    /// Run the next queued preview batch in the background (one
    /// batch at a time; Msg::CloudPreviewBatchDone pumps further).
    fn pump_cloud_previews(&mut self) {
        if self.cloud_preview_busy || self.cloud_preview_queue.is_empty() {
            return;
        }
        self.cloud_preview_busy = true;
        let take = self.cloud_preview_queue.len().min(8);
        let todo: Vec<(String, crate::github::RepoInfo)> =
            self.cloud_preview_queue.drain(..take).collect();
        let token = self.cfg.token.clone();
        self.spawn(move |tx, ctx| {
            let txc = tx.clone();
            let ctxc = ctx.clone();
            par_for_each(&todo, 2, |(id, repo)| {
                let done = (|| -> Option<std::path::PathBuf> {
                    let text = crate::github::fetch_readme_text(&token, &repo.full_name).ok()?;
                    let branch = repo.default_branch.as_deref().unwrap_or("main");
                    // A failed or undecodable candidate must not kill
                    // the whole preview (READMEs lead with badges);
                    // tiny files are likely icons — keep them only as
                    // a fallback while looking for a real screenshot.
                    let mut fallback: Option<(Vec<u8>, &'static str)> = None;
                    for target in crate::project::readme_image_targets(&text)
                        .into_iter()
                        .take(6)
                    {
                        let low = target.to_lowercase();
                        let url = if low.starts_with("http://") || low.starts_with("https://") {
                            target.clone()
                        } else if low.starts_with("//") || low.starts_with("data:") {
                            continue;
                        } else {
                            format!(
                                "https://raw.githubusercontent.com/{}/{}/{}",
                                repo.full_name,
                                branch,
                                target.trim_start_matches("./")
                            )
                        };
                        let Ok(bytes) = crate::github::download_bytes(&token, &url, 6 << 20) else {
                            continue;
                        };
                        let Some(ext) = crate::util::image_kind(&bytes) else {
                            continue;
                        };
                        if bytes.len() < 6144 {
                            if fallback.is_none() {
                                fallback = Some((bytes, ext));
                            }
                            continue;
                        }
                        let path =
                            crate::config::previews_dir().join(format!("{}.{ext}", slug(id)));
                        std::fs::write(&path, &bytes).ok()?;
                        return Some(path);
                    }
                    let (bytes, ext) = fallback?;
                    let path = crate::config::previews_dir().join(format!("{}.{ext}", slug(id)));
                    std::fs::write(&path, &bytes).ok()?;
                    Some(path)
                })();
                match done {
                    Some(path) => send(
                        &txc,
                        &ctxc,
                        Msg::PreviewReady {
                            id: id.clone(),
                            path,
                        },
                    ),
                    None => {
                        let marker =
                            crate::config::previews_dir().join(format!("{}.none", slug(id)));
                        let _ = std::fs::write(&marker, b"");
                    }
                }
            });
            send(&tx, &ctx, Msg::CloudPreviewBatchDone);
        });
    }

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

    /// Remember an applied update for the «Что нового» digest
    /// (newest first, one entry per copy).
    fn compare_pick(&mut self, id: &str) {
        let Some(base) = self.project(id).map(base_of_project) else {
            return;
        };
        match self.compare_from.take() {
            Some(from) if from == id => {
                self.toast("Сравнение отменено");
            }
            Some(from) if self.project(&from).map(base_of_project).as_ref() == Some(&base) => {
                self.start_compare(&from, id);
            }
            _ => {
                self.compare_from = Some(id.to_string());
                self.toast(format!(
                    "Сравнение: выбрана «{id}». Правый клик по другой копии этого проекта — «Сравнить с «{id}»»"
                ));
            }
        }
    }

    fn start_compare(&mut self, a: &str, b: &str) {
        let (Some(path_a), Some(path_b)) = (
            self.project(a).and_then(|p| p.path.clone()),
            self.project(b).and_then(|p| p.path.clone()),
        ) else {
            return;
        };
        self.compare_pair = Some((a.to_string(), b.to_string()));
        self.compare_lines = None;
        self.compare_file = None;
        self.compare_open = true;
        let a2 = a.to_string();
        let b2 = b.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new("");
            let result = (|| {
                let sha_a = git
                    .rev_parse(&path_a, "HEAD")
                    .ok_or_else(|| "У первой копии нет HEAD".to_string())?;
                let sha_b = git
                    .rev_parse(&path_b, "HEAD")
                    .ok_or_else(|| "У второй копии нет HEAD".to_string())?;
                git.diff_numstat(&path_a, &sha_a, &sha_b)
            })();
            send(
                &tx,
                &ctx,
                Msg::DiffReady {
                    a: a2,
                    b: b2,
                    result,
                },
            );
        });
    }

    fn spawn_diff_text(&mut self, a: &str, b: &str, file: String) {
        let (Some(path_a), Some(path_b)) = (
            self.project(a).and_then(|p| p.path.clone()),
            self.project(b).and_then(|p| p.path.clone()),
        ) else {
            return;
        };
        self.compare_file = Some((file.clone(), None));
        let a2 = a.to_string();
        let b2 = b.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new("");
            let result = (|| {
                let sha_a = git
                    .rev_parse(&path_a, "HEAD")
                    .ok_or_else(|| "У первой копии нет HEAD".to_string())?;
                let sha_b = git
                    .rev_parse(&path_b, "HEAD")
                    .ok_or_else(|| "У второй копии нет HEAD".to_string())?;
                git.diff_file(&path_a, &sha_a, &sha_b, &file)
            })();
            send(
                &tx,
                &ctx,
                Msg::DiffTextReady {
                    a: a2,
                    b: b2,
                    path: file,
                    result,
                },
            );
        });
    }

    fn record_whatsnew(&mut self, id: &str, subjects: Vec<String>, count: usize) {
        let (name, base) = match self.project(id) {
            Some(p) => (p.name.clone(), base_of_project(p)),
            None => (id.to_string(), id.to_string()),
        };
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.whatsnew.retain(|e| e.id != id);
        self.whatsnew.insert(
            0,
            WhatsNewEntry {
                id: id.to_string(),
                name,
                base,
                subjects,
                total: count,
                at,
            },
        );
        self.whatsnew.truncate(60);
        if !self.whatsnew_open {
            self.whatsnew_unseen = self.whatsnew_unseen.saturating_add(1);
        }
    }

    fn mark_deps_stale(&mut self, id: &str) {
        if let Some(p) = self.project_mut(id) {
            p.deps_stale = true;
        }
        if !self.cfg.stale_deps.iter().any(|s| s == id) {
            self.cfg.stale_deps.push(id.to_string());
            self.cfg.save();
        }
    }

    fn clear_deps_stale(&mut self, id: &str) {
        if let Some(p) = self.project_mut(id) {
            p.deps_stale = false;
        }
        if self.cfg.stale_deps.iter().any(|s| s == id) {
            self.cfg.stale_deps.retain(|s| s != id);
            self.cfg.save();
        }
    }

    /// Per-filter repository-group counts for the filter buttons,
    /// mirroring the gallery predicate (search/stack excluded).
    fn filter_counts(&self) -> Vec<usize> {
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut counts = vec![0usize; FILTERS.len()];
        // Group membership in one pass (was: full scan per group).
        let mut by_base: std::collections::HashMap<String, Vec<&Project>> =
            std::collections::HashMap::new();
        for p in &self.projects {
            by_base.entry(base_of_project(p)).or_default().push(p);
        }
        for (base, _rep, copies) in self.repo_groups() {
            let members: Vec<&Project> = by_base.get(&base).cloned().unwrap_or_default();
            let is_hidden = self.cfg.hidden.iter().any(|h| h == &base);
            for (i, (f, _)) in FILTERS.iter().enumerate() {
                let ok = match f {
                    Filter::Hidden => is_hidden,
                    _ if is_hidden => false,
                    Filter::All => true,
                    Filter::Running => members.iter().any(|p| self.running.contains_key(&p.id)),
                    Filter::Recent => members
                        .iter()
                        .any(|p| self.cfg.recent_runs.contains_key(&p.id)),
                    Filter::Local => copies > 0,
                    Filter::Cloud => copies == 0,
                    Filter::Dirty => members.iter().any(|p| p.dirty),
                    Filter::Updates => members.iter().any(|p| p.behind > 0),
                    Filter::Stale => is_stale_group(&members, now_ts),
                };
                if ok {
                    counts[i] += 1;
                }
            }
        }
        counts
    }

    /// Hide (or, in the «Скрытые» filter, unhide) every repository
    /// visible under the current search + filters.
    fn toggle_hide_visible(&mut self) {
        let bases = self.visible_bases.clone();
        if bases.is_empty() {
            return;
        }
        let n = bases.len();
        if self.filter == Filter::Hidden {
            self.cfg.hidden.retain(|h| !bases.contains(h));
            self.toast(format!("Возвращено в галерею репозиториев: {n}"));
        } else {
            for b in &bases {
                if !self.cfg.hidden.contains(b) {
                    self.cfg.hidden.push(b.clone());
                }
            }
            self.toast(format!(
                "Скрыто из галереи репозиториев: {n} (вернуть — фильтр «Скрытые»)"
            ));
        }
        self.cfg.save();
    }

    fn toggle_hide(&mut self, base: &str) {
        if let Some(pos) = self.cfg.hidden.iter().position(|h| h == base) {
            self.cfg.hidden.remove(pos);
            self.toast(format!("Снова в галерее: {base}"));
        } else {
            self.cfg.hidden.push(base.to_string());
            if self.open_repo.as_deref() == Some(base) {
                self.open_repo = None;
            }
            self.toast(format!(
                "Скрыто из галереи: {base} (вернуть — фильтр «Скрытые»)"
            ));
        }
        self.cfg.save();
    }

    fn toggle_pin(&mut self, base: &str) {
        if let Some(pos) = self.cfg.pinned.iter().position(|b| b == base) {
            self.cfg.pinned.remove(pos);
        } else {
            self.cfg.pinned.push(base.to_string());
        }
        self.cfg.save();
    }

    /// Clone every visible repository that has no local copy yet
    /// (current search + filter), three downloads at a time.
    fn bulk_clone_visible(&mut self) {
        let groups = self.repo_groups();
        let mut items: Vec<(String, crate::github::RepoInfo)> = Vec::new();
        for base in &self.visible_bases {
            let g = match groups.iter().find(|g| &g.0 == base) {
                Some(g) => g,
                None => continue,
            };
            if g.2 > 0 {
                continue;
            }
            let p = &self.projects[g.1];
            if matches!(p.state, State::Busy(_)) {
                continue;
            }
            if let Some(repo) = &p.repo {
                items.push((p.id.clone(), repo.clone()));
            }
        }
        if items.is_empty() {
            self.toast("Все видимые проекты уже скачаны");
            return;
        }
        for (id, _) in &items {
            self.set_state(id, State::Busy("Клонирование"));
        }
        let total = items.len();
        let cfg = self.cfg.clone();
        self.spawn(move |tx, ctx| {
            use std::sync::atomic::{AtomicUsize, Ordering};
            let done = AtomicUsize::new(0);
            let tx = &tx;
            let ctx = &ctx;
            crate::util::par_for_each(&items, 3, |(_, repo)| {
                let git = Git::new(&cfg.token);
                let dir = cfg.projects_path();
                let _ = std::fs::create_dir_all(&dir);
                let dest = dir.join(&repo.name);
                let result = if dest.exists() {
                    Ok(load_local(dest, &git))
                } else {
                    git.clone_repo(&repo.clone_url, &dest)
                        .map(|_| load_local(dest, &git))
                };
                if result.is_ok() {
                    done.fetch_add(1, Ordering::Relaxed);
                }
                let result = result.map(|p| attach_repo(p, repo));
                send(
                    tx,
                    ctx,
                    Msg::Cloned {
                        key: repo.name.clone(),
                        result,
                    },
                );
            });
            send(
                tx,
                ctx,
                Msg::Toast(format!(
                    "Массовое скачивание завершено: {} из {total}",
                    done.load(Ordering::Relaxed)
                )),
            );
        });
        self.toast(format!("Скачиваю видимые проекты: {total}"));
    }

    /// git-pull the main copy of every visible repository (current
    /// search + filter), four at a time. Dirty trees are skipped by
    /// the usual FF-only sync rules.
    fn bulk_pull_visible(&mut self) {
        let mut items: Vec<(String, PathBuf)> = Vec::new();
        for base in &self.visible_bases {
            let anchor = match self.branch_anchor(base) {
                Some(a) => a,
                None => continue,
            };
            let p = match self.project(&anchor) {
                Some(p) => p,
                None => continue,
            };
            if !p.is_git || matches!(p.state, State::Busy(_)) || self.running.contains_key(&p.id) {
                continue;
            }
            if let Some(path) = &p.path {
                if Git::is_repo(path) {
                    items.push((p.id.clone(), path.clone()));
                }
            }
        }
        if items.is_empty() {
            self.toast("Нет видимых локальных git-проектов для обновления");
            return;
        }
        let total = items.len();
        self.spawn_pulls(items);
        self.toast(format!("Обновляю видимые проекты: {total}"));
    }

    /// Shared pooled git-pull worker: marks items Busy, syncs four at
    /// a time, reports each via Msg::Checked and one summary toast.
    fn spawn_pulls(&mut self, items: Vec<(String, PathBuf)>) {
        for (id, _) in &items {
            self.set_state(id, State::Busy("Обновление"));
        }
        let total = items.len();
        let token = self.cfg.token.clone();
        let force = self.cfg.force_sync;
        self.spawn(move |tx, ctx| {
            use std::sync::atomic::{AtomicUsize, Ordering};
            let updated = AtomicUsize::new(0);
            let tx = &tx;
            let ctx = &ctx;
            crate::util::par_for_each(&items, 4, |(id, path)| {
                let git = Git::new(&token);
                let out = git.sync_repo(path, force);
                if out.updated {
                    updated.fetch_add(1, Ordering::Relaxed);
                }
                send(
                    tx,
                    ctx,
                    Msg::Checked {
                        id: id.clone(),
                        updated: out.updated,
                        dirty: out.dirty,
                        branch: out.branch,
                        behind: out.behind,
                        discarded: out.discarded,
                        deps_changed: out.deps_changed,
                        new_commits: out.new_commits,
                        new_count: out.new_count,
                    },
                );
            });
            send(
                tx,
                ctx,
                Msg::Toast(format!(
                    "Массовое обновление завершено: обновлено {} из {total}",
                    updated.load(Ordering::Relaxed)
                )),
            );
        });
    }

    /// Pull every clean local copy that is behind its upstream (the
    /// top-bar "↓ Обновления: K" counter click). Dirty stragglers are
    /// only counted — they need a human, not a mass action.
    fn pull_all_behind(&mut self) {
        let mut items: Vec<(String, PathBuf)> = Vec::new();
        let mut dirty_behind = 0usize;
        for p in &self.projects {
            if !p.is_git || p.behind == 0 || matches!(p.state, State::Busy(_)) {
                continue;
            }
            if p.dirty && !self.cfg.force_sync {
                dirty_behind += 1;
                continue;
            }
            if self.running.contains_key(&p.id) {
                continue;
            }
            if let Some(path) = &p.path {
                if Git::is_repo(path) {
                    items.push((p.id.clone(), path.clone()));
                }
            }
        }
        if items.is_empty() {
            self.toast(if dirty_behind > 0 {
                "Все отстающие копии — с локальными изменениями: обновите вручную из карточек"
            } else {
                "Все проекты актуальны"
            });
            return;
        }
        let total = items.len();
        self.spawn_pulls(items);
        self.toast(format!(
            "Обновляю отстающие копии: {total}{}",
            if dirty_behind > 0 {
                format!(" (пропущено с локальными изменениями: {dirty_behind})")
            } else {
                String::new()
            }
        ));
    }

    /// Pull every behind local copy of one repo group (gallery badge
    /// click). Dirty copies ride along: sync_repo never touches their
    /// files, it only re-reports the behind count.
    fn pull_group_behind(&mut self, base: &str) {
        let items: Vec<(String, PathBuf)> = self
            .projects
            .iter()
            .filter(|p| {
                base_of_project(p) == base
                    && p.is_git
                    && p.behind > 0
                    && !matches!(p.state, State::Busy(_))
                    && !self.running.contains_key(&p.id)
            })
            .filter_map(|p| p.path.clone().map(|path| (p.id.clone(), path)))
            .collect();
        if items.is_empty() {
            self.toast("Нет копий для обновления (запущены или уже актуальны)");
            return;
        }
        let total = items.len();
        self.spawn_pulls(items);
        self.toast(format!("Обновляю копии «{base}»: {total}"));
    }

    fn persist_running(&mut self) {
        let mut ids: Vec<String> = self.running.keys().cloned().collect();
        ids.sort();
        if ids != self.cfg.running_ids {
            self.cfg.running_ids = ids;
            self.cfg.save();
        }
    }

    /// Re-run whatever was running when Labs Hub last closed.
    fn resume_servers(&mut self) {
        if !self.cfg.resume_running {
            if !self.cfg.running_ids.is_empty() {
                self.cfg.running_ids.clear();
                self.cfg.save();
            }
            return;
        }
        let ids = self.cfg.running_ids.clone();
        let mut resumed = 0usize;
        for id in ids {
            let runnable = self
                .project(&id)
                .map(|p| p.path.is_some() && !matches!(p.state, State::Busy(_)))
                .unwrap_or(false);
            if runnable {
                resumed += 1;
                // No browser burst on resume: servers come back quietly.
                self.do_run(&id, false);
            }
        }
        if resumed > 0 {
            self.toast(format!("Возобновляю серверы: {resumed}"));
        }
    }

    /// Shared caches that live under ~/.labshub (label, dir).
    fn cache_dirs() -> Vec<(String, PathBuf)> {
        let shared = crate::config::shared_dir();
        vec![
            (
                "pnpm store (общие Node-зависимости)".into(),
                shared.join("pnpm-store"),
            ),
            ("npm cache".into(), shared.join("npm-cache")),
            ("pip cache".into(), shared.join("pip-cache")),
            ("превью проектов".into(), crate::config::previews_dir()),
        ]
    }

    fn measure_caches(&mut self) {
        let dirs = Self::cache_dirs();
        self.spawn(move |tx, ctx| {
            let sizes: Vec<(String, u64)> = dirs
                .into_iter()
                .map(|(label, dir)| (label, crate::util::dir_size(&dir)))
                .collect();
            send(&tx, &ctx, Msg::CacheSizes(sizes));
        });
    }

    fn clean_caches(&mut self) {
        if self
            .projects
            .iter()
            .any(|p| matches!(p.state, State::Busy(_)))
        {
            self.toast("Дождитесь окончания установок и других задач");
            return;
        }
        let dirs = Self::cache_dirs();
        self.spawn(move |tx, ctx| {
            let mut freed = 0u64;
            for (_, dir) in &dirs {
                freed += crate::util::dir_size(dir);
                let _ = std::fs::remove_dir_all(dir);
                let _ = std::fs::create_dir_all(dir);
            }
            send(
                &tx,
                &ctx,
                Msg::Toast(format!(
                    "Кэши очищены ({}). Зависимости скачаются заново при надобности",
                    crate::util::human_size(freed)
                )),
            );
            let sizes: Vec<(String, u64)> = dirs.into_iter().map(|(label, _)| (label, 0)).collect();
            send(&tx, &ctx, Msg::CacheSizes(sizes));
        });
    }

    fn do_measure_size(&mut self, id: &str) {
        if self.measuring.contains(id) || self.sizes_fresh.contains(id) {
            return;
        }
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        self.measuring.insert(id.to_string());
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let bytes = crate::util::dir_size(&path);
            send(&tx, &ctx, Msg::DirSize { id: id2, bytes });
        });
    }

    fn do_clean_artifacts(&mut self, id: &str) {
        self.do_stop(id);
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let (freed, names) = crate::project::clean_artifacts(&path);
            send(
                &tx,
                &ctx,
                Msg::ArtifactsCleaned {
                    id: id2,
                    freed,
                    names,
                },
            );
        });
    }

    /// Clean build artifacts in every local copy that is not running
    /// or busy. Per-copy results are folded into one summary toast.
    /// Optional autopilot (Settings): after the first successful
    /// sync of the session, clean build artifacts from copies that
    /// have not been launched in over 90 days. One folded toast.
    fn maybe_auto_clean(&mut self) {
        if !self.cfg.auto_clean_artifacts || self.auto_cleaned || self.bulk_clean.is_some() {
            return;
        }
        self.auto_cleaned = true;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let ids: Vec<String> = self
            .projects
            .iter()
            .filter(|p| {
                p.is_local()
                    && !self.running.contains_key(&p.id)
                    && !matches!(p.state, State::Busy(_))
                    && self
                        .cfg
                        .recent_runs
                        .get(&p.id)
                        .map_or(true, |ts| now - ts > 90 * 86_400)
            })
            .map(|p| p.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        self.bulk_clean = Some((ids.len(), 0));
        for id in &ids {
            self.do_clean_artifacts(id);
        }
    }

    /// Run git gc in every local git copy of a repository group
    /// (Disk window «Сжать (gc)»), then refresh sizes and report.
    fn do_gc_base(&mut self, base: &str) {
        let jobs: Vec<(String, PathBuf)> = self
            .projects
            .iter()
            .filter(|p| base_of_project(p) == base && p.is_local() && p.is_git)
            .filter_map(|p| p.path.clone().map(|path| (p.id.clone(), path)))
            .collect();
        if jobs.is_empty() {
            return;
        }
        let token = self.cfg.token.clone();
        let base = base.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let mut freed = 0u64;
            for (id, path) in &jobs {
                let before = crate::util::dir_size(path);
                if git.gc(path).is_ok() {
                    let after = crate::util::dir_size(path);
                    freed += before.saturating_sub(after);
                    send(
                        &tx,
                        &ctx,
                        Msg::DirSize {
                            id: id.clone(),
                            bytes: after,
                        },
                    );
                }
            }
            send(
                &tx,
                &ctx,
                Msg::Toast(format!(
                    "Сжатие «{base}»: освобождено {}",
                    crate::util::human_size(freed)
                )),
            );
        });
    }

    fn do_clean_all_artifacts(&mut self) {
        if self.bulk_clean.is_some() {
            return;
        }
        let ids: Vec<String> = self
            .projects
            .iter()
            .filter(|p| {
                p.is_local()
                    && !self.running.contains_key(&p.id)
                    && !matches!(p.state, State::Busy(_))
            })
            .map(|p| p.id.clone())
            .collect();
        if ids.is_empty() {
            self.toast("Нет локальных копий для очистки");
            return;
        }
        self.bulk_clean = Some((ids.len(), 0));
        for id in &ids {
            self.do_clean_artifacts(id);
        }
    }

    /// Fill the Disk selection from a preset (replaces previous):
    /// triage-dead repos, or copies not launched in 90+ days.
    fn apply_disk_preset(&mut self, dead: bool) {
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.disk_selected.clear();
        let mut bases: Vec<String> = Vec::new();
        for p in &self.projects {
            if p.is_local() {
                let b = base_of_project(p);
                if !bases.contains(&b) {
                    bases.push(b);
                }
            }
        }
        for base in bases {
            let pick = if dead {
                self.cfg.statuses.get(&base).map(|v| v.as_str()) == Some("dead")
            } else {
                let last_run = self
                    .projects
                    .iter()
                    .filter(|p| base_of_project(p) == base)
                    .filter_map(|p| self.cfg.recent_runs.get(&p.id).copied())
                    .max()
                    .unwrap_or(0);
                now_ts - last_run > 90 * 86_400
            };
            if pick {
                self.disk_selected.insert(base);
            }
        }
        self.disk_delete_armed = false;
        if self.disk_selected.is_empty() {
            self.toast("По этому пресету ничего не нашлось");
        }
    }

    /// Delete every local copy of the Disk-selected repositories:
    /// variants first (worktree removal still finds its parent),
    /// one sequential worker, one summary toast.
    fn do_delete_selected(&mut self) {
        if self.bulk_delete.is_some() {
            return;
        }
        let targets: Vec<(String, PathBuf)> = self
            .projects
            .iter()
            .filter(|p| p.is_local() && self.disk_selected.contains(&base_of_project(p)))
            .filter_map(|p| p.path.clone().map(|path| (p.id.clone(), path)))
            .collect();
        if targets.is_empty() {
            return;
        }
        let mut items: Vec<(String, PathBuf, Option<PathBuf>)> = Vec::new();
        for (id, path) in targets {
            self.do_stop(&id);
            self.set_state(&id, State::Busy("Удаление"));
            let parent: Option<PathBuf> = if Git::is_worktree(&path) {
                let folder = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let base = folder.split('@').next().unwrap_or("").to_string();
                let cand = self.cfg.projects_path().join(base);
                if cand.is_dir() && cand != path {
                    Some(cand)
                } else {
                    None
                }
            } else {
                None
            };
            items.push((id, path, parent));
        }
        items.sort_by_key(|(id, _, _)| !id.contains('@'));
        self.bulk_delete = Some((items.len(), items.len()));
        self.disk_selected.clear();
        let token = self.cfg.token.clone();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            for (id, path, parent) in items {
                let mut done = false;
                if let Some(par) = &parent {
                    done = git.worktree_remove(par, &path).is_ok();
                }
                let result = if done { Ok(()) } else { remove_dir(&path) };
                if let Some(par) = &parent {
                    git.worktree_prune(par);
                }
                send(&tx, &ctx, Msg::Deleted { id, result });
            }
        });
    }

    /// Branch selection from the card menu. Never mutates this folder's
    /// working tree (no in-place checkout — local changes stay untouched):
    /// the branch is opened as a sibling variant card that can run side
    /// by side with this one and be deleted when no longer needed.
    fn do_open_branch(&mut self, id: &str, branch: &str) {
        let base_of = |p: &Project| p.variant_of.clone().or_else(|| p.folder_name());
        // Already the branch of this folder: just run/show this card.
        let (cur, base) = match self.project(id) {
            Some(p) => (p.branch.as_deref() == Some(branch), base_of(p)),
            None => return,
        };
        if cur {
            self.card_clicked(id);
            return;
        }
        // A sibling card (the main copy or another variant) may already
        // have this branch checked out: run/show that one instead of
        // creating a redundant copy.
        let sibling = base.and_then(|base| {
            self.projects
                .iter()
                .find(|q| {
                    q.id != id
                        && q.branch.as_deref() == Some(branch)
                        && base_of(q).as_deref() == Some(base.as_str())
                })
                .map(|q| q.id.clone())
        });
        if let Some(sid) = sibling {
            self.card_clicked(&sid);
            return;
        }
        // Otherwise create the variant (it starts when ready only
        // if "run after install" is enabled in Settings).
        self.do_variant(id, branch);
    }

    /// Fetch the branch list of a not-yet-cloned repo from GitHub so
    /// its project page can show branch cards before any download.
    fn load_cloud_branches(&mut self, base: &str) {
        if self.cloud_branches_loading.contains(base) {
            return;
        }
        let repo = match self
            .projects
            .iter()
            .find(|p| base_of_project(p) == base)
            .and_then(|p| p.repo.clone())
        {
            Some(r) => r,
            None => return,
        };
        self.cloud_branches_loading.insert(base.to_string());
        self.cloud_branches.remove(base);
        let token = self.cfg.token.clone();
        let base2 = base.to_string();
        self.spawn(move |tx, ctx| {
            let result = crate::github::fetch_branches(
                &token,
                &repo.full_name,
                repo.default_branch.as_deref(),
            );
            send(
                &tx,
                &ctx,
                Msg::CloudBranches {
                    base: base2,
                    result,
                },
            );
        });
    }

    /// A branch pick on a cloud project page: clone the repository,
    /// then prepare the chosen branch as its own copy. No auto-run
    /// (unless the setting says so — handled at VariantCreated).
    fn do_clone_branch(&mut self, id: &str, branch: &str) {
        let repo = match self.project(id).and_then(|p| p.repo.clone()) {
            Some(r) => r,
            None => return,
        };
        if repo.default_branch.as_deref() != Some(branch) {
            self.branch_after_clone
                .insert(repo.name.clone(), branch.to_string());
        }
        self.do_clone(id, false);
    }

    fn load_commits(&mut self, id: &str, branch: &str) {
        let key = (id.to_string(), branch.to_string());
        if self.commits_loading.contains(&key) || self.commits.contains_key(&key) {
            return;
        }
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if !Git::is_repo(&path) {
            return;
        }
        self.commits_loading.insert(key);
        let token = self.cfg.token.clone();
        let id2 = id.to_string();
        let branch2 = branch.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let commits = git.recent_commits(&path, &branch2, 30);
            send(
                &tx,
                &ctx,
                Msg::Commits {
                    id: id2,
                    branch: branch2,
                    commits,
                },
            );
        });
    }

    /// "Roll back" to a commit — as a detached copy next to the
    /// existing ones (base@<short>). Like branch variants, the
    /// current folder is never modified.
    fn do_commit_variant(&mut self, id: &str, c: &crate::git::CommitInfo) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        let folder = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let base = folder.split('@').next().unwrap_or("project").to_string();
        let dest = self
            .cfg
            .projects_path()
            .join(format!("{}@{}", base, c.short));
        if dest.exists() {
            let vid = format!("{}@{}", base, c.short);
            if self.project(&vid).is_some() {
                self.card_clicked(&vid);
            } else {
                self.toast("Такая копия уже существует");
            }
            return;
        }
        self.set_state(id, State::Busy("Вариант"));
        let token = self.cfg.token.clone();
        let source = id.to_string();
        let sha = c.sha.clone();
        let short = c.short.clone();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let _ = git.fetch(&path);
            let made =
                git.worktree_add_detached(&path, &dest, &sha)
                    .or_else(|_| -> Result<(), String> {
                        // Fallback: local clone pinned at the commit.
                        let src = path.to_string_lossy().to_string();
                        git.clone_repo(&src, &dest)?;
                        if let Some(url) = git.remote_url(&path) {
                            let _ = git.set_remote(&dest, &url);
                        }
                        git.checkout_detached(&dest, &sha)
                    });
            let result = made.map(|_| {
                let mut p = load_local(dest.clone(), &git);
                p.branch = Some(format!("@{short}"));
                p
            });
            send(&tx, &ctx, Msg::VariantCreated { source, result });
        });
    }

    fn do_variant(&mut self, id: &str, branch: &str) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        let folder = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let base = folder.split('@').next().unwrap_or("project").to_string();
        let dest = self
            .cfg
            .projects_path()
            .join(format!("{}@{}", base, slug(branch)));
        if dest.exists() {
            self.toast("Такой вариант уже существует");
            return;
        }
        self.set_state(id, State::Busy("Вариант"));
        let token = self.cfg.token.clone();
        let source = id.to_string();
        let br = branch.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let _ = git.fetch(&path);
            let made = git
                .worktree_add(&path, &dest, &br)
                .or_else(|_| -> Result<(), String> {
                    // Fallback: local clone (works even if the branch is
                    // already checked out in the main copy).
                    let src = path.to_string_lossy().to_string();
                    git.clone_repo(&src, &dest)?;
                    if let Some(url) = git.remote_url(&path) {
                        let _ = git.set_remote(&dest, &url);
                    }
                    let _ = git.switch(&dest, &br);
                    Ok(())
                });
            let result = made.map(|_| load_local(dest.clone(), &git));
            send(&tx, &ctx, Msg::VariantCreated { source, result });
        });
    }

    fn do_delete(&mut self, id: &str) {
        self.do_stop(id);
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        self.set_state(id, State::Busy("Удаление"));
        let parent: Option<PathBuf> = if Git::is_worktree(&path) {
            let folder = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let base = folder.split('@').next().unwrap_or("").to_string();
            let cand = self.cfg.projects_path().join(base);
            if cand.is_dir() && cand != path {
                Some(cand)
            } else {
                None
            }
        } else {
            None
        };
        let token = self.cfg.token.clone();
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let mut done = false;
            if let Some(par) = &parent {
                done = git.worktree_remove(par, &path).is_ok();
            }
            let result = if done { Ok(()) } else { remove_dir(&path) };
            if let Some(par) = &parent {
                git.worktree_prune(par);
            }
            send(&tx, &ctx, Msg::Deleted { id: id2, result });
        });
    }

    // -- misc actions -------------------------------------------------------

    fn open_editor(&mut self, id: &str) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if find_exe("code").is_none() {
            let _ = open::that(&path);
            self.toast("VS Code не найден — открыта папка");
            return;
        }
        let spec = CmdSpec::Args("code".into(), vec![path.to_string_lossy().to_string()]);
        let _ = build_command(&spec).spawn();
    }

    fn card_clicked(&mut self, id: &str) {
        if self.running.contains_key(id) {
            match self.running.get(id).and_then(|r| r.url()) {
                Some(u) => {
                    let _ = open::that(&u);
                }
                None => self.log_target = Some(id.to_string()),
            }
            return;
        }
        let (is_local, busy) = match self.project(id) {
            Some(p) => (p.is_local(), matches!(p.state, State::Busy(_))),
            None => return,
        };
        if busy {
            self.log_target = Some(id.to_string());
        } else if is_local {
            self.do_run(id, true);
        } else {
            self.do_clone(id, true);
        }
    }

    fn execute(&mut self, a: Action) {
        match a {
            Action::CardClicked(id) => self.card_clicked(&id),
            Action::Run(id) => self.do_run(&id, true),
            Action::Stop(id) => self.do_stop(&id),
            Action::Restart(id) => {
                self.do_stop(&id);
                self.do_run(&id, false);
            }
            Action::OpenBrowser(id) => {
                if let Some(u) = self.running.get(&id).and_then(|r| r.url()) {
                    let _ = open::that(&u);
                }
            }
            Action::OpenFolder(id) => {
                if let Some(p) = self.project(&id).and_then(|p| p.path.clone()) {
                    let _ = open::that(&p);
                }
            }
            Action::OpenEditor(id) => self.open_editor(&id),
            Action::OpenUrl(url) => {
                let _ = open::that(&url);
            }
            Action::OpenGitHub(id) => {
                if let Some(u) = self
                    .project(&id)
                    .and_then(|p| p.repo.as_ref())
                    .map(|r| r.html_url.clone())
                {
                    let _ = open::that(&u);
                }
            }
            Action::Clone(id) => self.do_clone(&id, false),
            Action::Pull(id) => self.do_pull(&id),
            Action::PullGroup(base) => self.pull_group_behind(&base),
            Action::Install(id) => self.do_install(&id),
            Action::LoadBranches(id) => self.load_branches(&id),
            Action::RefreshBranches(id) => {
                self.branches.remove(&id);
                self.branches_loading.remove(&id);
                self.commits.retain(|(a, _), _| a != &id);
                self.commits_loading.retain(|(a, _)| a != &id);
                self.load_branches(&id);
                if let Some(br) = self.project(&id).and_then(|p| p.branch.clone()) {
                    self.load_commits(&id, &br);
                }
            }
            Action::LoadCommits(id, branch) => self.load_commits(&id, &branch),
            Action::SelectHistoryBranch(base, branch) => {
                self.history_sel = Some((base.clone(), branch.clone()));
                if let Some(anchor) = self.branch_anchor(&base) {
                    self.load_commits(&anchor, &branch);
                }
            }
            Action::LoadCloudBranches(base) => self.load_cloud_branches(&base),
            Action::CloneBranch(id, b) => self.do_clone_branch(&id, &b),
            Action::OpenCommit(id, c) => self.do_commit_variant(&id, &c),
            Action::MeasureSize(id) => self.do_measure_size(&id),
            Action::CleanArtifacts(id) => self.do_clean_artifacts(&id),
            Action::OpenBranch(id, b) => self.do_open_branch(&id, &b),
            Action::EnterProject(base) => {
                self.open_repo = Some(base.clone());
                if let Some(anchor) = self.branch_anchor(&base) {
                    self.load_branches(&anchor);
                    if let Some(br) = self.project(&anchor).and_then(|p| p.branch.clone()) {
                        self.load_commits(&anchor, &br);
                    }
                } else {
                    self.load_cloud_branches(&base);
                }
            }
            Action::RefreshPreview(id) => self.do_refresh_preview(&id),
            Action::ToggleLogs(id) => {
                if self.log_target.as_deref() == Some(id.as_str()) {
                    self.log_target = None;
                } else {
                    self.log_target = Some(id);
                }
            }
            Action::AskDelete(id) => self.confirm_delete = Some(id),
            Action::TogglePin(base) => self.toggle_pin(&base),
            Action::ToggleHide(base) => self.toggle_hide(&base),
            Action::HideFamilySiblings(base) => {
                let siblings = self.family_siblings(&base);
                let mut n = 0;
                for s in siblings {
                    if !self.cfg.hidden.contains(&s) {
                        self.cfg.hidden.push(s);
                        n += 1;
                    }
                }
                if n > 0 {
                    self.cfg.save();
                    self.toast(format!("Скрыто других версий: {n}"));
                }
            }
            Action::ComparePick(id) => self.compare_pick(&id),
            Action::ShowReadme(id) => self.do_show_readme(&id),
            Action::SetStatus(base, key) => {
                if key.is_empty() {
                    self.cfg.statuses.remove(&base);
                } else {
                    self.cfg.statuses.insert(base, key.to_string());
                }
                self.cfg.save();
            }
            Action::RunExtra(id, idx) => self.do_run_extra(&id, idx),
            Action::EditNote(base) => {
                let text = self.cfg.notes.get(&base).cloned().unwrap_or_default();
                self.note_edit = Some((base, text));
            }
        }
    }

    // -- messages from background threads ------------------------------------

    fn handle_msgs(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Scanned(list) => {
                    self.merge_scanned(list);
                    // Re-apply persisted stale-deps flags (scans rebuild
                    // Project values) and forget ids that are gone.
                    let stale = self.cfg.stale_deps.clone();
                    for pr in &mut self.projects {
                        if stale.contains(&pr.id) {
                            pr.deps_stale = true;
                        }
                    }
                    let before = self.cfg.stale_deps.len();
                    let alive: HashSet<String> =
                        self.projects.iter().map(|pr| pr.id.clone()).collect();
                    self.cfg.stale_deps.retain(|id| alive.contains(id));
                    if self.cfg.stale_deps.len() != before {
                        self.cfg.save();
                    }
                    self.measure_missing_sizes();
                    if !self.resume_done {
                        self.resume_done = true;
                        self.resume_servers();
                    }
                    if !self.cfg.token.is_empty() {
                        self.start_sync();
                    }
                }
                Msg::Repos(Ok(fetch)) => match fetch {
                    crate::github::ReposFetch::Fresh { repos, rate, .. } => {
                        self.api_rate = rate;
                        self.last_sync_private = Some(repos.iter().filter(|r| r.private).count());
                        self.github_names =
                            Some(repos.iter().map(|r| r.full_name.clone()).collect());
                        self.merge_repos(repos);
                        self.maybe_private_hint();
                    }
                    crate::github::ReposFetch::NotModified { rate } => {
                        // The cached list was already merged at startup.
                        self.api_rate = rate;
                    }
                },
                Msg::Repos(Err(e)) => self.toast(e),
                Msg::UpdateChecked(res) => {
                    self.update_checking = false;
                    match res {
                        Ok(sha) => {
                            if crate::self_update::update_available(&sha) {
                                self.update_status = Some(format!(
                                    "Доступно обновление: коммит {} (у вас {})",
                                    crate::self_update::short(&sha),
                                    crate::self_update::short(crate::self_update::current_commit())
                                ));
                                self.update_latest = Some(sha);
                                if !self.update_hint_shown {
                                    self.update_hint_shown = true;
                                    self.toast(
                                        "Доступно обновление Labs Hub — Настройки → LABS HUB",
                                    );
                                }
                            } else {
                                self.update_latest = None;
                                self.update_status = Some(
                                    if crate::self_update::current_commit() == "unknown" {
                                        "Текущий коммит неизвестен (сборка без git) — свежесть определить нельзя."
                                            .to_string()
                                    } else {
                                        "Установлена последняя версия.".to_string()
                                    },
                                );
                            }
                        }
                        Err(e) => {
                            self.update_status =
                                Some(format!("Проверка обновлений: {}", first_line(&e)));
                        }
                    }
                }
                Msg::UpdateStatus(s) => {
                    self.update_status = Some(s);
                }
                Msg::UpdateBuilt(res) => {
                    self.update_building = false;
                    match res {
                        Ok(built) => match crate::self_update::launch_updater(&built) {
                            Ok(()) => {
                                self.update_status =
                                    Some("Перезапускаюсь в новую версию…".to_string());
                                self.egui_ctx
                                    .send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            Err(e) => {
                                self.update_status = Some(e.clone());
                                self.toast(format!("Обновление: {}", first_line(&e)));
                            }
                        },
                        Err(e) => {
                            self.update_status = Some(format!("Обновление не удалось: {e}"));
                            self.toast("Обновление не удалось — подробности в логах");
                        }
                    }
                }
                Msg::TokenChecked(res) => {
                    let was_manual = self.token_checking;
                    self.token_checking = false;
                    match res {
                        Ok(info) => {
                            self.token_status = Some(info.summary());
                            self.token_info = Some(info);
                            self.maybe_private_hint();
                        }
                        Err(e) => {
                            self.token_status = Some(e.clone());
                            if was_manual {
                                self.toast(e);
                            }
                        }
                    }
                }
                Msg::SyncProgress { done, total } => {
                    self.sync_progress = Some((done, total));
                }
                Msg::SyncDone => {
                    self.syncing = false;
                    self.sync_progress = None;
                    self.last_sync_ok_ts = Some(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0),
                    );
                    self.maybe_auto_clean();
                }
                Msg::CloneStarted(key) => self.set_state(&key, State::Busy("Клонирование")),
                Msg::Cloned { key, result } => match result {
                    Ok(p) => {
                        let pid = p.id.clone();
                        let pname = p.name.clone();
                        self.upsert(p);
                        self.preview_tried.remove(&pid);
                        self.do_measure_size(&pid);
                        let then_run =
                            self.run_after_clone.remove(&pid) || self.run_after_clone.remove(&key);
                        if then_run && self.cfg.run_after_install {
                            self.do_run(&pid, true);
                        } else if !self.syncing {
                            self.toast(format!("Скачан: {pname}"));
                        }
                        // Cloud branch pick: now that the repo is
                        // here, prepare the chosen branch as a copy
                        // (unless the clone already sits on it).
                        if let Some(br) = self.branch_after_clone.remove(&key) {
                            let already = self
                                .project(&pid)
                                .map(|p| p.branch.as_deref() == Some(br.as_str()))
                                .unwrap_or(false);
                            if !already {
                                self.do_variant(&pid, &br);
                            }
                        }
                    }
                    Err(e) => {
                        self.run_after_clone.remove(&key);
                        self.branch_after_clone.remove(&key);
                        self.set_state(&key, State::Error(first_line(&e)));
                        self.toast(format!("Ошибка клонирования: {}", first_line(&e)));
                    }
                },
                Msg::Checked {
                    id,
                    updated,
                    dirty,
                    branch,
                    behind,
                    discarded,
                    deps_changed,
                    new_commits,
                    new_count,
                } => {
                    if deps_changed {
                        self.mark_deps_stale(&id);
                    }
                    if updated && new_count > 0 {
                        self.record_whatsnew(&id, new_commits, new_count);
                    }
                    let mut changed_path: Option<PathBuf> = None;
                    let mut name = String::new();
                    if let Some(p) = self.project_mut(&id) {
                        p.dirty = dirty;
                        p.behind = behind;
                        if branch.is_some() {
                            p.branch = branch;
                        }
                        if matches!(p.state, State::Busy("Обновление")) {
                            p.state = State::Idle;
                        }
                        if updated {
                            changed_path = p.path.clone();
                            name = p.name.clone();
                        }
                    }
                    if updated {
                        if let Some(path) = changed_path {
                            let (k, hub) = detect(&path);
                            if let Some(p) = self.project_mut(&id) {
                                p.kind = k;
                                p.hub = hub;
                            }
                        }
                        self.toast(if discarded {
                            format!("Обновлён с GitHub, локальные изменения сброшены: {name}")
                        } else {
                            format!("Обновлён: {name}")
                        });
                    }
                }
                Msg::Installed { id, result } => match result {
                    Ok(()) => {
                        self.installed_once.insert(id.clone());
                        self.failed_runs.remove(&id);
                        self.clear_deps_stale(&id);
                        self.set_state(&id, State::Idle);
                        let logs = self.log_buf(&id);
                        push_log(&logs, "[labshub] Зависимости установлены".to_string());
                        if self.run_after_install.remove(&id) {
                            let open = self.open_when_ready.contains(&id);
                            self.do_run(&id, open);
                        }
                    }
                    Err(e) => {
                        self.run_after_install.remove(&id);
                        self.failed_runs.insert(id.clone());
                        self.set_state(&id, State::Error("Ошибка установки зависимостей".into()));
                        let logs = self.log_buf(&id);
                        push_log(&logs, format!("[labshub] Ошибка установки: {e}"));
                        self.log_target = Some(id);
                    }
                },
                Msg::CommandDone { id, label, result } => match result {
                    Ok(()) => {
                        self.set_state(&id, State::Idle);
                        let logs = self.log_buf(&id);
                        push_log(&logs, format!("[labshub] Команда «{label}» завершена"));
                        self.toast(format!("Команда «{label}» завершена"));
                    }
                    Err(e) => {
                        self.failed_runs.insert(id.clone());
                        self.set_state(&id, State::Error(format!("Команда «{label}» упала")));
                        let logs = self.log_buf(&id);
                        push_log(&logs, format!("[labshub] Команда «{label}»: {e}"));
                        self.log_target = Some(id);
                    }
                },
                Msg::Branches { id, branches, gone } => {
                    self.branches_loading.remove(&id);
                    self.branches.insert(id.clone(), branches);
                    self.gone.insert(id, gone);
                }
                Msg::Commits {
                    id,
                    branch,
                    commits,
                } => {
                    self.commits_loading.remove(&(id.clone(), branch.clone()));
                    self.commits.insert((id, branch), commits);
                }
                Msg::CloudBranches { base, result } => {
                    self.cloud_branches_loading.remove(&base);
                    self.cloud_branches.insert(base, result);
                }
                Msg::CacheSizes(v) => {
                    self.cache_sizes = v;
                }
                Msg::DirSize { id, bytes } => {
                    self.measuring.remove(&id);
                    self.sizes_fresh.insert(id.clone());
                    self.dir_sizes.insert(id, bytes);
                    self.sizes_dirty = true;
                }
                Msg::ArtifactsCleaned { id, freed, names } => {
                    self.installed_once.remove(&id);
                    self.dir_sizes.remove(&id);
                    self.sizes_fresh.remove(&id);
                    self.sizes_dirty = true;
                    if let Some((left, total)) = &mut self.bulk_clean {
                        *total += freed;
                        *left = left.saturating_sub(1);
                        if *left == 0 {
                            let total = *total;
                            self.bulk_clean = None;
                            self.toast(format!(
                                "Артефакты очищены везде: освобождено {}",
                                crate::util::human_size(total)
                            ));
                        }
                    } else if names.is_empty() {
                        self.toast("Артефактов не найдено");
                    } else {
                        self.toast(format!(
                            "Очищено {}: {}",
                            crate::util::human_size(freed),
                            names.join(", ")
                        ));
                    }
                }
                Msg::VariantCreated { source, result } => {
                    if let Some(p) = self.project_mut(&source) {
                        if matches!(p.state, State::Busy(_)) {
                            p.state = State::Idle;
                        }
                    }
                    match result {
                        Ok(p) => {
                            let nid = p.id.clone();
                            let n = p.name.clone();
                            self.upsert(p);
                            self.toast(format!("Создан вариант: {n}"));
                            // Installing a copy must not surprise
                            // anyone with a starting server: auto-run
                            // only when the user opted in (Settings).
                            if self.cfg.run_after_install {
                                let open = self.cfg.open_browser_on_run;
                                self.do_run(&nid, open);
                            }
                        }
                        Err(e) => {
                            self.toast(format!("Не удалось создать вариант: {}", first_line(&e)))
                        }
                    }
                }
                Msg::Deleted { id, result } => match result {
                    Ok(()) => {
                        self.running.remove(&id);
                        self.logs.remove(&id);
                        self.dir_sizes.remove(&id);
                        self.previews.remove(&id);
                        self.preview_tried.remove(&id);
                        if self.project(&id).map(|p| p.repo.is_some()).unwrap_or(false) {
                            if let Some(p) = self.project_mut(&id) {
                                p.path = None;
                                p.state = State::Idle;
                                p.dirty = false;
                                p.preview_path = None;
                            }
                        } else {
                            self.projects.retain(|p| p.id != id);
                        }
                        if self.log_target.as_deref() == Some(id.as_str()) {
                            self.log_target = None;
                        }
                        self.persist_running();
                        self.sort_projects();
                        if self.pending_reclone.as_deref() == Some(id.as_str()) {
                            self.pending_reclone = None;
                            self.do_clone(&id, false);
                        }
                        if let Some((left, total)) = &mut self.bulk_delete {
                            *left = left.saturating_sub(1);
                            if *left == 0 {
                                let total = *total;
                                self.bulk_delete = None;
                                self.toast(format!("Удалено копий: {total}"));
                            }
                        } else {
                            self.toast("Локальная копия удалена");
                        }
                    }
                    Err(e) => {
                        if let Some((left, _)) = &mut self.bulk_delete {
                            *left = left.saturating_sub(1);
                            if *left == 0 {
                                self.bulk_delete = None;
                            }
                        }
                        self.set_state(&id, State::Idle);
                        self.toast(format!("Не удалось удалить: {}", first_line(&e)));
                    }
                },
                Msg::PreviewReady { id, path } => {
                    if let Some(p) = self.project_mut(&id) {
                        p.preview_path = Some(path.clone());
                    }
                    self.preview_tried.remove(&id);
                    self.previews.remove(&id);
                    if let Some(tex) = load_texture(ctx, &id, &path) {
                        self.previews.insert(id, tex);
                    }
                }
                Msg::UrlDetected { id, url } => self.on_url_ready(&id, &url),
                Msg::Exited {
                    id,
                    code,
                    requested,
                } => {
                    let ran = self.running.remove(&id);
                    let was_tracked = ran.is_some();
                    if was_tracked {
                        self.persist_running();
                    }
                    self.open_when_ready.remove(&id);
                    if was_tracked {
                        if requested || code == Some(0) {
                            self.failed_runs.remove(&id);
                            self.set_state(&id, State::Idle);
                        } else {
                            self.failed_runs.insert(id.clone());
                            self.set_state(
                                &id,
                                State::Error("Процесс завершился с ошибкой".into()),
                            );
                            let logs = self.log_buf(&id);
                            push_log(
                                &logs,
                                format!("[labshub] Процесс завершился (код {code:?})"),
                            );
                            let exited_fast = ran
                                .map(|r| r.started_at.elapsed() < Duration::from_secs(10))
                                .unwrap_or(false);
                            if exited_fast {
                                push_log(
                                    &logs,
                                    "[labshub] Процесс завершился почти сразу. Возможно, это CLI-утилита (нужны аргументы) или нужна своя команда запуска — создайте hub.json в корне проекта: {\"run\": \"...\"}".to_string(),
                                );
                            }
                            self.log_target = Some(id.clone());
                        }
                        self.sort_projects();
                    }
                }
                Msg::ReadmeReady { id, result } => {
                    if let Some((cur, _, state)) = &mut self.readme {
                        if *cur == id {
                            *state = Some(result);
                        }
                    }
                }
                Msg::DiffTextReady { a, b, path, result } => {
                    if self.compare_pair.as_ref() == Some(&(a, b)) {
                        if let Some((cur, state)) = &mut self.compare_file {
                            if *cur == path {
                                *state = Some(result);
                            }
                        }
                    }
                }
                Msg::DiffReady { a, b, result } => {
                    if self.compare_pair.as_ref() == Some(&(a, b)) {
                        self.compare_lines = Some(result);
                    }
                }
                Msg::CloudPreviewBatchDone => {
                    self.cloud_preview_busy = false;
                    self.pump_cloud_previews();
                }
                Msg::DiagReady(tools) => {
                    self.diag = Some(tools);
                    self.diag_busy = false;
                }
                Msg::Toast(t) => self.toast(t),
            }
        }
    }

    /// If the account owns private repos but sync returned none, the token
    /// almost surely cannot see private repos — say so (once per session).
    fn maybe_private_hint(&mut self) {
        if self.private_hint_shown {
            return;
        }
        let info = match (&self.token_info, self.last_sync_private) {
            (Some(i), Some(f)) if i.lacks_private_access(f) => i.clone(),
            _ => return,
        };
        self.private_hint_shown = true;
        self.token_status = Some(format!(
            "{} · ⚠ синхронизация не вернула ни одного приватного репозитория. Токену нужен доступ к приватным: classic со scope «repo» или fine-grained (All repositories + Contents: Read).",
            info.summary()
        ));
        self.toast("GitHub не отдал приватные репозитории — проверьте права токена в настройках");
    }

    /// Manual token check from the Settings window (uses the draft token).
    fn start_update_check(&mut self) {
        let token = self.draft.token.clone();
        if token.is_empty() {
            self.update_status =
                Some("Нужен GitHub-токен выше (репозиторий Labs Hub приватный).".to_string());
            return;
        }
        self.update_checking = true;
        self.update_status = Some("Проверяю обновления…".to_string());
        self.spawn(move |tx, ctx| {
            send(
                &tx,
                &ctx,
                Msg::UpdateChecked(crate::github::fetch_latest_commit(
                    &token,
                    crate::self_update::SELF_REPO,
                    crate::self_update::current_branch(),
                )),
            );
        });
    }

    /// The "Обновить и перезапустить" button: don't yank the rug from
    /// under running installs/clones — request the update and let the
    /// per-frame tick start it once everything is quiet.
    fn start_self_update(&mut self) {
        if self.update_pending || self.update_building {
            return;
        }
        self.update_pending = true;
        self.update_status = Some("Подготовка обновления…".to_string());
        self.toast("Обновление поставлено в очередь — дождусь фоновых задач и перезапущусь");
    }

    /// Called every frame after message handling: when an update was
    /// requested and nothing is busy anymore, actually start it.
    fn maybe_begin_update(&mut self) {
        if !self.update_pending {
            return;
        }
        let busy = self
            .projects
            .iter()
            .filter(|p| matches!(p.state, State::Busy(_)))
            .count();
        if busy > 0 || self.syncing {
            self.update_status = Some(format!(
                "Жду завершения фоновых задач (занято проектов: {busy}{})…",
                if self.syncing {
                    ", идёт синхронизация"
                } else {
                    ""
                }
            ));
            return;
        }
        self.update_pending = false;
        self.update_building = true;
        self.begin_self_update();
    }

    /// Find (or clone) the Labs Hub sources — preferring the checkout
    /// the running exe lives in, i.e. the program's main folder — then
    /// pull, rebuild and hand over to the updater script.
    fn begin_self_update(&mut self) {
        // Candidates in priority order: repo around the running exe,
        // then the self card in the projects folder.
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(root) = crate::self_update::find_repo_root_upwards(&exe) {
                candidates.push(root);
            }
        }
        if let Some(p) = self.projects.iter().find(|p| {
            p.repo_full_name.as_deref() == Some(crate::self_update::SELF_REPO) && p.is_local()
        }) {
            if let Some(path) = &p.path {
                candidates.push(path.clone());
            }
        }
        let clone_dest = self.cfg.projects_path().join("labs.hub.proto-1");

        self.settings_open = false;
        let log_id = "labs.hub.proto-1".to_string();
        self.log_target = Some(log_id.clone());
        let logs = self.log_buf(&log_id);
        push_log(
            &logs,
            "[labshub] Самообновление: ищу исходники…".to_string(),
        );
        self.update_status = Some("Обновляю… (ход — в панели логов)".to_string());
        let token = self.cfg.token.clone();
        self.spawn(move |tx, ctx| {
            let result = (|| -> Result<PathBuf, String> {
                let git = Git::new(&token);
                // Pick the first candidate that really is our repo;
                // otherwise clone it into the projects folder ourselves.
                let mut root: Option<PathBuf> = None;
                for cand in &candidates {
                    let is_self = git
                        .remote_url(cand)
                        .and_then(|u| crate::github::parse_full_name(&u))
                        .as_deref()
                        == Some(crate::self_update::SELF_REPO);
                    if is_self {
                        root = Some(cand.clone());
                        break;
                    }
                }
                let root = match root {
                    Some(r) => r,
                    None => {
                        send(
                            &tx,
                            &ctx,
                            Msg::UpdateStatus("Скачиваю исходники Labs Hub…".to_string()),
                        );
                        push_log(
                            &logs,
                            format!("[labshub] Клонирую репозиторий в {}", clone_dest.display()),
                        );
                        if let Some(parent) = clone_dest.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        if !clone_dest.join(".git").exists() {
                            git.clone_repo(
                                &format!(
                                    "https://github.com/{}.git",
                                    crate::self_update::SELF_REPO
                                ),
                                &clone_dest,
                            )?;
                        }
                        clone_dest.clone()
                    }
                };
                push_log(&logs, format!("[labshub] Исходники: {}", root.display()));
                git.fetch(&root)?;
                if !git.is_clean(&root) {
                    return Err(
                        "В папке Labs Hub есть незакоммиченные изменения — обновление остановлено"
                            .to_string(),
                    );
                }
                if let Some(br) = crate::self_update::current_branch() {
                    git.switch(&root, br)?;
                }
                git.pull_ff(&root)?;
                send(
                    &tx,
                    &ctx,
                    Msg::UpdateStatus("Собираю новую версию (cargo build --release)…".to_string()),
                );
                push_log(
                    &logs,
                    "[labshub] Собираю (cargo build --release)…".to_string(),
                );
                // A side target dir: the running exe may live in
                // target/release and would block the linker.
                let target = root.join("target-update");
                let spec = CmdSpec::Args("cargo".into(), vec!["build".into(), "--release".into()]);
                run_captured(
                    &spec,
                    &root,
                    &logs,
                    &[(
                        "CARGO_TARGET_DIR".to_string(),
                        target.to_string_lossy().to_string(),
                    )],
                )?;
                let exe = target
                    .join("release")
                    .join(format!("LabsHub{}", std::env::consts::EXE_SUFFIX));
                if exe.is_file() {
                    Ok(exe)
                } else {
                    Err("Собранный исполняемый файл не найден".to_string())
                }
            })();
            send(&tx, &ctx, Msg::UpdateBuilt(result));
        });
    }

    fn start_token_check(&mut self) {
        if self.draft.token.is_empty() {
            self.token_status = Some("Токен пустой.".to_string());
            return;
        }
        self.token_checking = true;
        self.token_status = Some("Проверяю токен…".to_string());
        let token = self.draft.token.clone();
        self.spawn(move |tx, ctx| {
            send(
                &tx,
                &ctx,
                Msg::TokenChecked(crate::github::check_token(&token)),
            );
        });
    }

    fn merge_scanned(&mut self, list: Vec<Project>) {
        let mut seen: HashSet<String> = HashSet::new();
        let mut refresh_previews: Vec<String> = Vec::new();
        for np in list {
            seen.insert(np.id.clone());
            if let Some(old) = self.projects.iter_mut().find(|p| p.id == np.id) {
                old.path = np.path;
                old.kind = np.kind;
                old.hub = np.hub;
                old.branch = np.branch;
                old.repo_full_name = np.repo_full_name;
                old.variant_of = np.variant_of;
                old.upstream_gone = np.upstream_gone;
                old.git_broken = np.git_broken;
                old.is_git = np.is_git;
                old.name = np.name;
                if old.preview_path != np.preview_path {
                    // A new/changed preview (e.g. preview.png committed to
                    // the repo) wins over the cached screenshot.
                    old.preview_path = np.preview_path;
                    refresh_previews.push(np.id.clone());
                }
            } else {
                self.projects.push(np);
            }
        }
        for id in refresh_previews {
            self.previews.remove(&id);
            self.preview_tried.remove(&id);
        }
        let running = &self.running;
        self.projects
            .retain(|p| p.path.is_none() || seen.contains(&p.id) || running.contains_key(&p.id));
        self.sort_projects();
    }

    fn merge_repos(&mut self, repos: Vec<RepoInfo>) {
        for repo in repos {
            let found = self.projects.iter_mut().find(|p| {
                p.repo_full_name.as_deref() == Some(repo.full_name.as_str())
                    || p.id == repo.name
                    || p.folder_name().as_deref() == Some(repo.name.as_str())
            });
            match found {
                Some(p) => {
                    p.language = repo.language.clone();
                    p.description = repo.description.clone();
                    p.repo_full_name = Some(repo.full_name.clone());
                    if let Some(ts) = repo
                        .pushed_at
                        .as_deref()
                        .and_then(crate::util::parse_github_time)
                    {
                        p.last_commit_ts = Some(p.last_commit_ts.map_or(ts, |old| old.max(ts)));
                    }
                    p.repo = Some(repo);
                }
                None => {
                    if filter_match(&self.cfg.repo_filter, &repo.name) {
                        self.projects.push(Project {
                            id: repo.name.clone(),
                            name: repo.name.clone(),
                            description: repo.description.clone(),
                            path: None,
                            repo_full_name: Some(repo.full_name.clone()),
                            kind: Kind::Unknown,
                            language: repo.language.clone(),
                            branch: repo.default_branch.clone(),
                            dirty: false,
                            behind: 0,
                            upstream_gone: false,
                            deps_stale: false,
                            git_broken: false,
                            variant_of: None,
                            is_git: false,
                            hub: Default::default(),
                            last_commit_ts: repo
                                .pushed_at
                                .as_deref()
                                .and_then(crate::util::parse_github_time),
                            state: State::Idle,
                            preview_path: crate::project::cached_preview(&repo.name),
                            repo: Some(repo),
                        });
                    }
                }
            }
        }
        self.sort_projects();
    }

    fn ensure_preview(&mut self, ctx: &egui::Context, id: &str) {
        if self.previews.contains_key(id) {
            self.preview_seen.insert(id.to_string(), self.frame_no);
            return;
        }
        if self.preview_tried.contains(id) {
            return;
        }
        self.preview_tried.insert(id.to_string());
        let path = match self.project(id).and_then(|p| p.preview_path.clone()) {
            Some(p) => p,
            None => return,
        };
        if let Some(tex) = load_texture(ctx, id, &path) {
            self.previews.insert(id.to_string(), tex);
            self.preview_seen.insert(id.to_string(), self.frame_no);
        }
    }

    // -- UI -------------------------------------------------------------------

    fn top_bar(&mut self, ctx: &egui::Context) {
        let mut do_sync = false;
        let mut open_settings = false;
        let mut bulk_clone = false;
        let mut hide_visible = false;
        let mut bulk_pull = false;
        let mut pull_behind = false;
        let mut open_disk = false;
        let mut open_whatsnew = false;
        let mut open_servers = false;
        let top_now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut stop_all = false;
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(7.0);
            // Wrapped rows: on narrow windows the controls flow onto
            // the next line instead of clipping off-screen.
            ui.horizontal_wrapped(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("LABS HUB").size(16.0).strong().color(C_TEXT));
                ui.add_space(16.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Поиск проектов…")
                        .desired_width(if ctx.screen_rect().width() < 900.0 {
                            120.0
                        } else {
                            210.0
                        }),
                );
                ui.add_space(8.0);
                let fcounts = self.filter_counts();
                for (i, (f, label)) in FILTERS.iter().enumerate() {
                    let f = *f;
                    if f == Filter::Hidden
                        && self.cfg.hidden.is_empty()
                        && self.filter != Filter::Hidden
                    {
                        continue;
                    }
                    let text = format!("{label} ({})", fcounts[i]);
                    if ui.selectable_label(self.filter == f, text).clicked() {
                        self.filter = f;
                    }
                }
            });
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("СОРТИРОВКА").size(9.5).color(C_DIM));
                let sort_label = if self.cfg.sort_runs {
                    "По запускам"
                } else if self.cfg.sort_size {
                    "По размеру"
                } else if self.cfg.sort_fresh {
                    "Недавно обновлённые"
                } else {
                    "По имени"
                };
                egui::ComboBox::from_id_salt("sort_combo")
                    .selected_text(sort_label)
                    .show_ui(ui, |ui| {
                        let cur = (
                            self.cfg.sort_fresh,
                            self.cfg.sort_size,
                            self.cfg.sort_runs,
                        );
                        for (label, val) in [
                            ("Недавно обновлённые", (true, false, false)),
                            ("По запускам", (false, false, true)),
                            ("По имени", (false, false, false)),
                            ("По размеру", (false, true, false)),
                        ] {
                            if ui.selectable_label(cur == val, label).clicked() {
                                self.cfg.sort_fresh = val.0;
                                self.cfg.sort_size = val.1;
                                self.cfg.sort_runs = val.2;
                                self.cfg.save();
                            }
                        }
                    });
                ui.add_space(6.0);
                ui.label(RichText::new("ВИД").size(9.5).color(C_DIM));
                if ui
                    .selectable_label(!self.cfg.view_list, "Сетка")
                    .on_hover_text("Галерея ячейками с превью")
                    .clicked()
                    && self.cfg.view_list
                {
                    self.cfg.view_list = false;
                    self.cfg.save();
                }
                if ui
                    .selectable_label(self.cfg.view_list, "Список")
                    .on_hover_text("Галерея компактными строками (удобно при сотнях проектов)")
                    .clicked()
                    && !self.cfg.view_list
                {
                    self.cfg.view_list = true;
                    self.cfg.save();
                }
                ui.add_space(6.0);
                let kind_text = self
                    .kind_filter
                    .map(|k| k.label())
                    .unwrap_or("Стек: все");
                egui::ComboBox::from_id_salt("kind_filter")
                    .selected_text(kind_text)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(self.kind_filter.is_none(), "Все стеки")
                            .clicked()
                        {
                            self.kind_filter = None;
                        }
                        for k in [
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
                        ] {
                            if self.kind_filter != Some(k)
                                && !self.projects.iter().any(|p| p.matches_kind(k))
                            {
                                continue;
                            }
                            if ui
                                .selectable_label(self.kind_filter == Some(k), k.label())
                                .clicked()
                            {
                                self.kind_filter = Some(k);
                            }
                        }
                    });
                if !self.cfg.statuses.is_empty() || self.status_filter.is_some() {
                    ui.add_space(6.0);
                    let status_text = self
                        .status_filter
                        .map(status_label)
                        .unwrap_or("Статус: все");
                    egui::ComboBox::from_id_salt("status_filter")
                        .selected_text(status_text)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.status_filter.is_none(), "Любой статус")
                                .clicked()
                            {
                                self.status_filter = None;
                            }
                            for key in ["work", "done", "dead"] {
                                if self.status_filter != Some(key)
                                    && !self.cfg.statuses.values().any(|v| v == key)
                                {
                                    continue;
                                }
                                if ui
                                    .selectable_label(
                                        self.status_filter == Some(key),
                                        status_label(key),
                                    )
                                    .clicked()
                                {
                                    self.status_filter = Some(key);
                                }
                            }
                        });
                }
                ui.add_space(10.0);
                    let updates = self
                        .projects
                        .iter()
                        .filter(|p| p.behind > 0)
                        .map(base_of_project)
                        .collect::<HashSet<_>>()
                        .len();
                    if updates > 0
                        && ui
                            .button(
                                RichText::new(format!("↓ Обновления: {updates}"))
                                    .size(12.0)
                                    .color(C_BLUE),
                            )
                            .on_hover_text(if self.cfg.force_sync {
                                "Столько репозиториев отстают от GitHub (бейдж ↓N на карточках; фильтр «Есть обновления» покажет их все). Клик — привести все отстающие копии к состоянию GitHub прямо сейчас (локальные изменения в копиях будут сброшены)."
                            } else {
                                "Столько репозиториев отстают от GitHub (бейдж ↓N на карточках; фильтр «Есть обновления» покажет их все). Клик — обновить все чистые отстающие копии прямо сейчас; копии с локальными изменениями (янтарный бейдж) не тронет."
                            })
                            .clicked()
                    {
                        pull_behind = true;
                    }
                    if !self.whatsnew.is_empty() {
                        let label = if self.whatsnew_unseen > 0 {
                            format!("Что нового ({})", self.whatsnew_unseen)
                        } else {
                            "Что нового".to_string()
                        };
                        if ui
                            .button(RichText::new(label).size(11.5))
                            .on_hover_text("Какие репозитории обновились в этой сессии и какие коммиты приехали")
                            .clicked()
                        {
                            open_whatsnew = true;
                        }
                    }
                    if !self.running.is_empty()
                        && ui
                            .button(
                                RichText::new(format!(
                                    "Серверы ({})",
                                    self.running.len()
                                ))
                                .size(11.5),
                            )
                            .on_hover_text("Все запущенные серверы: адреса, время работы, быстрые действия")
                            .clicked()
                    {
                        open_servers = true;
                    }
                    if !self.running.is_empty()
                        && ui
                            .button(
                                RichText::new(format!(
                                    "Остановить все ({})",
                                    self.running.len()
                                ))
                                .size(11.5),
                            )
                            .on_hover_text("Остановить все запущенные серверы")
                            .clicked()
                    {
                        stop_all = true;
                    }
                    if self.open_repo.is_none() {
                        if ui
                            .button(RichText::new("Скачать видимые").size(11.5))
                            .on_hover_text("Клонировать все видимые проекты без локальной копии — по текущему поиску и фильтру")
                            .clicked()
                        {
                            bulk_clone = true;
                        }
                        if ui
                            .button(RichText::new("Обновить видимые").size(11.5))
                            .on_hover_text("git pull для главных копий всех видимых проектов — по текущему поиску и фильтру")
                            .clicked()
                        {
                            bulk_pull = true;
                        }
                        if !self.visible_bases.is_empty() {
                            let (label, hint) = if self.filter == Filter::Hidden {
                                (
                                    "Вернуть видимые",
                                    "Снова показать в галерее все видимые сейчас репозитории",
                                )
                            } else {
                                (
                                    "Скрыть видимые",
                                    "Скрыть из галереи все видимые сейчас репозитории (по текущему поиску и фильтру). Вернуть — фильтр «Скрытые»",
                                )
                            };
                            if ui
                                .button(RichText::new(label).size(11.5))
                                .on_hover_text(hint)
                                .clicked()
                            {
                                hide_visible = true;
                            }
                        }
                    }
                    if ui
                        .button(RichText::new("Диск").size(11.5))
                        .on_hover_text("Обзор использования диска: проекты по размеру, очистка артефактов")
                        .clicked()
                    {
                        open_disk = true;
                    }
                    let sync_label = if self.syncing {
                        match self.sync_progress {
                            Some((d, t)) if t > 1 => format!("Обновление… {d}/{t}"),
                            _ => "Обновление…".to_string(),
                        }
                    } else {
                        "Обновить".to_string()
                    };
                    let sync_hint = match self.last_sync_ok_ts {
                        Some(ts) => {
                            let age = crate::util::age_string(ts, top_now_ts);
                            if age == "только что" {
                                "Последняя успешная синхронизация: только что".to_string()
                            } else {
                                format!("Последняя успешная синхронизация: {age} назад")
                            }
                        }
                        None => "В этой сессии синхронизации ещё не было".to_string(),
                    };
                    if ui.button(sync_label).on_hover_text(sync_hint).clicked() {
                        do_sync = true;
                    }
                    let settings_label = if self.update_latest.is_some() {
                        "Настройки •"
                    } else {
                        "Настройки"
                    };
                    if ui.button(settings_label).clicked() {
                        open_settings = true;
                    }

            });
            ui.add_space(5.0);
        });
        if open_settings {
            self.draft = self.cfg.clone();
            self.settings_open = true;
            self.measure_caches();
        }
        if do_sync {
            self.start_sync();
        }
        if bulk_clone {
            self.bulk_clone_visible();
        }
        if hide_visible {
            self.toggle_hide_visible();
        }
        if bulk_pull {
            self.bulk_pull_visible();
        }
        if pull_behind {
            self.pull_all_behind();
        }
        if open_whatsnew {
            self.whatsnew_open = true;
            self.whatsnew_unseen = 0;
        }
        if open_disk {
            self.disk_open = true;
        }
        if open_servers {
            self.servers_open = true;
        }
        if stop_all {
            let ids: Vec<String> = self.running.keys().cloned().collect();
            let n = ids.len();
            for id in ids {
                self.do_stop(&id);
            }
            self.toast(format!("Остановлено серверов: {n}"));
        }

        if self.cfg.token.is_empty() {
            egui::TopBottomPanel::top("token_hint").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(
                            "GitHub-токен не задан — облачная синхронизация выключена. Локальные проекты работают.",
                        )
                        .size(12.5)
                        .color(C_AMBER),
                    );
                    if ui.button("Открыть настройки").clicked() {
                        self.draft = self.cfg.clone();
                        self.settings_open = true;
                    }
                });
                ui.add_space(3.0);
            });
        }
    }

    fn gallery(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.open_repo.is_some() {
            self.repo_page(ctx, actions);
            return;
        }
        let q = self.search.trim().to_lowercase();
        if q != self.search_index_q {
            // Notes + local READMEs join the name/description search
            // (index rebuilt only when the query actually changes).
            self.search_index_q = q.clone();
            self.search_extra.clear();
            if !q.is_empty() {
                for p in &self.projects {
                    let base = base_of_project(p);
                    if self.search_extra.contains(&base) {
                        continue;
                    }
                    let note_hit = self
                        .cfg
                        .notes
                        .get(&base)
                        .is_some_and(|n| n.to_lowercase().contains(&q));
                    let readme_hit = !note_hit
                        && p.path.as_ref().is_some_and(|dir| {
                            [
                                "README.md",
                                "readme.md",
                                "Readme.md",
                                "README.txt",
                                "readme.txt",
                                "README",
                            ]
                            .into_iter()
                            .filter_map(|n| std::fs::read_to_string(dir.join(n)).ok())
                            .next()
                            .is_some_and(|text| {
                                text.chars()
                                    .take(16_384)
                                    .collect::<String>()
                                    .to_lowercase()
                                    .contains(&q)
                            })
                        });
                    if note_hit || readme_hit {
                        self.search_extra.insert(base);
                    }
                }
            }
        }
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // One card per repository; branch copies live on its page.
        let groups = self.repo_groups();
        // Group membership in one pass (was: full scan per group).
        let mut by_base: std::collections::HashMap<String, Vec<&Project>> =
            std::collections::HashMap::new();
        for p in &self.projects {
            by_base.entry(base_of_project(p)).or_default().push(p);
        }
        let visible: Vec<(String, usize, usize)> = groups
            .into_iter()
            .filter(|(base, rep, copies)| {
                let members: Vec<&Project> =
                    by_base.get(base.as_str()).cloned().unwrap_or_default();
                let is_hidden = self.cfg.hidden.iter().any(|h| h == base);
                let f_ok = match self.filter {
                    Filter::Hidden => is_hidden,
                    _ if is_hidden => false,
                    Filter::All => true,
                    Filter::Running => members.iter().any(|p| self.running.contains_key(&p.id)),
                    Filter::Recent => members
                        .iter()
                        .any(|p| self.cfg.recent_runs.contains_key(&p.id)),
                    Filter::Local => *copies > 0,
                    Filter::Cloud => *copies == 0,
                    Filter::Dirty => members.iter().any(|p| p.dirty),
                    Filter::Updates => members.iter().any(|p| p.behind > 0),
                    Filter::Stale => is_stale_group(&members, now_ts),
                };
                let k_ok = match self.kind_filter {
                    None => true,
                    Some(k) => members.iter().any(|p| p.matches_kind(k)),
                };
                let s_ok = match self.status_filter {
                    None => true,
                    Some(k) => self.cfg.statuses.get(base.as_str()).map(|v| v.as_str()) == Some(k),
                };
                let q_ok = q.is_empty()
                    || self.search_extra.contains(base.as_str())
                    || crate::util::fuzzy_score(&q, base).is_some()
                    || members.iter().any(|p| {
                        crate::util::fuzzy_score(&q, &p.name).is_some()
                            || p.description
                                .as_deref()
                                .unwrap_or("")
                                .to_lowercase()
                                .contains(&q)
                    });
                let _ = rep;
                f_ok && k_ok && s_ok && q_ok
            })
            .collect();
        // Order: search → best fuzzy score; otherwise freshest group
        // first (newest commit or most recent run) or plain A–Z.
        let mut visible = visible;
        if !q.is_empty() {
            let score = |base: &str| {
                let mut best = crate::util::fuzzy_score(&q, base).unwrap_or(0);
                if let Some(members) = by_base.get(base) {
                    for p in members {
                        if let Some(s) = crate::util::fuzzy_score(&q, &p.name) {
                            best = best.max(s);
                        }
                    }
                }
                best
            };
            // Keys once per group, not once per sort comparison.
            let scores: std::collections::HashMap<String, _> = visible
                .iter()
                .map(|(b, _, _)| (b.clone(), score(b)))
                .collect();
            visible.sort_by(|a, b| scores[&b.0].cmp(&scores[&a.0]).then(a.0.cmp(&b.0)));
        } else if self.cfg.sort_runs || self.filter == Filter::Recent {
            // Most recently launched first (the «Недавние» filter is
            // a shelf of what you actually run, newest on top).
            // Keys once per group, not once per sort comparison.
            let mut last_run: std::collections::HashMap<String, i64> =
                std::collections::HashMap::new();
            for p in &self.projects {
                if let Some(ts) = self.cfg.recent_runs.get(&p.id) {
                    let e = last_run.entry(base_of_project(p)).or_insert(0);
                    *e = (*e).max(*ts);
                }
            }
            visible.sort_by(|a, b| {
                last_run
                    .get(&b.0)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&last_run.get(&a.0).copied().unwrap_or(0))
                    .then(a.0.cmp(&b.0))
            });
        } else if self.cfg.sort_size {
            // Keys once per group, not once per sort comparison.
            let mut group_size: std::collections::HashMap<String, u64> =
                std::collections::HashMap::new();
            for p in &self.projects {
                if let Some(bytes) = self.dir_sizes.get(&p.id) {
                    *group_size.entry(base_of_project(p)).or_default() += bytes;
                }
            }
            visible.sort_by(|a, b| {
                group_size
                    .get(&b.0)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&group_size.get(&a.0).copied().unwrap_or(0))
                    .then(a.0.cmp(&b.0))
            });
        } else if self.cfg.sort_fresh {
            // Keys once per group, not once per sort comparison.
            let mut fresh: std::collections::HashMap<String, i64> =
                std::collections::HashMap::new();
            for p in &self.projects {
                let v = p
                    .last_commit_ts
                    .unwrap_or(0)
                    .max(self.cfg.recent_runs.get(&p.id).copied().unwrap_or(0));
                let e = fresh.entry(base_of_project(p)).or_insert(0);
                *e = (*e).max(v);
            }
            visible.sort_by(|a, b| {
                fresh
                    .get(&b.0)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&fresh.get(&a.0).copied().unwrap_or(0))
                    .then(a.0.cmp(&b.0))
            });
        }
        // Pinned repositories always float to the top (stable sort
        // keeps the relative order inside each half).
        if !self.cfg.pinned.is_empty() {
            let pinned = self.cfg.pinned.clone();
            visible.sort_by_key(|(base, _, _)| !pinned.contains(base));
        }
        self.visible_bases = visible.iter().map(|(b, _, _)| b.clone()).collect();

        let (empty_title, empty_sub) = if self.projects.is_empty() {
            if self.cfg.token.is_empty() {
                (
                    "Пока нет проектов",
                    "Добавьте GitHub-токен в настройках — или просто положите папки проектов в папку проектов.",
                )
            } else {
                (
                    "Пока нет проектов",
                    "Идёт синхронизация с GitHub… Если репозитории не появятся — проверьте фильтр в настройках.",
                )
            }
        } else if !q.is_empty() {
            (
                "Ничего не найдено",
                "По этому запросу пусто: поиск смотрит имя, описание, заметку и README.",
            )
        } else {
            match self.filter {
                Filter::Recent => (
                    "Пока пусто",
                    "Здесь появятся проекты, которые вы запускали, — самые свежие сверху.",
                ),
                Filter::Running => (
                    "Ничего не запущено",
                    "Запустите что-нибудь кнопкой ▶ на карточке — серверы появятся здесь.",
                ),
                Filter::Hidden => (
                    "Нет скрытых",
                    "Скрывать репозитории можно из контекстного меню карточки.",
                ),
                Filter::Updates => ("Всё актуально", "Отстающих от GitHub копий сейчас нет."),
                Filter::Local => (
                    "Нет локальных копий",
                    "Откройте проект и скачайте ветку — копия появится здесь.",
                ),
                Filter::Cloud => (
                    "Нет облачных",
                    "Все видимые репозитории уже скачаны — или GitHub пока не подключён.",
                ),
                Filter::Dirty => ("Чисто", "Копий с локальными изменениями нет."),
                Filter::Stale => (
                    "Нет заброшенных",
                    "Все проекты трогали за последние 60 дней.",
                ),
                Filter::All => ("Ничего не найдено", "Попробуйте другой запрос или фильтр."),
            }
        };

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(C_BG))
            .show(ctx, |ui| {
                if visible.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(130.0);
                        ui.label(RichText::new(empty_title).size(16.0).color(C_DIM));
                        ui.add_space(6.0);
                        ui.label(RichText::new(empty_sub).size(12.5).color(C_DIM));
                    });
                    return;
                }
                ui.add_space(14.0);
                // Virtualized in both views (show_rows): only rows
                // inside the viewport are laid out, so hundreds of
                // groups stay cheap — and cloud previews fetch only
                // for cards that actually scroll into view. Row gaps
                // come from item_spacing, as show_rows expects.
                if self.cfg.view_list {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show_rows(ui, 34.0, visible.len(), |ui, range| {
                            for r in range {
                                let (base, rep, copies) = &visible[r];
                                self.row_ui(ui, *rep, base, *copies, actions);
                            }
                        });
                } else {
                    let avail = ui.available_width() - 16.0;
                    let cols = (avail / 320.0).round().max(1.0) as usize;
                    let cell_w = avail / cols as f32;
                    // Preview band height follows the cell width so
                    // screenshots stay readable at any window size.
                    let card_h = (cell_w * 0.42).clamp(108.0, 172.0) + 180.0;
                    let rows = visible.len().div_ceil(cols);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show_rows(ui, card_h, rows, |ui, range| {
                            for r in range {
                                let start = r * cols;
                                let end = ((r + 1) * cols).min(visible.len());
                                let chunk = &visible[start..end];
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    for (base, rep, copies) in chunk {
                                        let is_variant = self.projects[*rep].variant_of.is_some();
                                        let title =
                                            if is_variant { Some(base.clone()) } else { None };
                                        // Every repo card opens its branch
                                        // page — downloading happens there,
                                        // never straight from the gallery.
                                        let enter = Some(base.clone());
                                        let commit_ts = self
                                            .projects
                                            .iter()
                                            .filter(|p| base_of_project(p) == *base)
                                            .filter_map(|p| p.last_commit_ts)
                                            .max();
                                        self.card_ui(
                                            ui,
                                            *rep,
                                            actions,
                                            title,
                                            enter,
                                            *copies,
                                            commit_ts,
                                            false,
                                            {
                                                let mut sum = 0u64;
                                                let mut any = false;
                                                for q in self
                                                    .projects
                                                    .iter()
                                                    .filter(|q| base_of_project(q) == *base)
                                                {
                                                    if let Some(b) = self.dir_sizes.get(&q.id) {
                                                        sum += b;
                                                        any = true;
                                                    }
                                                }
                                                if any {
                                                    Some(sum)
                                                } else {
                                                    None
                                                }
                                            },
                                            cell_w,
                                            card_h,
                                        );
                                    }
                                });
                            }
                        });
                }
            });
    }

    /// One compact gallery row (list view): same group aggregates as
    /// the card, painted as a single line.
    fn row_ui(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        base: &str,
        copies: usize,
        actions: &mut Vec<Action>,
    ) {
        let id = self.projects[idx].id.clone();
        let running = self.running.contains_key(&id);
        let url = self.running.get(&id).and_then(|r| r.url());
        let port = self.running.get(&id).map(|r| r.port);
        let mut behind = 0usize;
        let mut behind_dirty = false;
        let mut failed = false;
        let mut deps_stale = false;
        let mut archived = false;
        let mut size_sum = 0u64;
        let mut any_size = false;
        let mut commit_ts: Option<i64> = None;
        for q in self.projects.iter().filter(|q| base_of_project(q) == base) {
            behind = behind.max(q.behind);
            behind_dirty |= q.dirty;
            failed |= self.failed_runs.contains(&q.id);
            deps_stale |= q.deps_stale;
            archived |= q.repo.as_ref().is_some_and(|r| r.archived);
            if let Some(b) = self.dir_sizes.get(&q.id) {
                size_sum += b;
                any_size = true;
            }
            commit_ts = commit_ts.max(q.last_commit_ts);
        }
        let behind_dirty = behind_dirty && !self.cfg.force_sync;
        let pinned = self.cfg.pinned.iter().any(|b| b == base);
        let hidden = self.cfg.hidden.iter().any(|h| h == base);
        let status: Option<String> = self.cfg.statuses.get(base).cloned();
        let family = self.family_count(base);
        let missing_gh = self
            .projects
            .iter()
            .filter(|q| base_of_project(q) == base)
            .any(|q| self.missing_on_github(q));
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let age = commit_ts.map(|ts| crate::util::age_string(ts, now_ts));
        let size = if any_size {
            Some(crate::util::human_size(size_sum))
        } else {
            None
        };
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.push_id(&id, |ui| {
                let p = &self.projects[idx];
                let info = RowInfo {
                    base,
                    running,
                    url: url.as_deref(),
                    port,
                    behind,
                    behind_dirty,
                    failed,
                    deps_stale,
                    status: status.as_deref(),
                    pinned,
                    hidden,
                    archived,
                    copies,
                    family,
                    missing_gh,
                    age: age.as_deref(),
                    size: size.as_deref(),
                };
                row_paint(ui, p, info, actions);
            });
        });
    }

    /// Project page: the repository "folder" with one card per branch.
    /// Installed branches are full cards with previews; the rest are
    /// ghost cards that install (worktree) + run on click.
    fn repo_page(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let base = match self.open_repo.clone() {
            Some(b) => b,
            None => return,
        };
        let members: Vec<usize> = self
            .projects
            .iter()
            .enumerate()
            .filter(|(_, p)| base_of_project(p) == base)
            .map(|(i, _)| i)
            .collect();
        if members.is_empty() {
            self.open_repo = None;
            return;
        }
        let anchor = self.branch_anchor(&base);
        let anchor_is_git = anchor
            .as_ref()
            .and_then(|a| self.project(a))
            .map(|p| p.is_git)
            .unwrap_or(false);
        let branches_loaded = anchor
            .as_ref()
            .map(|a| self.branches.get(a).cloned())
            .unwrap_or(None);
        if anchor_is_git && branches_loaded.is_none() {
            if let Some(a) = &anchor {
                if !self.branches_loading.contains(a) {
                    actions.push(Action::LoadBranches(a.clone()));
                }
            }
        }
        // History is per-branch. The shown branch is the user's pick
        // for this repo, else the anchor copy's current branch, else
        // the freshest branch in the list.
        let anchor_branch = anchor
            .as_ref()
            .and_then(|a| self.project(a))
            .and_then(|p| p.branch.clone());
        let history_branch: Option<String> = match &self.history_sel {
            Some((b, br)) if *b == base => Some(br.clone()),
            _ => anchor_branch
                .clone()
                .or_else(|| branches_loaded.as_ref().and_then(|l| l.first().cloned())),
        };
        let commits_loaded = match (&anchor, &history_branch) {
            (Some(a), Some(br)) => self.commits.get(&(a.clone(), br.clone())).cloned(),
            _ => None,
        };
        if anchor_is_git && commits_loaded.is_none() {
            if let (Some(a), Some(br)) = (&anchor, &history_branch) {
                if !self.commits_loading.contains(&(a.clone(), br.clone())) {
                    actions.push(Action::LoadCommits(a.clone(), br.clone()));
                }
            }
        }

        // Branch items: freshest first (list order), installed copies
        // wherever their branch sits in that order, ghosts otherwise.
        enum Item {
            Installed(usize),
            Ghost(String),
        }
        let mut items: Vec<Item> = Vec::new();
        let mut used: Vec<usize> = Vec::new();
        if let Some(list) = &branches_loaded {
            for b in list {
                match members.iter().find(|&&i| {
                    self.projects[i].is_local()
                        && self.projects[i].branch.as_deref() == Some(b.as_str())
                }) {
                    Some(&i) => {
                        items.push(Item::Installed(i));
                        used.push(i);
                    }
                    None => items.push(Item::Ghost(b.clone())),
                }
            }
        }
        // Local copies whose branch is unknown/not in the list go last.
        for &i in &members {
            if self.projects[i].is_local() && !used.contains(&i) {
                items.push(Item::Installed(i));
            }
        }
        // Folder sizes: measure local copies lazily, show the total.
        for &i in &members {
            if self.projects[i].is_local() {
                let mid = self.projects[i].id.clone();
                if !self.dir_sizes.contains_key(&mid) && !self.measuring.contains(&mid) {
                    actions.push(Action::MeasureSize(mid));
                }
            }
        }
        let total_size: u64 = members
            .iter()
            .filter_map(|&i| self.dir_sizes.get(&self.projects[i].id))
            .sum();
        let gone_list: Vec<String> = anchor
            .as_ref()
            .and_then(|a| self.gone.get(a))
            .cloned()
            .unwrap_or_default();
        let has_local = members.iter().any(|&i| self.projects[i].is_local());
        // Cloud mode (repo not downloaded yet): show its GitHub
        // branches as ghost cards right here on the project page.
        let cloud_id: Option<String> = if has_local {
            None
        } else {
            members
                .iter()
                .find(|&&i| self.projects[i].repo.is_some())
                .map(|&i| self.projects[i].id.clone())
        };
        if !has_local && cloud_id.is_some() {
            if let Some(Ok(list)) = self.cloud_branches.get(&base) {
                for b in list {
                    items.push(Item::Ghost(b.clone()));
                }
            }
            if !self.cloud_branches.contains_key(&base)
                && !self.cloud_branches_loading.contains(&base)
            {
                actions.push(Action::LoadCloudBranches(base.clone()));
            }
        }
        let cloud_note: Option<String> = if has_local {
            None
        } else {
            Some(match self.cloud_branches.get(&base) {
                Some(Ok(list)) if !list.is_empty() => String::new(),
                Some(Ok(_)) => "На GitHub у этого репозитория веток не нашлось.".to_string(),
                Some(Err(e)) => {
                    format!("Не удалось получить ветки с GitHub: {}", first_line(e))
                }
                None => "Загрузка веток с GitHub…".to_string(),
            })
        };
        let cloud_can_clone_plain = match self.cloud_branches.get(&base) {
            Some(Err(_)) => !has_local,
            Some(Ok(l)) => !has_local && l.is_empty(),
            None => false,
        };
        let repo_full = members
            .iter()
            .find_map(|&i| self.projects[i].repo_full_name.clone());

        let mut back = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(C_BG))
            .show(ctx, |ui| {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    if ui.button("← Все проекты").clicked() {
                        back = true;
                    }
                    ui.add_space(10.0);
                    ui.label(RichText::new(base.as_str()).size(17.0).strong().color(C_TEXT));
                    if let Some(full) = &repo_full {
                        ui.label(RichText::new(full.as_str()).size(12.0).color(C_DIM));
                    }
                    if total_size > 0 {
                        ui.label(
                            RichText::new(format!(
                                "· на диске: {}",
                                crate::util::human_size(total_size)
                            ))
                            .size(12.0)
                            .color(C_DIM),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(14.0);
                        if anchor_is_git {
                            if ui.button("Обновить ветки").clicked() {
                                if let Some(a) = &anchor {
                                    actions.push(Action::RefreshBranches(a.clone()));
                                }
                            }
                        } else if !has_local {
                            if ui.button("Обновить ветки").clicked() {
                                actions.push(Action::LoadCloudBranches(base.clone()));
                            }
                        }
                    });
                });
                // User note for this repository.
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    match self.cfg.notes.get(&base) {
                        Some(note) if !note.trim().is_empty() => {
                            ui.label(RichText::new(note.as_str()).size(12.0).color(C_DIM));
                            if ui
                                .button(RichText::new("✎").size(11.5))
                                .on_hover_text("Изменить заметку")
                                .clicked()
                            {
                                actions.push(Action::EditNote(base.clone()));
                            }
                        }
                        _ => {
                            if ui
                                .button(RichText::new("+ Заметка").size(11.5))
                                .on_hover_text("Коротко: что это за прототип и в каком он состоянии. Будет видна здесь же")
                                .clicked()
                            {
                                actions.push(Action::EditNote(base.clone()));
                            }
                        }
                    }
                    ui.add_space(6.0);
                    if ui
                        .button(RichText::new("README").size(11.5))
                        .on_hover_text("Посмотреть README проекта, не открывая браузер")
                        .clicked()
                    {
                        actions.push(Action::ShowReadme(
                            anchor.clone().unwrap_or_else(|| base.clone()),
                        ));
                    }
                });
                // Other iterations of the same idea (name family).
                let siblings = self.family_siblings(&base);
                if !siblings.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new("Другие версии:")
                                .size(11.5)
                                .color(C_DIM),
                        );
                        for sib in siblings.iter().take(10) {
                            if ui
                                .button(RichText::new(sib.as_str()).size(11.5))
                                .on_hover_text("Открыть эту версию")
                                .clicked()
                            {
                                actions.push(Action::EnterProject(sib.clone()));
                            }
                        }
                        if siblings.len() > 10 {
                            ui.label(
                                RichText::new(format!("…и ещё {}", siblings.len() - 10))
                                    .size(11.5)
                                    .color(C_DIM),
                            );
                        }
                        if ui
                            .button(RichText::new("Скрыть остальные").size(11.5))
                            .on_hover_text("Скрыть из галереи все остальные версии этого прототипа (вернуть — фильтр «Скрытые»)")
                            .clicked()
                        {
                            actions.push(Action::HideFamilySiblings(base.clone()));
                        }
                    });
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    let subtitle = if !has_local {
                        "Проект ещё не скачан: ветки показаны с GitHub. Клик по ветке скачает репозиторий и подготовит эту ветку."
                    } else if self.cfg.run_after_install {
                        "Ветки: свежие сверху. Карточки с превью установлены; пустые — клик создаст копию рядом и запустит её."
                    } else {
                        "Ветки: свежие сверху. Карточки с превью установлены; пустые — клик создаст копию рядом (без запуска)."
                    };
                    ui.label(RichText::new(subtitle).size(12.0).color(C_DIM));
                });
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail = ui.available_width();
                        let cols =
                            (((avail - 28.0) + GAP) / (CARD_W + GAP)).floor().max(1.0) as usize;
                        for chunk in items.chunks(cols.max(1)) {
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                ui.spacing_mut().item_spacing.x = GAP;
                                for item in chunk {
                                    match item {
                                        Item::Installed(i) => {
                                            let title = self.projects[*i]
                                                .branch
                                                .clone()
                                                .or_else(|| {
                                                    Some(self.projects[*i].name.clone())
                                                });
                                            let ts = self.projects[*i].last_commit_ts;
                                            let gone = self.projects[*i]
                                                .branch
                                                .as_ref()
                                                .map(|b| gone_list.contains(b))
                                                .unwrap_or(false);
                                            self.card_ui(
                                                ui,
                                                *i,
                                                actions,
                                                title,
                                                None,
                                                1,
                                                ts,
                                                gone,
                                                self.dir_sizes
                                                    .get(&self.projects[*i].id)
                                                    .copied(),
                                                CARD_W,
                                                CARD_H,
                                            );
                                        }
                                        Item::Ghost(b) => {
                                            if let Some(a) = &anchor {
                                                ghost_branch_card(
                                                    ui,
                                                    a,
                                                    b,
                                                    false,
                                                    self.cfg.run_after_install,
                                                    actions,
                                                );
                                            } else if let Some(cid) = &cloud_id {
                                                ghost_branch_card(
                                                    ui,
                                                    cid,
                                                    b,
                                                    true,
                                                    self.cfg.run_after_install,
                                                    actions,
                                                );
                                            }
                                        }
                                    }
                                }
                            });
                            ui.add_space(GAP);
                        }
                        if !has_local {
                            if let Some(note) = &cloud_note {
                                if !note.is_empty() {
                                    ui.add_space(16.0);
                                    ui.horizontal(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(
                                            RichText::new(note.as_str())
                                                .size(12.5)
                                                .color(C_DIM),
                                        );
                                    });
                                }
                            }
                            if cloud_can_clone_plain {
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(14.0);
                                    if ui.button("Скачать репозиторий").clicked() {
                                        if let Some(cid) = &cloud_id {
                                            actions.push(Action::Clone(cid.clone()));
                                        }
                                    }
                                });
                            }
                        } else if branches_loaded.is_none() && anchor_is_git {
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                ui.label(RichText::new("Загрузка веток…").size(12.5).color(C_DIM));
                            });
                        }
                        if anchor_is_git {
                            // History: clicking a commit sets up a detached
                            // copy at it (like a branch variant) — rollback
                            // without touching the current folder.
                            ui.add_space(18.0);
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                ui.label(
                                    RichText::new("ИСТОРИЯ — клик по коммиту создаёт копию в этом состоянии")
                                        .size(11.0)
                                        .strong()
                                        .color(C_DIM),
                                );
                            });
                            ui.add_space(6.0);
                            if let Some(list) = &branches_loaded {
                                if list.len() > 1 {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(
                                            RichText::new("Ветка:").size(11.5).color(C_DIM),
                                        );
                                        for b in list {
                                            let selected =
                                                history_branch.as_deref() == Some(b.as_str());
                                            if ui.selectable_label(selected, b.as_str()).clicked()
                                            {
                                                actions.push(Action::SelectHistoryBranch(
                                                    base.clone(),
                                                    b.clone(),
                                                ));
                                            }
                                        }
                                    });
                                    ui.add_space(4.0);
                                }
                            }
                            match &commits_loaded {
                                None => {
                                    ui.horizontal(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(RichText::new("Загрузка истории…").size(12.5).color(C_DIM));
                                    });
                                }
                                Some(list) if list.is_empty() => {
                                    ui.horizontal(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(RichText::new("Коммитов нет").size(12.5).color(C_DIM));
                                    });
                                }
                                Some(list) => {
                                    let now_ts = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_secs() as i64)
                                        .unwrap_or(0);
                                    for c in list {
                                        ui.horizontal(|ui| {
                                            ui.add_space(14.0);
                                            let vid = format!("{}@{}", base, c.short);
                                            let exists = self.project(&vid).is_some();
                                            let subj: String = c.subject.chars().take(88).collect();
                                            let mut meta = crate::util::age_string(c.ts, now_ts);
                                            if let Some(l) = &c.label {
                                                meta.push_str(&format!(" · {l}"));
                                            }
                                            if exists {
                                                meta.push_str(" · есть копия");
                                            }
                                            let title = format!("{}  {}", c.short, subj);
                                            if ui
                                                .button(RichText::new(title.as_str()).size(12.5))
                                                .on_hover_text(
                                                    if self.cfg.run_after_install {
                                                        "Создать копию на этом коммите и запустить её"
                                                    } else {
                                                        "Создать копию на этом коммите (без запуска)"
                                                    },
                                                )
                                                .clicked()
                                            {
                                                if let Some(a) = &anchor {
                                                    actions.push(Action::OpenCommit(
                                                        a.clone(),
                                                        c.clone(),
                                                    ));
                                                }
                                            }
                                            ui.label(RichText::new(meta).size(11.5).color(C_DIM));
                                            if let Some(full) = &repo_full {
                                                if ui
                                                    .button(
                                                        RichText::new("GitHub")
                                                            .size(11.0)
                                                            .color(C_BLUE),
                                                    )
                                                    .on_hover_text("Открыть этот коммит на GitHub")
                                                    .clicked()
                                                {
                                                    actions.push(Action::OpenUrl(format!(
                                                        "https://github.com/{full}/commit/{}",
                                                        c.sha
                                                    )));
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                        }
                        ui.add_space(8.0);
                    });
            });
        if back {
            self.open_repo = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn card_ui(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        actions: &mut Vec<Action>,
        title: Option<String>,
        enter: Option<String>,
        copies: usize,
        fresh_ts: Option<i64>,
        gone: bool,
        size_bytes: Option<u64>,
        cell_w: f32,
        cell_h: f32,
    ) {
        let id = self.projects[idx].id.clone();
        self.ensure_preview(ui.ctx(), &id);
        self.ensure_cloud_preview(&id);
        let tex = self.previews.get(&id).map(|t| (t.id(), t.size_vec2()));
        let running = self.running.contains_key(&id);
        let url = self.running.get(&id).and_then(|r| r.url());
        let port = self.running.get(&id).map(|r| r.port);
        let age = fresh_ts.map(crate::util::format_date);
        let size = size_bytes.map(crate::util::human_size);
        let pinned = self
            .cfg
            .pinned
            .contains(&base_of_project(&self.projects[idx]));
        // "Update available" badge data: gallery repo cards aggregate
        // the whole group (max behind, any dirty); branch cards show
        // this copy's own state.
        let (behind, behind_dirty) = if enter.is_some() {
            let base = base_of_project(&self.projects[idx]);
            let mut max_b = 0usize;
            let mut any_dirty = false;
            for q in self.projects.iter().filter(|q| base_of_project(q) == base) {
                max_b = max_b.max(q.behind);
                any_dirty |= q.dirty;
            }
            (max_b, any_dirty)
        } else {
            (self.projects[idx].behind, self.projects[idx].dirty)
        };
        // In mirror mode a dirty straggler is reset by the next sync,
        // so it is not "stuck" — no amber warning needed.
        let behind_dirty = behind_dirty && !self.cfg.force_sync;
        let failed_id: Option<String> = if enter.is_some() {
            let base = base_of_project(&self.projects[idx]);
            self.projects
                .iter()
                .filter(|q| base_of_project(q) == base)
                .find(|q| self.failed_runs.contains(&q.id))
                .map(|q| q.id.clone())
        } else if self.failed_runs.contains(&id) {
            Some(id.clone())
        } else {
            None
        };
        let base_self = base_of_project(&self.projects[idx]);
        let hidden = self.cfg.hidden.iter().any(|h| h == &base_self);
        let archived = self
            .projects
            .iter()
            .filter(|q| base_of_project(q) == base_self)
            .any(|q| q.repo.as_ref().is_some_and(|r| r.archived));
        let deps_stale = self
            .projects
            .iter()
            .filter(|q| base_of_project(q) == base_self)
            .any(|q| q.deps_stale);
        let status: Option<String> = self.cfg.statuses.get(base_self.as_str()).cloned();
        let family = self.family_count(&base_self);
        let missing_gh = self
            .projects
            .iter()
            .filter(|q| base_of_project(q) == base_self)
            .any(|q| self.missing_on_github(q));
        let me = &self.projects[idx];
        let compare_label: Option<String> = if me.is_local() && me.is_git {
            Some(match &self.compare_from {
                Some(from) if from == &id => "Отменить выбор для сравнения".to_string(),
                Some(from)
                    if self.project(from).map(base_of_project).as_ref() == Some(&base_self) =>
                {
                    format!("Сравнить с «{from}»")
                }
                _ => "Сравнить с другой копией…".to_string(),
            })
        } else {
            None
        };
        let gone = gone
            || self.projects[idx].upstream_gone
            || (enter.is_some()
                && self
                    .projects
                    .iter()
                    .filter(|q| base_of_project(q) == base_self)
                    .any(|q| q.upstream_gone));
        let time = ui.ctx().input(|i| i.time);

        ui.push_id(&id, |ui| {
            let p = &self.projects[idx];
            let info = CardInfo {
                tex,
                running,
                url: url.as_deref(),
                port,
                title: title.as_deref(),
                enter: enter.as_deref(),
                copies,
                age: age.as_deref(),
                size: size.as_deref(),
                gone,
                pinned,
                behind,
                behind_dirty,
                failed_id: failed_id.as_deref(),
                hidden,
                archived,
                deps_stale,
                compare_label: compare_label.as_deref(),
                status: status.as_deref(),
                family,
                missing_gh,
                cell_w,
                cell_h,
                time,
            };
            card_paint(ui, p, info, actions);
        });
    }

    /// Bottom hairline status strip (ArtCraft-style): last check
    /// time on the left, collection counters on the right.
    fn status_bar(&self, ctx: &egui::Context) {
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let checked = match self.last_sync_ok_ts {
            Some(ts) => {
                let age = crate::util::age_string(ts, now_ts);
                if age == "только что" {
                    "Проверено только что · через GitHub".to_string()
                } else {
                    format!("Проверено {age} назад · через GitHub")
                }
            }
            None => "Ещё не проверялось".to_string(),
        };
        let groups = self
            .projects
            .iter()
            .map(base_of_project)
            .collect::<HashSet<_>>()
            .len();
        let copies = self.projects.iter().filter(|p| p.is_local()).count();
        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new(checked.to_uppercase()).size(9.5).color(C_DIM));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "ПРОЕКТОВ: {groups} · КОПИЙ: {copies} · ЗАПУЩЕНО: {}",
                            self.running.len()
                        ))
                        .size(9.5)
                        .color(C_DIM),
                    );
                });
            });
            ui.add_space(3.0);
        });
    }

    fn log_panel(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let id = match &self.log_target {
            Some(i) => i.clone(),
            None => return,
        };
        let name = self
            .project(&id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.clone());
        let url = self.running.get(&id).and_then(|r| r.url());
        let is_running = self.running.contains_key(&id);
        let logs_text = match self.logs.get(&id) {
            Some(b) => match b.lock() {
                Ok(g) => g.iter().cloned().collect::<Vec<String>>().join("\n"),
                Err(_) => String::new(),
            },
            None => String::new(),
        };

        let mut close = false;
        let mut clear = false;
        let mut copy = false;
        let mut save = false;
        egui::TopBottomPanel::bottom("logs")
            .resizable(true)
            .default_height(230.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("ЛОГИ — {name}"))
                            .size(12.0)
                            .strong()
                            .color(C_DIM),
                    );
                    if let Some(u) = &url {
                        if ui.button(RichText::new(u.as_str()).color(C_BLUE)).clicked() {
                            actions.push(Action::OpenBrowser(id.clone()));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Закрыть").clicked() {
                            close = true;
                        }
                        if ui.button("Очистить").clicked() {
                            clear = true;
                        }
                        if ui.button("Копировать").clicked() {
                            copy = true;
                        }
                        if ui.button("Сохранить…").clicked() {
                            save = true;
                        }
                        if is_running {
                            if ui.button("Остановить").clicked() {
                                actions.push(Action::Stop(id.clone()));
                            }
                            if ui.button("Перезапустить").clicked() {
                                actions.push(Action::Restart(id.clone()));
                            }
                        }
                    });
                });
                ui.separator();
                egui::ScrollArea::both()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(
                            RichText::new(logs_text.as_str())
                                .monospace()
                                .size(12.0)
                                .color(Color32::from_rgb(190, 195, 205)),
                        ));
                    });
            });
        if close {
            self.log_target = None;
        }
        if clear {
            if let Some(b) = self.logs.get(&id) {
                if let Ok(mut g) = b.lock() {
                    g.clear();
                }
            }
        }
        if copy {
            ctx.copy_text(logs_text.clone());
            self.toast("Лог скопирован в буфер обмена");
        }
        if save {
            let file_name = format!("{}.log.txt", id.replace(['/', '\\'], "_"));
            if let Some(path) = rfd::FileDialog::new().set_file_name(&file_name).save_file() {
                match std::fs::write(&path, &logs_text) {
                    Ok(()) => self.toast(format!("Лог сохранён: {}", path.display())),
                    Err(e) => self.toast(format!("Не удалось сохранить лог: {e}")),
                }
            }
        }
    }

    /// Built-in README viewer (lightweight markdown rendering).
    fn readme_window(&mut self, ctx: &egui::Context) {
        let Some((_, title, state)) = self.readme.clone() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.readme = None;
            return;
        }
        let mut close = false;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("readme_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("readme"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 620.0));
                    ui.set_max_width(dialog_w(ctx, 620.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("README — {title}"))
                                .size(14.0)
                                .strong()
                                .color(C_TEXT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("×").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    match &state {
                        None => {
                            ui.label(RichText::new("Загружаю…").size(12.0).color(C_DIM));
                        }
                        Some(Err(e)) => {
                            ui.label(RichText::new(e.as_str()).size(12.0).color(C_RED));
                        }
                        Some(Ok(text)) => {
                            egui::ScrollArea::vertical()
                                .max_height(dialog_scroll_h(ctx, 520.0))
                                .show(ui, |ui| {
                                    ui.set_min_width((dialog_w(ctx, 620.0) - 16.0).max(200.0));
                                    let mut prev_blank = true;
                                    for (kind, line) in crate::util::md_lines(text) {
                                        use crate::util::MdLine::*;
                                        match kind {
                                            Blank => {
                                                if !prev_blank {
                                                    ui.add_space(5.0);
                                                }
                                                prev_blank = true;
                                            }
                                            H1 => {
                                                ui.add_space(6.0);
                                                ui.label(
                                                    RichText::new(line)
                                                        .size(17.0)
                                                        .strong()
                                                        .color(C_TEXT),
                                                );
                                                prev_blank = false;
                                            }
                                            H2 => {
                                                ui.add_space(5.0);
                                                ui.label(
                                                    RichText::new(line)
                                                        .size(14.5)
                                                        .strong()
                                                        .color(C_TEXT),
                                                );
                                                prev_blank = false;
                                            }
                                            H3 => {
                                                ui.add_space(4.0);
                                                ui.label(
                                                    RichText::new(line)
                                                        .size(13.0)
                                                        .strong()
                                                        .color(C_TEXT),
                                                );
                                                prev_blank = false;
                                            }
                                            Code => {
                                                ui.label(
                                                    RichText::new(line)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(Color32::from_rgb(190, 195, 205)),
                                                );
                                                prev_blank = false;
                                            }
                                            Bullet => {
                                                ui.label(
                                                    RichText::new(format!("• {line}"))
                                                        .size(12.0)
                                                        .color(C_TEXT),
                                                );
                                                prev_blank = false;
                                            }
                                            Text => {
                                                ui.label(
                                                    RichText::new(line).size(12.0).color(C_TEXT),
                                                );
                                                prev_blank = false;
                                            }
                                        }
                                    }
                                });
                        }
                    }
                });
            });
        if close {
            self.readme = None;
        }
    }

    /// Note editor for one repository (empty note = removed).
    /// First-run wizard: projects folder + GitHub token in one
    /// small dialog, shown once until completed or skipped.
    fn welcome_window(&mut self, ctx: &egui::Context) {
        if !self.welcome_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.finish_welcome(false);
            return;
        }
        let mut apply = false;
        let mut skip = false;
        let mut browse = false;
        let mut create_token = false;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("welcome_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("welcome"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 520.0));
                    ui.set_max_width(dialog_w(ctx, 520.0));
                    ui.label(
                        RichText::new("Добро пожаловать в Labs Hub")
                            .size(16.0)
                            .strong()
                            .color(C_TEXT),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Пара настроек — и хаб подтянет ваши репозитории с GitHub, будет держать локальные копии актуальными и запускать прототипы в один клик. Всё это потом меняется в «Настройках».")
                            .size(12.0)
                            .color(C_DIM),
                    );
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("Папка проектов")
                            .size(11.0)
                            .strong()
                            .color(C_DIM),
                    );
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.welcome_dir)
                                .desired_width(340.0),
                        );
                        if ui.button("Обзор…").clicked() {
                            browse = true;
                        }
                    });
                    ui.label(
                        RichText::new("Сюда хаб скачивает копии репозиториев для просмотра и запуска. Свои папки тоже можно просто класть сюда вручную.")
                            .size(11.5)
                            .color(C_DIM),
                    );
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("GitHub-токен")
                            .size(11.0)
                            .strong()
                            .color(C_DIM),
                    );
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.welcome_token)
                                .password(true)
                                .hint_text("ghp_… или github_pat_…")
                                .desired_width(340.0),
                        );
                        if ui.button("Создать токен").clicked() {
                            create_token = true;
                        }
                    });
                    ui.label(
                        RichText::new("Нужен для приватных репозиториев: классический токен со scope repo или fine-grained с доступом к вашим репозиториям. Без токена хаб работает с локальными папками и публичными репозиториями.")
                            .size(11.5)
                            .color(C_DIM),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.button(RichText::new("Начать").strong()).clicked() {
                            apply = true;
                        }
                        if ui.button("Пропустить").clicked() {
                            skip = true;
                        }
                    });
                });
            });
        if browse {
            let start = if self.welcome_dir.trim().is_empty() {
                Config::default().projects_dir
            } else {
                self.welcome_dir.clone()
            };
            if let Some(picked) = rfd::FileDialog::new()
                .set_title("Папка проектов")
                .set_directory(Path::new(&start))
                .pick_folder()
            {
                self.welcome_dir = picked.to_string_lossy().to_string();
            }
        }
        if create_token {
            let _ = open::that(
                "https://github.com/settings/tokens/new?scopes=repo&description=LabsHub",
            );
        }
        if apply {
            self.finish_welcome(true);
        } else if skip {
            self.finish_welcome(false);
        }
    }

    fn finish_welcome(&mut self, apply: bool) {
        self.welcome_open = false;
        self.cfg.welcomed = true;
        if apply {
            let dir = self.welcome_dir.trim().to_string();
            if !dir.is_empty() {
                self.cfg.projects_dir = dir;
            }
            self.cfg.token = self.welcome_token.trim().to_string();
        }
        self.cfg.save();
        // (Re)kick discovery with the chosen settings.
        self.start_scan();
        if !self.cfg.token.is_empty() {
            self.start_sync();
        }
        if apply {
            self.toast("Настройка завершена — синхронизируюсь");
        }
    }

    fn note_window(&mut self, ctx: &egui::Context) {
        let Some((base, _)) = self.note_edit.clone() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.note_edit = None;
            return;
        }
        let mut save = false;
        let mut cancel = false;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("note_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("note_edit"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 420.0));
                    ui.set_max_width(dialog_w(ctx, 420.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Заметка — {base}"))
                                .size(14.0)
                                .strong()
                                .color(C_TEXT),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.button("×").clicked() {
                                    cancel = true;
                                }
                            },
                        );
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Что это за прототип и в каком он состоянии. Видна на странице проекта; пустая заметка удаляется.")
                            .size(11.5)
                            .color(C_DIM),
                    );
                    ui.add_space(6.0);
                    if let Some((_, text)) = &mut self.note_edit {
                        ui.add(
                            egui::TextEdit::multiline(text)
                                .desired_rows(4)
                                .desired_width(f32::INFINITY),
                        );
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Сохранить").clicked() {
                            save = true;
                        }
                        if ui.button("Отмена").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if save {
            if let Some((base, text)) = self.note_edit.take() {
                let text = text.trim().to_string();
                if text.is_empty() {
                    self.cfg.notes.remove(&base);
                    self.toast("Заметка удалена");
                } else {
                    self.cfg.notes.insert(base, text);
                    self.toast("Заметка сохранена");
                }
                self.cfg.save();
            }
        }
        if cancel {
            self.note_edit = None;
        }
    }

    /// Running-servers overview: url/port, uptime, quick actions.
    fn servers_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.servers_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.servers_open = false;
            return;
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        let mut rows: Vec<(String, String, Option<String>, u16, Duration)> = self
            .running
            .iter()
            .map(|(id, r)| {
                let name = self
                    .project(id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| id.clone());
                (id.clone(), name, r.url(), r.port, r.started_at.elapsed())
            })
            .collect();
        rows.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        let mut close = false;
        let mut stop_all = false;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("servers_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("servers"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 520.0));
                    ui.set_max_width(dialog_w(ctx, 520.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Запущенные серверы")
                                .size(14.0)
                                .strong()
                                .color(C_TEXT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("×").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if rows.is_empty() {
                        ui.label(
                            RichText::new("Нет запущенных серверов.")
                                .size(12.0)
                                .color(C_DIM),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .max_height(dialog_scroll_h(ctx, 430.0))
                        .show(ui, |ui| {
                            for (id, name, url, port, up) in &rows {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(name.as_str())
                                            .size(12.5)
                                            .strong()
                                            .color(C_TEXT),
                                    );
                                    match url {
                                        Some(u) => {
                                            if ui
                                                .button(
                                                    RichText::new(u.as_str())
                                                        .size(11.5)
                                                        .color(C_BLUE),
                                                )
                                                .clicked()
                                            {
                                                actions.push(Action::OpenBrowser(id.clone()));
                                            }
                                        }
                                        None => {
                                            ui.label(
                                                RichText::new(format!(":{port}"))
                                                    .size(11.5)
                                                    .color(C_DIM),
                                            );
                                        }
                                    }
                                    ui.label(
                                        RichText::new(format!(
                                            "работает {}",
                                            crate::util::format_duration(up.as_secs())
                                        ))
                                        .size(11.0)
                                        .color(C_DIM),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    if ui.button("Логи").clicked() {
                                        actions.push(Action::ToggleLogs(id.clone()));
                                    }
                                    if ui.button("Перезапустить").clicked() {
                                        actions.push(Action::Restart(id.clone()));
                                    }
                                    if ui.button("Остановить").clicked() {
                                        actions.push(Action::Stop(id.clone()));
                                    }
                                });
                                ui.separator();
                            }
                        });
                    if rows.len() > 1
                        && ui
                            .button(RichText::new("Остановить все").size(11.5))
                            .clicked()
                    {
                        stop_all = true;
                    }
                });
            });
        if close {
            self.servers_open = false;
        }
        if stop_all {
            let ids: Vec<String> = self.running.keys().cloned().collect();
            let n = ids.len();
            for id in ids {
                self.do_stop(&id);
            }
            self.toast(format!("Остановлено серверов: {n}"));
            self.servers_open = false;
        }
    }

    /// «Что нового» digest: updates applied this session (newest
    /// first) with the commit subjects that arrived.
    fn whatsnew_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.whatsnew_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.whatsnew_open = false;
            return;
        }
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut close = false;
        let mut enter: Option<String> = None;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("whatsnew_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("whatsnew"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 520.0));
                    ui.set_max_width(dialog_w(ctx, 520.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Что нового")
                                .size(14.0)
                                .strong()
                                .color(C_TEXT),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.button("×").clicked() {
                                    close = true;
                                }
                            },
                        );
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Обновления, применённые в этой сессии (клик по названию — открыть проект).")
                            .size(11.5)
                            .color(C_DIM),
                    );
                    ui.add_space(6.0);
                    if self.whatsnew.is_empty() {
                        ui.label(
                            RichText::new("Пока ничего не обновлялось.")
                                .size(12.0)
                                .color(C_DIM),
                        );
                    }
                    egui::ScrollArea::vertical()
                        .max_height(dialog_scroll_h(ctx, 430.0))
                        .show(ui, |ui| {
                            ui.set_min_width((dialog_w(ctx, 520.0) - 16.0).max(200.0));
                            for e in &self.whatsnew {
                                ui.horizontal(|ui| {
                                    if ui
                                        .button(
                                            RichText::new(e.name.as_str())
                                                .size(12.5)
                                                .strong()
                                                .color(C_TEXT),
                                        )
                                        .clicked()
                                    {
                                        enter = Some(e.base.clone());
                                    }
                                    let age = crate::util::age_string(e.at, now_ts);
                                    ui.label(
                                        RichText::new(format!(
                                            "коммитов: {} · {}",
                                            e.total,
                                            if age == "только что" {
                                                age
                                            } else {
                                                format!("{age} назад")
                                            }
                                        ))
                                        .size(11.0)
                                        .color(C_DIM),
                                    );
                                });
                                for s in &e.subjects {
                                    ui.label(
                                        RichText::new(format!("• {s}"))
                                            .size(11.5)
                                            .color(C_DIM),
                                    );
                                }
                                if e.total > e.subjects.len() {
                                    ui.label(
                                        RichText::new(format!(
                                            "…и ещё {}",
                                            e.total - e.subjects.len()
                                        ))
                                        .size(11.5)
                                        .color(C_DIM),
                                    );
                                }
                                ui.separator();
                            }
                        });
                });
            });
        if close {
            self.whatsnew_open = false;
        }
        if let Some(base) = enter {
            self.whatsnew_open = false;
            actions.push(Action::EnterProject(base));
        }
    }

    /// Copy comparison: per-file +/- counts of B relative to A.
    fn compare_window(&mut self, ctx: &egui::Context) {
        if !self.compare_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.compare_open = false;
            return;
        }
        let (a_id, b_id) = match &self.compare_pair {
            Some((a, b)) => (a.clone(), b.clone()),
            None => return,
        };
        let label_of = |id: &str| -> String {
            match self.project(id) {
                Some(p) => match &p.branch {
                    Some(br) => format!("{} ({br})", p.id),
                    None => p.id.clone(),
                },
                None => id.to_string(),
            }
        };
        let (a_label, b_label) = (label_of(&a_id), label_of(&b_id));
        let mut close = false;
        let mut back = false;
        let mut open_file: Option<String> = None;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("compare_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("compare"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 560.0));
                    ui.set_max_width(dialog_w(ctx, 560.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Сравнение копий")
                                .size(14.0)
                                .strong()
                                .color(C_TEXT),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.button("×").clicked() {
                                    close = true;
                                }
                            },
                        );
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "{a_label} → {b_label}: что изменилось во второй копии относительно первой"
                        ))
                        .size(11.5)
                        .color(C_DIM),
                    );
                    ui.add_space(6.0);
                    if let Some((fpath, fstate)) = &self.compare_file {
                        ui.horizontal(|ui| {
                            if ui.button("← К списку файлов").clicked() {
                                back = true;
                            }
                            ui.label(
                                RichText::new(fpath.as_str())
                                    .monospace()
                                    .size(12.0)
                                    .color(C_TEXT),
                            );
                        });
                        ui.add_space(4.0);
                        match fstate {
                            None => {
                                ui.label(
                                    RichText::new("Загружаю diff…")
                                        .size(12.0)
                                        .color(C_DIM),
                                );
                            }
                            Some(Err(e)) => {
                                ui.label(
                                    RichText::new(format!("Не удалось получить diff: {e}"))
                                        .size(12.0)
                                        .color(C_RED),
                                );
                            }
                            Some(Ok(text)) if text.trim().is_empty() => {
                                ui.label(
                                    RichText::new("Нет текстовых изменений (возможно, файл переименован).")
                                        .size(12.0)
                                        .color(C_DIM),
                                );
                            }
                            Some(Ok(text)) => {
                                egui::ScrollArea::both()
                                    .max_height(dialog_scroll_h(ctx, 430.0))
                                    .show(ui, |ui| {
                                        for line in text.lines().take(1200) {
                                            let color = if line.starts_with("+++")
                                                || line.starts_with("---")
                                            {
                                                C_DIM
                                            } else if line.starts_with('+') {
                                                Color32::from_rgb(140, 200, 150)
                                            } else if line.starts_with('-') {
                                                Color32::from_rgb(220, 140, 130)
                                            } else if line.starts_with("@@") {
                                                C_BLUE
                                            } else {
                                                Color32::from_rgb(175, 180, 190)
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(line)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(color),
                                                )
                                                .wrap_mode(egui::TextWrapMode::Extend),
                                            );
                                        }
                                        if text.lines().count() > 1200 {
                                            ui.label(
                                                RichText::new("…diff обрезан…")
                                                    .size(11.0)
                                                    .color(C_DIM),
                                            );
                                        }
                                    });
                            }
                        }
                    } else {
                    match &self.compare_lines {
                        None => {
                            ui.label(
                                RichText::new("Считаю diff…").size(12.0).color(C_DIM),
                            );
                        }
                        Some(Err(e)) => {
                            ui.label(
                                RichText::new(format!("Не удалось сравнить: {e}"))
                                    .size(12.0)
                                    .color(C_RED),
                            );
                        }
                        Some(Ok(lines)) if lines.is_empty() => {
                            ui.label(
                                RichText::new("Копии не отличаются по отслеживаемым файлам.")
                                    .size(12.0)
                                    .color(C_DIM),
                            );
                        }
                        Some(Ok(lines)) => {
                            let total_add: usize =
                                lines.iter().filter_map(|l| l.added).sum();
                            let total_del: usize =
                                lines.iter().filter_map(|l| l.deleted).sum();
                            ui.label(
                                RichText::new(format!(
                                    "Файлов изменено: {} · +{total_add} −{total_del}",
                                    lines.len()
                                ))
                                .size(12.0)
                                .color(C_TEXT),
                            );
                            ui.add_space(4.0);
                            egui::ScrollArea::vertical()
                                .max_height(dialog_scroll_h(ctx, 430.0))
                                .show(ui, |ui| {
                                    ui.set_min_width((dialog_w(ctx, 560.0) - 16.0).max(200.0));
                                    for l in lines.iter().take(300) {
                                        ui.horizontal(|ui| {
                                            let textual =
                                                l.added.is_some() && l.deleted.is_some();
                                            if textual {
                                                if ui
                                                    .button(
                                                        RichText::new(l.path.as_str())
                                                            .monospace()
                                                            .size(11.5)
                                                            .color(C_TEXT),
                                                    )
                                                    .on_hover_text("Показать diff этого файла")
                                                    .clicked()
                                                {
                                                    open_file = Some(l.path.clone());
                                                }
                                            } else {
                                                ui.label(
                                                    RichText::new(l.path.as_str())
                                                        .monospace()
                                                        .size(11.5)
                                                        .color(C_TEXT),
                                                );
                                            }
                                            match (l.added, l.deleted) {
                                                (Some(a), Some(d)) => {
                                                    ui.label(
                                                        RichText::new(format!("+{a}"))
                                                            .size(11.5)
                                                            .color(C_GREEN),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!("−{d}"))
                                                            .size(11.5)
                                                            .color(C_RED),
                                                    );
                                                }
                                                _ => {
                                                    ui.label(
                                                        RichText::new("бинарный")
                                                            .size(11.5)
                                                            .color(C_DIM),
                                                    );
                                                }
                                            }
                                        });
                                    }
                                    if lines.len() > 300 {
                                        ui.label(
                                            RichText::new(format!(
                                                "…и ещё {} файлов",
                                                lines.len() - 300
                                            ))
                                            .size(11.5)
                                            .color(C_DIM),
                                        );
                                    }
                                });
                        }
                    }
                    }
                });
            });
        if close {
            self.compare_open = false;
        }
        if back {
            self.compare_file = None;
        }
        if let Some(f) = open_file {
            self.spawn_diff_text(&a_id, &b_id, f);
        }
    }

    /// Disk usage overview: repo groups by total local size (or by
    /// staleness), with one-click open / clean-artifacts per row.
    fn disk_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.disk_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.disk_open = false;
            return;
        }

        // Aggregate per repo group: total size, copies, last activity.
        struct Row {
            base: String,
            total: u64,
            measured: bool,
            copies: usize,
            activity: i64,
        }
        let mut rows: Vec<Row> = Vec::new();
        for proj in &self.projects {
            if !proj.is_local() {
                continue;
            }
            let base = base_of_project(proj);
            let act = proj
                .last_commit_ts
                .unwrap_or(0)
                .max(self.cfg.recent_runs.get(&proj.id).copied().unwrap_or(0));
            let size = self.dir_sizes.get(&proj.id).copied();
            match rows.iter_mut().find(|r| r.base == base) {
                Some(r) => {
                    r.copies += 1;
                    if let Some(b) = size {
                        r.total += b;
                        r.measured = true;
                    }
                    r.activity = r.activity.max(act);
                }
                None => rows.push(Row {
                    base,
                    total: size.unwrap_or(0),
                    measured: size.is_some(),
                    copies: 1,
                    activity: act,
                }),
            }
        }
        match self.disk_sort {
            DiskSort::Size => {
                rows.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.base.cmp(&b.base)))
            }
            DiskSort::Stale => rows.sort_by(|a, b| {
                a.activity
                    .cmp(&b.activity)
                    .then_with(|| b.total.cmp(&a.total))
            }),
        }
        let grand_total: u64 = rows.iter().map(|r| r.total).sum();
        let copies_total: usize = rows.iter().map(|r| r.copies).sum();
        let group_count = rows.len();
        let shown = group_count.min(120);
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let mut close = false;
        let mut remeasure = false;
        let mut clean_all = false;
        let mut sort_pick: Option<DiskSort> = None;
        let mut clean_bases: Vec<String> = Vec::new();
        let mut gc_bases: Vec<String> = Vec::new();
        let mut toggle_sel: Vec<String> = Vec::new();
        let mut preset_dead = false;
        let mut preset_stale = false;
        let mut clear_sel = false;
        let mut arm_delete = false;
        let mut disarm_delete = false;
        let mut confirm_delete_sel = false;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("disk_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("disk"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 640.0));
                    ui.set_max_width(dialog_w(ctx, 640.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Использование диска")
                                .size(14.0)
                                .strong()
                                .color(C_TEXT),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.button("×").clicked() {
                                    close = true;
                                }
                            },
                        );
                    });
                    // Collection at a glance: stacks, version
                    // families and recent activity across all repos.
                    {
                        let mut langs: std::collections::HashMap<String, usize> =
                            std::collections::HashMap::new();
                        let mut bases: std::collections::HashSet<String> =
                            std::collections::HashSet::new();
                        for p in &self.projects {
                            *langs.entry(p.display_language()).or_default() += 1;
                            bases.insert(base_of_project(p));
                        }
                        let mut top: Vec<(String, usize)> = langs.into_iter().collect();
                        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                        let stacks = top
                            .iter()
                            .take(5)
                            .map(|(l, n)| format!("{l} {n}"))
                            .collect::<Vec<_>>()
                            .join(" · ");
                        let mut fams: std::collections::HashMap<String, usize> =
                            std::collections::HashMap::new();
                        for b in &bases {
                            *fams.entry(crate::util::family_key(b)).or_default() += 1;
                        }
                        let fam_n = fams.values().filter(|n| **n > 1).count();
                        let fresh_n = rows
                            .iter()
                            .filter(|r| r.activity > 0 && now_ts - r.activity < 90 * 86_400)
                            .count();
                        ui.label(
                            RichText::new(format!(
                                "Коллекция: репозиториев {} · семейств версий {fam_n} · активных за 90 дней {fresh_n}",
                                bases.len()
                            ))
                            .size(11.5)
                            .color(C_DIM),
                        );
                        if !stacks.is_empty() {
                            ui.label(
                                RichText::new(format!("Стеки: {stacks}"))
                                    .size(11.5)
                                    .color(C_DIM),
                            );
                        }
                    }
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Проектов с копиями: {group_count} · копий: {copies_total} · занято: {}",
                                crate::util::human_size(grand_total)
                            ))
                            .size(12.0)
                            .color(C_DIM),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .button(RichText::new("Очистить артефакты везде").size(11.5))
                                    .on_hover_text("Удалить артефакты сборки (node_modules, target, .venv…) во всех локальных копиях, кроме запущенных. Зависимости переустановятся при следующем запуске")
                                    .clicked()
                                {
                                    clean_all = true;
                                }
                                if ui
                                    .button(RichText::new("Перемерить всё").size(11.5))
                                    .on_hover_text("Забыть измеренные размеры и замерить заново в фоне (например, после ручных удалений вне хаба)")
                                    .clicked()
                                {
                                    remeasure = true;
                                }
                            },
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Порядок:").size(11.5).color(C_DIM));
                        if ui
                            .selectable_label(self.disk_sort == DiskSort::Size, "по размеру")
                            .clicked()
                        {
                            sort_pick = Some(DiskSort::Size);
                        }
                        if ui
                            .selectable_label(self.disk_sort == DiskSort::Stale, "давно не трогали")
                            .clicked()
                        {
                            sort_pick = Some(DiskSort::Stale);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Выбрать:").size(11.5).color(C_DIM));
                        if ui
                            .button(RichText::new("брошенные").size(11.5))
                            .on_hover_text("Отметить все проекты со статусом «Брошено», у которых есть локальные копии")
                            .clicked()
                        {
                            preset_dead = true;
                        }
                        if ui
                            .button(RichText::new("не запускались 90+ дн.").size(11.5))
                            .on_hover_text("Отметить проекты, ни одна копия которых не запускалась из хаба больше 90 дней (или никогда)")
                            .clicked()
                        {
                            preset_stale = true;
                        }
                        if !self.disk_selected.is_empty()
                            && ui.button(RichText::new("снять выбор").size(11.5)).clicked()
                        {
                            clear_sel = true;
                        }
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("disk_body")
                        .max_height((screen.height() - 230.0).max(240.0))
                        .show(ui, |ui| {
                            ui.set_min_width((dialog_w(ctx, 640.0) - 16.0).max(200.0));
                            if rows.is_empty() {
                                ui.label(
                                    RichText::new("Локальных копий пока нет — откройте проект в галерее и скачайте ветку, тогда здесь появятся размеры и очистка.")
                                        .size(12.5)
                                        .color(C_DIM),
                                );
                            }
                            for r in rows.iter().take(shown) {
                                ui.horizontal(|ui| {
                                    let mut sel = self.disk_selected.contains(&r.base);
                                    if ui.checkbox(&mut sel, "").changed() {
                                        toggle_sel.push(r.base.clone());
                                    }
                                    if ui
                                        .button(RichText::new(r.base.as_str()).size(12.5))
                                        .on_hover_text("Открыть страницу проекта")
                                        .clicked()
                                    {
                                        actions.push(Action::EnterProject(r.base.clone()));
                                        close = true;
                                    }
                                    let size_txt = if r.measured {
                                        crate::util::human_size(r.total)
                                    } else {
                                        "замеряется…".to_string()
                                    };
                                    let mut meta = format!("{size_txt} · копий: {}", r.copies);
                                    if r.activity > 0 {
                                        meta.push_str(&format!(
                                            " · активность {}",
                                            crate::util::age_string(r.activity, now_ts)
                                        ));
                                    }
                                    ui.label(RichText::new(meta).size(11.5).color(C_DIM));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .button(
                                                    RichText::new("Очистить артефакты")
                                                        .size(11.0),
                                                )
                                                .on_hover_text("Удалить node_modules, target, dist и т. п. во всех локальных копиях этого репозитория; зависимости при следующем запуске встанут из общих кэшей")
                                                .clicked()
                                            {
                                                clean_bases.push(r.base.clone());
                                            }
                                            if ui
                                                .button(RichText::new("Сжать (gc)").size(11.0))
                                                .on_hover_text("git gc во всех локальных копиях: упаковать объекты и освободить место в папках .git")
                                                .clicked()
                                            {
                                                gc_bases.push(r.base.clone());
                                            }
                                        },
                                    );
                                });
                            }
                            if group_count > shown {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "…и ещё {} (меньше по списку)",
                                        group_count - shown
                                    ))
                                    .size(11.5)
                                    .color(C_DIM),
                                );
                            }
                        });
                    if !self.disk_selected.is_empty() {
                        ui.add_space(6.0);
                        ui.separator();
                        let (sel_copies, sel_bytes) = rows
                            .iter()
                            .filter(|r| self.disk_selected.contains(&r.base))
                            .fold((0usize, 0u64), |(c, b), r| (c + r.copies, b + r.total));
                        ui.label(
                            RichText::new(format!(
                                "Выбрано проектов: {} · копий: {} · освободится ≈ {}",
                                self.disk_selected.len(),
                                sel_copies,
                                crate::util::human_size(sel_bytes)
                            ))
                            .size(12.0)
                            .color(C_TEXT),
                        );
                        ui.horizontal(|ui| {
                            if self.disk_delete_armed {
                                if ui
                                    .button(
                                        RichText::new("Подтвердить удаление")
                                            .size(11.5)
                                            .color(C_RED),
                                    )
                                    .clicked()
                                {
                                    confirm_delete_sel = true;
                                }
                                if ui.button(RichText::new("Отмена").size(11.5)).clicked() {
                                    disarm_delete = true;
                                }
                                ui.label(
                                    RichText::new("Папки копий удалятся безвозвратно; с GitHub можно скачать заново")
                                        .size(11.0)
                                        .color(C_DIM),
                                );
                            } else if ui
                                .button(RichText::new("Удалить выбранные копии").size(11.5))
                                .on_hover_text("Удалить локальные папки всех копий выбранных проектов, включая варианты веток и откатов. Сами репозитории останутся в галерее как облачные")
                                .clicked()
                            {
                                arm_delete = true;
                            }
                        });
                    }
                });
            });

        if let Some(s) = sort_pick {
            self.disk_sort = s;
        }
        if close {
            self.disk_open = false;
        }
        if clean_all {
            self.do_clean_all_artifacts();
        }
        if remeasure {
            // Keep showing the old numbers until fresh ones land.
            self.sizes_fresh.clear();
            self.measure_missing_sizes();
        }
        for base in gc_bases {
            self.do_gc_base(&base);
        }
        for base in clean_bases {
            let ids: Vec<String> = self
                .projects
                .iter()
                .filter(|p| base_of_project(p) == base && p.is_local())
                .map(|p| p.id.clone())
                .collect();
            for id in ids {
                self.do_clean_artifacts(&id);
            }
        }
        for base in toggle_sel {
            if !self.disk_selected.remove(&base) {
                self.disk_selected.insert(base);
            }
            self.disk_delete_armed = false;
        }
        if clear_sel {
            self.disk_selected.clear();
            self.disk_delete_armed = false;
        }
        if preset_dead {
            self.apply_disk_preset(true);
        }
        if preset_stale {
            self.apply_disk_preset(false);
        }
        if arm_delete {
            self.disk_delete_armed = true;
        }
        if disarm_delete || close {
            self.disk_delete_armed = false;
        }
        if confirm_delete_sel {
            self.disk_delete_armed = false;
            self.do_delete_selected();
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.settings_open = false;
            return;
        }
        let mut save = false;
        let mut cancel = false;
        let mut browse = false;
        let mut create_token = false;
        let mut check_token_click = false;
        let mut check_update_click = false;
        let mut do_update_click = false;
        let mut clean_caches_click = false;
        let mut diag_click = false;
        let mut diag_open_base: Option<String> = None;
        let mut diag_delete: Option<String> = None;
        let mut diag_reclone: Option<String> = None;
        let mut export_click = false;
        let mut import_click = false;
        let mut diag_copy_click = false;

        // A centered Area, not egui::Window: an Area always hugs its
        // content, while a Window remembers a rect in egui memory —
        // users kept seeing this dialog stretched full-height.
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("settings_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("settings"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 552.0));
                    ui.set_max_width(dialog_w(ctx, 552.0));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Настройки").size(14.0).strong().color(C_TEXT));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.button("×").clicked() {
                                    cancel = true;
                                }
                            },
                        );
                    });
                    ui.add_space(2.0);
                    egui::ScrollArea::vertical()
                        .id_salt("settings_body")
                        .max_height((screen.height() - 235.0).max(240.0))
                        .show(ui, |ui| {
                            ui.set_min_width((dialog_w(ctx, 552.0) - 16.0).max(200.0));
                            ui.add_space(4.0);
                ui.label(RichText::new("GITHUB").size(11.0).strong().color(C_DIM));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.token)
                            .password(!self.show_token)
                            .hint_text("Personal Access Token")
                            .desired_width(390.0),
                    );
                    if ui
                        .button(if self.show_token { "Скрыть" } else { "Показать" })
                        .clicked()
                    {
                        self.show_token = !self.show_token;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Нужен доступ к приватным репозиториям: classic со scope «repo» или fine-grained (All repositories + Contents: Read). Хранится локально: ~/.labshub/config.json")
                            .size(11.5)
                            .color(C_DIM),
                    );
                });
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Создать токен").size(11.5).color(C_BLUE))
                        .clicked()
                    {
                        create_token = true;
                    }
                    if ui
                        .add_enabled(
                            !self.token_checking,
                            egui::Button::new(RichText::new("Проверить").size(11.5)),
                        )
                        .clicked()
                    {
                        check_token_click = true;
                    }
                });
                if let Some(status) = &self.token_status {
                    ui.label(RichText::new(status).size(11.5).color(C_DIM));
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(RichText::new("ПРОЕКТЫ").size(11.0).strong().color(C_DIM));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.projects_dir)
                            .hint_text("Папка проектов")
                            .desired_width(390.0),
                    );
                    if ui.button("Обзор…").clicked() {
                        browse = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Только репозитории, где в имени есть:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.repo_filter)
                            .hint_text("( пусто — все )")
                            .desired_width(170.0),
                    );
                });
                ui.checkbox(
                    &mut self.draft.auto_clone,
                    "Автоматически клонировать новые репозитории",
                );
                ui.checkbox(
                    &mut self.draft.force_sync,
                    "Обновлять копии до состояния GitHub, сбрасывая локальные изменения",
                );
                ui.label(
                    RichText::new(
                        "Labs Hub — для просмотра и запуска: при обновлении копия приводится точно к GitHub (git reset --hard). Правки, сделанные прямо в папках копий, будут затёрты — редактируйте через GitHub Desktop/CLI и пушьте. Неотслеживаемые git файлы и копии-откаты на коммит не трогаются. Выключено = осторожный режим: грязные копии пропускаются.",
                    )
                    .size(11.5)
                    .color(C_DIM),
                );
                ui.checkbox(
                    &mut self.draft.auto_update,
                    "Автоматически обновлять все установленные копии до последних версий",
                );
                ui.label(
                    RichText::new(
                        "Включено: при каждой синхронизации (интервал — ниже) хаб сам приводит все локальные копии к состоянию GitHub. Выключено: синхронизация только проверяет и обновляет бейджи «↓N», а сами обновления применяются вручную — кликом по бейджу или по счётчику «↓ Обновления».",
                    )
                    .size(11.5)
                    .color(C_DIM),
                );
                ui.checkbox(
                    &mut self.draft.auto_clean_artifacts,
                    "Автоочистка артефактов у давно не запускавшихся копий",
                );
                ui.label(
                    RichText::new(
                        "После первой синхронизации в запуске хаб сам удалит node_modules, target и dist у копий, которые не запускали больше 90 дней, и покажет одним уведомлением, сколько места освободилось.",
                    )
                    .size(11.5)
                    .color(C_DIM),
                );
                ui.checkbox(
                    &mut self.draft.partial_clone,
                    "Быстрые частичные клоны (git clone --filter=blob:none)",
                );
                ui.label(
                    RichText::new(
                        "Скачивание больших репозиториев заметно быстрее и легче по диску: содержимое файлов докачивается по мере надобности. Минус: откат на старые коммиты и сравнение копий в таких клонах потребуют сеть.",
                    )
                    .size(11.5)
                    .color(C_DIM),
                );

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(RichText::new("ЗАПУСК").size(11.0).strong().color(C_DIM));
                ui.horizontal(|ui| {
                    ui.label("Автообновление каждые");
                    ui.add(
                        egui::DragValue::new(&mut self.draft.update_interval_min)
                            .range(0..=240)
                            .speed(0.2),
                    );
                    ui.label("мин  (0 — выключено)");
                });
                ui.horizontal(|ui| {
                    ui.label("Выделять порты начиная с");
                    ui.add(
                        egui::DragValue::new(&mut self.draft.base_port)
                            .range(1024..=60000)
                            .speed(1.0),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("Пакетный менеджер (Node):");
                    egui::ComboBox::from_id_salt("pm_combo")
                        .selected_text(self.draft.package_manager.clone())
                        .show_ui(ui, |ui| {
                            for pm in ["auto", "pnpm", "npm", "yarn", "bun"] {
                                ui.selectable_value(
                                    &mut self.draft.package_manager,
                                    pm.to_string(),
                                    pm,
                                );
                            }
                        });
                });
                ui.checkbox(
                    &mut self.draft.open_browser_on_run,
                    "Открывать браузер при запуске проекта",
                );
                ui.checkbox(
                    &mut self.draft.resume_running,
                    "Перезапускать серверы после перезапуска Labs Hub (вкл. самообновление)",
                );
                ui.checkbox(
                    &mut self.draft.run_after_install,
                    "Запускать сразу после установки копии ветки/коммита (по умолчанию — только установка)",
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Общие хранилки зависимостей (pnpm store, кэши npm и pip) лежат в ~/.labshub/shared и переиспользуются всеми проектами.",
                    )
                    .size(11.5)
                    .color(C_DIM),
                );
                for (label, bytes) in &self.cache_sizes {
                    ui.label(
                        RichText::new(format!("• {label}: {}", crate::util::human_size(*bytes)))
                            .size(11.5)
                            .color(C_DIM),
                    );
                }
                if !self.cache_sizes.is_empty()
                    && ui
                        .button(RichText::new("Очистить кэши").size(11.5))
                        .on_hover_text("Удалить скачанные пакеты и кэш превью. Проекты не пострадают (pnpm-ссылки сохранят файлы), при надобности всё скачается заново")
                        .clicked()
                {
                    clean_caches_click = true;
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(RichText::new("ДИАГНОСТИКА").size(11.0).strong().color(C_DIM));
                ui.horizontal(|ui| {
                    if ui
                        .button(
                            RichText::new(if self.diag_busy {
                                "Проверяю…"
                            } else {
                                "Проверить окружение"
                            })
                            .size(11.5),
                        )
                        .on_hover_text("Найти на этой машине git, node, npm, python, cargo и PowerShell и показать их версии. Если инструмента нет, проекты на нём запускаться не будут")
                        .clicked()
                    {
                        diag_click = true;
                    }
                    if ui
                        .button(RichText::new("Скопировать отчёт").size(11.5))
                        .on_hover_text("Версия хаба, ОС, папка проектов, токен и найденные инструменты одним текстом — удобно прислать при сообщении об ошибке")
                        .clicked()
                    {
                        diag_copy_click = true;
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Экспорт разметки…").size(11.5))
                        .on_hover_text("Сохранить в файл всё, что вы разметили руками: скрытые, закреплённые, статусы и заметки (по именам репозиториев)")
                        .clicked()
                    {
                        export_click = true;
                    }
                    if ui
                        .button(RichText::new("Импорт разметки…").size(11.5))
                        .on_hover_text("Подмешать разметку из ранее экспортированного файла: списки объединятся, статусы и заметки по совпадающим именам перезапишутся")
                        .clicked()
                    {
                        import_click = true;
                    }
                });
                match &self.diag {
                    Some(tools) => {
                        for tool in tools {
                            let (mark, color) = match &tool.version {
                                Some(v) => (format!("✓ {v}"), C_GREEN),
                                None => ("✗ не найден в PATH".to_string(), C_RED),
                            };
                            ui.label(
                                RichText::new(format!("• {} — {}", tool.name, mark))
                                    .size(11.5)
                                    .color(color),
                            );
                        }
                    }
                    None => {
                        ui.label(
                            RichText::new("Окружение ещё не проверялось в этом запуске.")
                                .size(11.5)
                                .color(C_DIM),
                        );
                    }
                }
                // Collection health: copies whose GitHub repo is gone
                // or whose git metadata looks empty/damaged.
                let mut problems: Vec<(String, String, &'static str)> = Vec::new();
                for p in &self.projects {
                    if !p.is_local() {
                        continue;
                    }
                    if self.missing_on_github(p) {
                        problems.push((
                            base_of_project(p),
                            p.id.clone(),
                            "репозиторий не найден на GitHub (удалён, переименован или токен потерял доступ)",
                        ));
                    } else if p.git_broken {
                        problems.push((
                            base_of_project(p),
                            p.id.clone(),
                            "git пустой или повреждён (нет HEAD)",
                        ));
                    }
                }
                if !problems.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("Проблемы с копиями ({})", problems.len()))
                            .size(11.5)
                            .color(C_AMBER),
                    );
                    for (base, id, what) in problems.iter().take(10) {
                        ui.horizontal(|ui| {
                            if ui.button(RichText::new(id.as_str()).size(11.5)).clicked() {
                                diag_open_base = Some(base.clone());
                            }
                            ui.label(RichText::new(*what).size(11.0).color(C_DIM));
                            let can_reclone = self.project(id).is_some_and(|p| {
                                p.git_broken && p.repo.is_some() && p.variant_of.is_none()
                            });
                            if can_reclone
                                && ui
                                    .button(RichText::new("Скачать заново").size(11.0))
                                    .on_hover_text("Удалить повреждённую копию и склонировать репозиторий заново в ту же папку (потребуется подтверждение удаления)")
                                    .clicked()
                            {
                                diag_reclone = Some(id.clone());
                            }
                            if ui
                                .button(RichText::new("Удалить копию").size(11.0))
                                .on_hover_text("Удалить локальную копию с диска (репозиторий на GitHub не трогается; потребуется подтверждение)")
                                .clicked()
                            {
                                diag_delete = Some(id.clone());
                            }
                        });
                    }
                    if problems.len() > 10 {
                        ui.label(
                            RichText::new(format!("…и ещё {}", problems.len() - 10))
                                .size(11.5)
                                .color(C_DIM),
                        );
                    }
                }

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(RichText::new("LABS HUB").size(11.0).strong().color(C_DIM));
                ui.label(
                    RichText::new(format!(
                        "Версия {} · коммит {} · ветка {}",
                        env!("CARGO_PKG_VERSION"),
                        crate::self_update::short(crate::self_update::current_commit()),
                        crate::self_update::current_branch().unwrap_or("—")
                    ))
                    .size(11.5)
                    .color(C_DIM),
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !self.update_checking,
                            egui::Button::new(RichText::new("Проверить обновления").size(11.5)),
                        )
                        .clicked()
                    {
                        check_update_click = true;
                    }
                    if self.update_latest.is_some()
                        && ui
                            .button(
                                RichText::new("Обновить и перезапустить")
                                    .size(11.5)
                                    .color(C_BLUE),
                            )
                            .clicked()
                    {
                        do_update_click = true;
                    }
                });
                if let Some(status) = &self.update_status {
                    ui.label(RichText::new(status).size(11.5).color(C_DIM));
                }

                ui.add_space(4.0);
                        });
                    // Pinned footer: Save/Cancel stay visible under the
                    // scrollable body instead of hiding at its very end.
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui.button("  Сохранить  ").clicked() {
                                    save = true;
                                }
                                if ui.button("Отмена").clicked() {
                                    cancel = true;
                                }
                            },
                        );
                    });
                });
            });
        if browse {
            let start = if self.draft.projects_dir.trim().is_empty() {
                Config::default().projects_dir
            } else {
                self.draft.projects_dir.clone()
            };
            if let Some(p) = rfd::FileDialog::new()
                .set_title("Папка проектов")
                .set_directory(Path::new(&start))
                .pick_folder()
            {
                self.draft.projects_dir = p.to_string_lossy().to_string();
            }
            self.settings_open = true;
        }
        if create_token {
            let _ = open::that(
                "https://github.com/settings/tokens/new?scopes=repo&description=LabsHub",
            );
        }
        if check_token_click {
            self.start_token_check();
        }
        if check_update_click {
            self.start_update_check();
        }
        if do_update_click {
            self.start_self_update();
        }
        if let Some(base) = diag_open_base {
            self.open_repo = Some(base);
            self.settings_open = false;
        }
        if let Some(id) = diag_delete {
            self.confirm_delete = Some(id);
            self.settings_open = false;
        }
        if let Some(id) = diag_reclone {
            // Delete first (with the usual confirmation), then the
            // Deleted handler re-clones into the same folder.
            self.pending_reclone = Some(id.clone());
            self.confirm_delete = Some(id);
            self.settings_open = false;
        }
        if export_click {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Экспорт разметки Labs Hub")
                .set_file_name("labshub-curation.json")
                .add_filter("JSON", &["json"])
                .save_file()
            {
                match serde_json::to_string_pretty(&self.cfg.export_curation())
                    .map_err(|e| e.to_string())
                    .and_then(|text| std::fs::write(&path, text).map_err(|e| e.to_string()))
                {
                    Ok(()) => self.toast("Разметка экспортирована"),
                    Err(e) => self.toast(format!("Не удалось записать файл разметки: {e}")),
                }
            }
            self.settings_open = true;
        }
        if import_click {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Импорт разметки Labs Hub")
                .add_filter("JSON", &["json"])
                .pick_file()
            {
                match std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<crate::config::Curation>(&text).ok())
                {
                    Some(c) => {
                        let (h, pi, s, n) = self.cfg.import_curation(c);
                        self.cfg.save();
                        // The open Settings draft holds a pre-import
                        // snapshot; refresh it so Save can't undo this.
                        self.draft = self.cfg.clone();
                        self.toast(format!(
                            "Импортировано: скрытых +{h}, закреплённых +{pi}, статусов {s}, заметок {n}"
                        ));
                    }
                    None => self.toast("Не удалось прочитать файл разметки"),
                }
            }
            self.settings_open = true;
        }
        if diag_click && !self.diag_busy {
            self.diag_busy = true;
            self.spawn(move |tx, ctx| {
                send(&tx, &ctx, Msg::DiagReady(crate::util::detect_tools()));
            });
        }
        if diag_copy_click {
            let mut out = format!(
                "Labs Hub {} · коммит {} · ветка {}\nОС: {} ({})\nПапка проектов: {}\n",
                env!("CARGO_PKG_VERSION"),
                crate::self_update::short(crate::self_update::current_commit()),
                crate::self_update::current_branch().unwrap_or("—"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                self.cfg.projects_dir,
            );
            out.push_str(&match (&self.cfg.token, &self.token_info) {
                (t, _) if t.is_empty() => "Токен GitHub: не задан\n".to_string(),
                (_, Some(info)) => format!("Токен GitHub: задан (аккаунт {})\n", info.login),
                _ => "Токен GitHub: задан\n".to_string(),
            });
            if let Some((rem, lim)) = self.api_rate {
                out.push_str(&format!("GitHub API: осталось {rem} из {lim} запросов\n"));
            }
            match &self.diag {
                Some(tools) => {
                    for tool in tools {
                        out.push_str(&format!(
                            "{}: {}\n",
                            tool.name,
                            tool.version.as_deref().unwrap_or("не найден в PATH")
                        ));
                    }
                }
                None => out.push_str("Окружение: не проверялось\n"),
            }
            let problems = self
                .projects
                .iter()
                .filter(|p| p.is_local() && (self.missing_on_github(p) || p.git_broken))
                .count();
            out.push_str(&format!("Проблемных копий: {problems}\n"));
            ctx.copy_text(out);
            self.toast("Отчёт скопирован в буфер обмена");
        }
        if clean_caches_click {
            self.clean_caches();
        }
        if cancel {
            self.settings_open = false;
        }
        if save {
            let old_dir = self.cfg.projects_dir.clone();
            let old_token = self.cfg.token.clone();
            self.cfg = self.draft.clone();
            self.cfg.save();
            self.persist_running();
            self.settings_open = false;
            let _ = std::fs::create_dir_all(self.cfg.projects_path());
            if old_dir != self.cfg.projects_dir {
                self.projects.retain(|p| p.path.is_none());
                self.branches.clear();
                self.start_scan();
            } else if old_token != self.cfg.token {
                self.start_sync();
            }
            self.toast("Настройки сохранены");
        }
    }

    fn delete_window(&mut self, ctx: &egui::Context) {
        let id = match &self.confirm_delete {
            Some(i) => i.clone(),
            None => return,
        };
        let name = self
            .project(&id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| id.clone());
        let mut confirm = false;
        let mut cancel = false;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        // Centered Area instead of egui::Window — see settings_window.
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("delete_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("confirm_delete"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(316.0);
                    ui.set_max_width(316.0);
                    ui.label(
                        RichText::new("Удалить локальную копию?")
                            .size(14.0)
                            .strong()
                            .color(C_TEXT),
                    );
                    ui.add_space(6.0);
                ui.label(format!("Папка «{name}» будет удалена с диска."));
                ui.label(
                    RichText::new(
                        "Репозиторий на GitHub не пострадает. Незакоммиченные изменения будут потеряны.",
                    )
                    .size(12.0)
                    .color(C_DIM),
                );
                ui.add_space(12.0);
                // The right-to-left row MUST sit inside a `horizontal`:
                // a bare with_layout on the vertical Ui of an Area
                // grabs the full available screen height and stretches
                // the whole dialog (buttons end up floating mid-screen).
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(RichText::new("  Удалить  ").color(C_RED))
                            .clicked()
                        {
                            confirm = true;
                        }
                        if ui.button("Отмена").clicked() {
                            cancel = true;
                        }
                    });
                });
                    ui.add_space(4.0);
                });
            });
        if confirm {
            self.confirm_delete = None;
            self.do_delete(&id);
        } else if cancel {
            self.confirm_delete = None;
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
                        .stroke(Stroke::new(1.0, C_BORDER_HOVER))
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
        if !self.started {
            self.started = true;
            // Paint the cloud gallery from the on-disk repo list
            // right away (and have «нет на GitHub» data offline);
            // the sync that follows revalidates it.
            if let Some(cache) = crate::github::load_repo_cache() {
                self.last_sync_private = Some(cache.repos.iter().filter(|r| r.private).count());
                self.github_names = Some(cache.repos.iter().map(|r| r.full_name.clone()).collect());
                self.merge_repos(cache.repos);
            }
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
                        .map_or(true, |f| *f + 3 < now)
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

// ---------------------------------------------------------------------------
// Card rendering
// ---------------------------------------------------------------------------

struct CardInfo<'a> {
    tex: Option<(egui::TextureId, Vec2)>,
    running: bool,
    url: Option<&'a str>,
    port: Option<u16>,
    /// Title override (repo base name in the gallery, branch name
    /// on the project page). Falls back to the project name.
    title: Option<&'a str>,
    /// Some(base) on gallery repo cards: a click enters the project
    /// page instead of running (a small ▶ button still runs directly).
    enter: Option<&'a str>,
    /// Installed local copies in this repo group (gallery badge).
    copies: usize,
    /// Preformatted newest-commit age ("3 дн.") when known.
    age: Option<&'a str>,
    /// Preformatted folder size ("1,2 ГБ") when measured.
    size: Option<&'a str>,
    /// This copy's branch was deleted on the remote.
    gone: bool,
    /// Repository pinned to the top of the gallery.
    pinned: bool,
    /// Commits the upstream has that this copy (group) lacks.
    behind: usize,
    /// Behind AND dirty: auto-update cannot fix it by itself.
    behind_dirty: bool,
    /// Id of the copy whose last run/install failed (this copy, or
    /// the first failed copy of the group): red «ошибка» chip, a
    /// click on it opens that copy's log.
    failed_id: Option<&'a str>,
    /// Repository hidden from the gallery (menu label flips).
    hidden: bool,
    /// Repository archived on GitHub (dimmed, «архив» in the sub-line).
    archived: bool,
    /// Dependencies stale after a lockfile moved («зависимости» pill;
    /// the next run reinstalls first).
    deps_stale: bool,
    /// Context-menu comparison item label (local git copies only).
    compare_label: Option<&'a str>,
    /// User triage status key of this repository ("work"/"done"/"dead").
    status: Option<&'a str>,
    /// Repositories in this name family, this one included.
    family: usize,
    /// A local copy of this group has no matching GitHub repo.
    missing_gh: bool,
    /// Cell width in points (fluid in the gallery grid).
    cell_w: f32,
    /// Cell height in points (the gallery adapts it to the width).
    cell_h: f32,
    time: f64,
}

/// Card for a branch that has no local copy yet (project page).
/// No preview — just the branch name; a click creates the copy
/// (worktree) and runs it via the usual OpenBranch flow.
fn ghost_branch_card(
    ui: &mut egui::Ui,
    anchor_id: &str,
    branch: &str,
    cloud: bool,
    run_after: bool,
    actions: &mut Vec<Action>,
) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(CARD_W, CARD_H), Sense::click());
    let hovered = resp.hovered();
    let painter = ui.painter();

    painter.rect_filled(rect, Rounding::ZERO, C_CARD);
    let prev = Rect::from_min_size(
        rect.min + Vec2::new(1.0, 1.0),
        Vec2::new(CARD_W - 2.0, PREVIEW_H),
    );
    painter.text(
        prev.center(),
        Align2::CENTER_CENTER,
        if hovered {
            if cloud {
                "Скачать ветку"
            } else if run_after {
                "Установить и запустить"
            } else {
                "Установить копию"
            }
        } else {
            "не установлена"
        },
        FontId::proportional(12.5),
        if hovered { C_TEXT } else { C_DIM },
    );
    painter.line_segment(
        [
            Pos2::new(rect.left() + 1.0, prev.bottom()),
            Pos2::new(rect.right() - 1.0, prev.bottom()),
        ],
        Stroke::new(1.0, C_BORDER),
    );
    let border = if hovered { C_BORDER_HOVER } else { C_BORDER };
    painter.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0, border));

    let name_font = FontId::proportional(14.5);
    let name = fit(painter, branch, &name_font, CARD_W - 40.0);
    painter.text(
        Pos2::new(rect.left() + 12.0, prev.bottom() + 10.0),
        Align2::LEFT_TOP,
        name.as_str(),
        name_font,
        C_DIM,
    );
    painter.text(
        Pos2::new(rect.left() + 26.0, prev.bottom() + 34.0),
        Align2::LEFT_TOP,
        if cloud {
            "ветка на GitHub · репозиторий не скачан"
        } else {
            "ветка · нет локальной копии"
        },
        FontId::proportional(11.5),
        C_DIM,
    );

    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        if cloud {
            actions.push(Action::CloneBranch(
                anchor_id.to_string(),
                branch.to_string(),
            ));
        } else {
            actions.push(Action::OpenBranch(
                anchor_id.to_string(),
                branch.to_string(),
            ));
        }
    }
}

/// Repository a card belongs to: variants group under their base
/// folder, everything else under its own folder / repo name.
fn base_of_project(p: &Project) -> String {
    if let Some(v) = &p.variant_of {
        return v.clone();
    }
    p.folder_name().unwrap_or_else(|| p.id.clone())
}

/// Pre-computed display data for one compact gallery row.
struct RowInfo<'a> {
    base: &'a str,
    running: bool,
    url: Option<&'a str>,
    port: Option<u16>,
    behind: usize,
    behind_dirty: bool,
    failed: bool,
    deps_stale: bool,
    status: Option<&'a str>,
    pinned: bool,
    hidden: bool,
    archived: bool,
    copies: usize,
    family: usize,
    missing_gh: bool,
    age: Option<&'a str>,
    size: Option<&'a str>,
}

fn row_paint(ui: &mut egui::Ui, p: &Project, info: RowInfo, actions: &mut Vec<Action>) {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new((ui.available_width() - 14.0).max(160.0), 34.0),
        Sense::click(),
    );
    let hovered = resp.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, Rounding::ZERO, C_CARD_HOVER);
    }
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0, C_BORDER),
    );
    let mid_y = rect.center().y;
    // Run/stop quick zone on the right (local copies only).
    let zone = Rect::from_min_size(
        Pos2::new(rect.right() - 38.0, rect.top() + 4.0),
        Vec2::splat(26.0),
    );
    let show_zone = info.running || p.is_local();
    if show_zone {
        painter.rect_filled(
            zone,
            Rounding::same(5.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        );
        painter.text(
            zone.center(),
            Align2::CENTER_CENTER,
            if info.running { "■" } else { "▶" },
            FontId::proportional(11.0),
            C_TEXT,
        );
    }
    let limit = if show_zone {
        zone.left() - 8.0
    } else {
        rect.right() - 10.0
    };
    let mut x = rect.left() + 10.0;
    if info.pinned {
        painter.circle_filled(Pos2::new(x + 3.0, mid_y), 3.2, C_AMBER);
        x += 12.0;
    }
    if let Some(key) = info.status {
        painter.circle_filled(Pos2::new(x + 3.0, mid_y), 3.4, status_color(key));
        x += 12.0;
    }
    let dim_font = FontId::proportional(11.5);
    let seg = |x: &mut f32, text: &str, color: Color32, font: &FontId| {
        let g = painter.layout_no_wrap(text.to_string(), font.clone(), color);
        let w = g.size().x;
        if *x + w <= limit {
            let y = mid_y - g.size().y / 2.0;
            painter.galley(Pos2::new(*x, y), g, color);
            *x += w + 10.0;
        }
    };
    let name_font = FontId::proportional(13.0);
    let name_color = if !p.is_local() || info.archived || info.status == Some("dead") {
        C_DIM
    } else {
        C_TEXT
    };
    let name = fit(
        painter,
        info.base,
        &name_font,
        (limit - x - 150.0).max(80.0),
    );
    seg(&mut x, &name, name_color, &name_font);
    seg(&mut x, &p.display_language(), C_DIM, &dim_font);
    if info.running {
        let where_ = match (info.url, info.port) {
            (Some(u), _) => u
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .to_string(),
            (_, Some(port)) => format!(":{port}"),
            _ => "запуск…".to_string(),
        };
        seg(&mut x, &where_, C_GREEN, &dim_font);
    }
    if info.behind > 0 {
        let c = if info.behind_dirty { C_AMBER } else { C_BLUE };
        seg(&mut x, &format!("↓{}", info.behind), c, &dim_font);
    }
    if info.failed {
        seg(&mut x, "ошибка", C_RED, &dim_font);
    }
    if info.deps_stale {
        seg(&mut x, "зависимости", C_AMBER, &dim_font);
    }
    if let Some(b) = &p.branch {
        seg(&mut x, b, C_DIM, &dim_font);
    }
    if info.copies > 1 {
        seg(&mut x, &format!("копий: {}", info.copies), C_DIM, &dim_font);
    }
    if info.family > 1 {
        seg(
            &mut x,
            &format!("версий: {}", info.family),
            C_DIM,
            &dim_font,
        );
    }
    if let Some(s) = info.size {
        seg(&mut x, s, C_DIM, &dim_font);
    }
    if let Some(a) = info.age {
        seg(&mut x, a, C_DIM, &dim_font);
    }
    if info.archived {
        seg(&mut x, "архив", C_DIM, &dim_font);
    }
    if let Some(key) = info.status {
        seg(&mut x, status_label(key), status_color(key), &dim_font);
    }
    if info.missing_gh {
        seg(&mut x, "нет на GitHub", C_AMBER, &dim_font);
    }

    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        let in_zone = show_zone
            && resp
                .interact_pointer_pos()
                .is_some_and(|pt| zone.contains(pt));
        if in_zone {
            actions.push(if info.running {
                Action::Stop(p.id.clone())
            } else {
                Action::Run(p.id.clone())
            });
        } else {
            actions.push(Action::EnterProject(info.base.to_string()));
        }
    }
    resp.context_menu(|ui| {
        ui.set_min_width(200.0);
        let id = p.id.clone();
        if ui.button("Открыть проект").clicked() {
            actions.push(Action::EnterProject(info.base.to_string()));
            ui.close_menu();
        }
        if info.running {
            if ui.button("Остановить").clicked() {
                actions.push(Action::Stop(id.clone()));
                ui.close_menu();
            }
            if info.url.is_some() && ui.button("Открыть в браузере").clicked() {
                actions.push(Action::OpenBrowser(id.clone()));
                ui.close_menu();
            }
        } else if p.is_local() && ui.button("Запустить").clicked() {
            actions.push(Action::Run(id.clone()));
            ui.close_menu();
        }
        ui.separator();
        let pin_label = if info.pinned {
            "Открепить"
        } else {
            "Закрепить в начале галереи"
        };
        if ui.button(pin_label).clicked() {
            actions.push(Action::TogglePin(info.base.to_string()));
            ui.close_menu();
        }
        let hide_label = if info.hidden {
            "Показать в галерее"
        } else {
            "Скрыть из галереи"
        };
        if ui.button(hide_label).clicked() {
            actions.push(Action::ToggleHide(info.base.to_string()));
            ui.close_menu();
        }
        if ui.button("Заметка…").clicked() {
            actions.push(Action::EditNote(info.base.to_string()));
            ui.close_menu();
        }
        if ui.button("README").clicked() {
            actions.push(Action::ShowReadme(id.clone()));
            ui.close_menu();
        }
        ui.menu_button("Статус", |ui| {
            for (key, label) in [
                ("work", "В работе"),
                ("done", "Готово"),
                ("dead", "Брошено"),
            ] {
                if ui
                    .selectable_label(info.status == Some(key), label)
                    .clicked()
                {
                    actions.push(Action::SetStatus(info.base.to_string(), key));
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui
                .selectable_label(info.status.is_none(), "Без статуса")
                .clicked()
            {
                actions.push(Action::SetStatus(info.base.to_string(), ""));
                ui.close_menu();
            }
        });
        if p.is_local() {
            ui.separator();
            if ui.button("Показать логи").clicked() {
                actions.push(Action::ToggleLogs(id.clone()));
                ui.close_menu();
            }
        }
    });
}

/// Card menu shared by the right-click context menu and the
/// cell's «…» button.
fn card_menu(ui: &mut egui::Ui, p: &Project, info: &CardInfo, actions: &mut Vec<Action>) {
    ui.set_min_width(200.0);
    let id = p.id.clone();
    if info.running {
        if ui.button("Открыть в браузере").clicked() {
            actions.push(Action::OpenBrowser(id.clone()));
            ui.close_menu();
        }
        if let Some(u) = info.url {
            if ui.button("Копировать URL").clicked() {
                ui.ctx().copy_text(u.to_string());
                ui.close_menu();
            }
        }
        if ui.button("Перезапустить").clicked() {
            actions.push(Action::Restart(id.clone()));
            ui.close_menu();
        }
        if ui.button("Остановить").clicked() {
            actions.push(Action::Stop(id.clone()));
            ui.close_menu();
        }
    } else if p.is_local() {
        if ui.button("Запустить").clicked() {
            actions.push(Action::Run(id.clone()));
            ui.close_menu();
        }
    } else if ui.button("Скачать (клонировать)").clicked() {
        actions.push(Action::Clone(id.clone()));
        ui.close_menu();
    }
    ui.separator();
    let pin_label = if info.pinned {
        "Открепить"
    } else {
        "Закрепить в начале галереи"
    };
    if ui.button(pin_label).clicked() {
        actions.push(Action::TogglePin(base_of_project(p)));
        ui.close_menu();
    }
    let hide_label = if info.hidden {
        "Показать в галерее"
    } else {
        "Скрыть из галереи"
    };
    if ui.button(hide_label).clicked() {
        actions.push(Action::ToggleHide(base_of_project(p)));
        ui.close_menu();
    }
    if info.family > 1 {
        if ui.button("Скрыть другие версии").clicked() {
            actions.push(Action::HideFamilySiblings(base_of_project(p)));
            ui.close_menu();
        }
    }
    if ui.button("Заметка…").clicked() {
        actions.push(Action::EditNote(base_of_project(p)));
        ui.close_menu();
    }
    if ui.button("README").clicked() {
        actions.push(Action::ShowReadme(id.clone()));
        ui.close_menu();
    }
    if p.is_local() && p.hub.commands.iter().any(|c| !c.run.trim().is_empty()) {
        ui.menu_button("Команды", |ui| {
            for (i, c) in p.hub.commands.iter().enumerate() {
                if c.run.trim().is_empty() {
                    continue;
                }
                let label = if c.name.trim().is_empty() {
                    c.run.as_str()
                } else {
                    c.name.as_str()
                };
                if ui.button(label).clicked() {
                    actions.push(Action::RunExtra(id.clone(), i));
                    ui.close_menu();
                }
            }
        });
    }
    ui.menu_button("Статус", |ui| {
        let base = base_of_project(p);
        for (key, label) in [
            ("work", "В работе"),
            ("done", "Готово"),
            ("dead", "Брошено"),
        ] {
            if ui
                .selectable_label(info.status == Some(key), label)
                .clicked()
            {
                actions.push(Action::SetStatus(base.clone(), key));
                ui.close_menu();
            }
        }
        ui.separator();
        if ui
            .selectable_label(info.status.is_none(), "Без статуса")
            .clicked()
        {
            actions.push(Action::SetStatus(base.clone(), ""));
            ui.close_menu();
        }
    });

    if p.is_local() {
        ui.separator();
        if ui.button("Показать логи").clicked() {
            actions.push(Action::ToggleLogs(id.clone()));
            ui.close_menu();
        }
        if let Some(label) = info.compare_label {
            if ui.button(label).clicked() {
                actions.push(Action::ComparePick(id.clone()));
                ui.close_menu();
            }
        }
        if p.is_git && ui.button("Обновить (git pull)").clicked() {
            actions.push(Action::Pull(id.clone()));
            ui.close_menu();
        }
        if ui.button("Установить зависимости").clicked() {
            actions.push(Action::Install(id.clone()));
            ui.close_menu();
        }
        if ui
            .button("Очистить артефакты (node_modules, target…)")
            .clicked()
        {
            actions.push(Action::CleanArtifacts(id.clone()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Открыть папку").clicked() {
            actions.push(Action::OpenFolder(id.clone()));
            ui.close_menu();
        }
        if ui.button("Открыть в VS Code").clicked() {
            actions.push(Action::OpenEditor(id.clone()));
            ui.close_menu();
        }
        if ui.button("Обновить превью").clicked() {
            actions.push(Action::RefreshPreview(id.clone()));
            ui.close_menu();
        }
    }
    if p.repo.is_some() && ui.button("Открыть на GitHub").clicked() {
        actions.push(Action::OpenGitHub(id.clone()));
        ui.close_menu();
    }
    if p.is_local() {
        ui.separator();
        if ui
            .button(RichText::new("Удалить локальную копию").color(C_RED))
            .clicked()
        {
            actions.push(Action::AskDelete(id.clone()));
            ui.close_menu();
        }
    }
}

fn card_paint(ui: &mut egui::Ui, p: &Project, info: CardInfo, actions: &mut Vec<Action>) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(info.cell_w, info.cell_h), Sense::click());
    let hovered = resp.hovered();
    let hover_pos = resp.hover_pos();
    let painter = ui.painter();
    let is_cloud = !p.is_local();

    // Cell: near-black fill, hairline frame (edge-to-edge grid).
    painter.rect_filled(
        rect,
        Rounding::ZERO,
        if hovered { C_CARD_HOVER } else { C_CARD },
    );
    painter.rect_stroke(
        rect,
        Rounding::ZERO,
        Stroke::new(1.0, if hovered { C_BORDER_HOVER } else { C_BORDER }),
    );

    let pad = 13.0;
    let left = rect.left() + pad;
    let right = rect.right() - pad;
    let lang = p.display_language();

    // Top micro row: stack in mono (language color), GITHUB ↗ link.
    let micro = FontId::monospace(9.5);
    painter.text(
        Pos2::new(left, rect.top() + 10.0),
        Align2::LEFT_TOP,
        lang.to_uppercase(),
        micro.clone(),
        lang_color(&lang, p.kind),
    );
    let gh_zone: Option<Rect> = if p.repo_full_name.is_some() {
        let g = painter.layout_no_wrap("GITHUB ↗".to_string(), micro.clone(), C_DIM);
        let w = g.size().x;
        let zone = Rect::from_min_size(
            Pos2::new(right - w - 4.0, rect.top() + 6.0),
            Vec2::new(w + 8.0, 16.0),
        );
        let col = if hover_pos.is_some_and(|pt| zone.contains(pt)) {
            C_TEXT
        } else {
            C_DIM
        };
        painter.galley(Pos2::new(right - w, rect.top() + 9.0), g, col);
        Some(zone)
    } else {
        None
    };

    // Preview band: full-width cover-cropped screenshot, or a
    // monogram panel in the project palette color. Its height is
    // whatever the cell leaves above the fixed text block (180).
    let band_h = (rect.height() - 180.0).max(40.0);
    let band = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 26.0),
        Pos2::new(rect.right() - 1.0, rect.top() + 26.0 + band_h),
    );
    match info.tex {
        Some((tid, tsize)) => {
            let uv = cover_uv(tsize, band.size());
            let tint = if is_cloud {
                Color32::from_gray(140)
            } else {
                Color32::WHITE
            };
            painter.image(tid, band, uv, tint);
        }
        None => {
            painter.rect_filled(band, Rounding::ZERO, palette_color(&p.name));
            painter.text(
                band.center(),
                Align2::CENTER_CENTER,
                initials(&p.name).as_str(),
                FontId::proportional((band_h * 0.33).clamp(26.0, 58.0)),
                Color32::from_rgba_unmultiplied(255, 255, 255, 80),
            );
        }
    }
    painter.line_segment(
        [
            Pos2::new(rect.left(), band.bottom()),
            Pos2::new(rect.right(), band.bottom()),
        ],
        Stroke::new(1.0, C_BORDER),
    );

    // Name (run state at the right), meta sub-line under it.
    let (dot, status_text, state_color) = status_of(p, &info);
    let name_y = band.bottom() + 9.0;
    let mut name_x = left;
    if info.pinned {
        painter.circle_filled(Pos2::new(name_x + 3.0, name_y + 7.0), 3.2, C_AMBER);
        name_x += 11.0;
    }
    let name_font = FontId::proportional(15.0);
    let name = fit(
        painter,
        info.title.unwrap_or(&p.name),
        &name_font,
        (right - name_x - 64.0).max(40.0),
    );
    painter.text(
        Pos2::new(name_x, name_y),
        Align2::LEFT_TOP,
        name.as_str(),
        name_font.clone(),
        if is_cloud || info.archived || info.status == Some("dead") {
            C_DIM
        } else {
            C_TEXT
        },
    );
    if let Some(key) = info.status {
        let w = painter
            .layout_no_wrap(name.clone(), name_font, C_TEXT)
            .size()
            .x;
        painter.circle_filled(
            Pos2::new(name_x + w + 8.0, name_y + 7.0),
            3.4,
            status_color(key),
        );
    }
    if !status_text.is_empty() {
        painter.text(
            Pos2::new(right - 14.0, name_y + 2.0),
            Align2::RIGHT_TOP,
            status_text.as_str(),
            FontId::proportional(10.5),
            state_color,
        );
    }
    painter.circle_filled(Pos2::new(right - 4.0, name_y + 7.0), 3.6, dot);

    let mut parts: Vec<String> = Vec::new();
    if let Some(b) = &p.branch {
        parts.push(b.clone());
    }
    if let Some(s) = info.size {
        parts.push(s.to_string());
    }
    if p.variant_of.is_some() {
        parts.push("вариант".to_string());
    }
    if p.dirty {
        parts.push("изменён".to_string());
    }
    if info.copies > 1 {
        parts.push(format!("копий: {}", info.copies));
    }
    if info.family > 1 {
        parts.push(format!("версий: {}", info.family));
    }
    if info.missing_gh {
        parts.push("нет на GitHub".to_string());
    }
    if info.gone {
        parts.push("ветка удалена".to_string());
    }
    if info.archived {
        parts.push("архив".to_string());
    }
    if !parts.is_empty() {
        let sub_font = FontId::proportional(11.0);
        let sub = fit(painter, &parts.join("  ·  "), &sub_font, right - name_x);
        painter.text(
            Pos2::new(name_x, name_y + 23.0),
            Align2::LEFT_TOP,
            sub.as_str(),
            sub_font,
            C_DIM,
        );
    }

    let desc_y = if parts.is_empty() {
        name_y + 23.0
    } else {
        name_y + 42.0
    };
    // One-line description (full text stays in the hover tooltip).
    if let Some(d) = p
        .description
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        let dfont = FontId::proportional(11.5);
        let d = fit(painter, d, &dfont, rect.width() - 2.0 * pad);
        painter.text(
            Pos2::new(left, desc_y),
            Align2::LEFT_TOP,
            d.as_str(),
            dfont,
            Color32::from_rgb(176, 177, 183),
        );
    }

    // Chips row: updates / failure / stale deps / triage status.
    // Chips + date are pinned to the bottom (above the buttons)
    // so cells without a description don't get a void in between,
    // and dates align across a row.
    let btn_y = rect.bottom() - pad - 28.0;
    let has_chips = info.behind > 0
        || (info.failed_id.is_some() && !info.running)
        || info.deps_stale
        || info.status.is_some()
        || info.running;
    let mut by = btn_y - 8.0;
    let date_y = info.age.map(|_| {
        by -= 13.0;
        by
    });
    let cy = if has_chips { by - 23.0 } else { by };
    let mut cx = left;
    let chip = |cx: &mut f32, text: &str, color: Color32| -> Option<Rect> {
        let g = painter.layout_no_wrap(text.to_string(), FontId::monospace(9.5), color);
        let size = Vec2::new(g.size().x + 12.0, 17.0);
        if *cx + size.x > right {
            return None;
        }
        let r = Rect::from_min_size(Pos2::new(*cx, cy), size);
        painter.rect_stroke(r, Rounding::same(2.0), Stroke::new(1.0, color));
        painter.galley(Pos2::new(*cx + 6.0, cy + 3.0), g, color);
        *cx += size.x + 6.0;
        Some(r)
    };
    let badge_rect = if info.behind > 0 {
        let c = if info.behind_dirty { C_AMBER } else { C_BLUE };
        chip(&mut cx, &format!("↓ {}", info.behind), c)
    } else {
        None
    };
    let fail_rect = if info.failed_id.is_some() && !info.running {
        chip(&mut cx, "ОШИБКА", C_RED)
    } else {
        None
    };
    if info.deps_stale {
        chip(&mut cx, "ЗАВИСИМОСТИ", C_AMBER);
    }
    if let Some(key) = info.status {
        chip(
            &mut cx,
            &status_label(key).to_uppercase(),
            status_color(key),
        );
    }
    if info.running {
        let where_ = match (info.url, info.port) {
            (Some(u), _) => u
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .to_string(),
            (_, Some(port)) => format!(":{port}"),
            _ => "ЗАПУСК…".to_string(),
        };
        let g = painter.layout_no_wrap(where_, FontId::monospace(10.0), C_GREEN);
        if cx + g.size().x <= right {
            painter.galley(Pos2::new(cx, cy + 2.0), g, C_GREEN);
        }
    }

    // Updated date.
    if let (Some(date), Some(y)) = (info.age, date_y) {
        painter.text(
            Pos2::new(left, y),
            Align2::LEFT_TOP,
            format!("Обновлено: {date}"),
            FontId::proportional(10.5),
            C_DIM,
        );
    }

    // Bottom actions: ОТКРЫТЬ (wide) + ▶/■ quick zone + «…» menu.
    let menu_zone = Rect::from_min_size(Pos2::new(right - 30.0, btn_y), Vec2::new(30.0, 28.0));
    let show_run =
        info.running || (p.is_local() && matches!(p.state, State::Idle | State::Error(_)));
    let run_zone = Rect::from_min_size(
        Pos2::new(menu_zone.left() - 36.0, btn_y),
        Vec2::new(30.0, 28.0),
    );
    let open_right = if show_run {
        run_zone.left() - 6.0
    } else {
        menu_zone.left() - 6.0
    };
    let open_zone = Rect::from_min_max(Pos2::new(left, btn_y), Pos2::new(open_right, btn_y + 28.0));
    let zone_btn = |zone: Rect, label: &str| {
        let hov = hover_pos.is_some_and(|pt| zone.contains(pt));
        if hov {
            painter.rect_filled(zone, Rounding::same(2.0), Color32::from_rgb(30, 30, 34));
        }
        painter.rect_stroke(
            zone,
            Rounding::same(2.0),
            Stroke::new(1.0, if hov { C_BORDER_HOVER } else { C_BORDER }),
        );
        painter.text(
            zone.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(10.0),
            if hov { C_TEXT } else { C_DIM },
        );
    };
    zone_btn(open_zone, "ОТКРЫТЬ");
    if show_run {
        zone_btn(run_zone, if info.running { "■" } else { "▶" });
    }

    // Busy dim over the whole cell.
    if let State::Busy(label) = &p.state {
        painter.rect_filled(
            rect,
            Rounding::ZERO,
            Color32::from_rgba_unmultiplied(8, 8, 10, 196),
        );
        let dots = ".".repeat(1 + ((info.time * 2.0) as usize % 3));
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            format!("{label}{dots}"),
            FontId::monospace(11.0),
            C_AMBER,
        );
    }

    // «…» — a real menu button widget inside its zone.
    let mut menu_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(menu_zone)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    menu_ui.spacing_mut().button_padding = Vec2::new(7.0, 4.0);
    menu_ui.menu_button("…", |ui| card_menu(ui, p, &info, actions));

    // Interaction (zones; the «…» widget handles its own clicks).
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let resp = match &p.description {
        Some(d) if !d.trim().is_empty() => resp.on_hover_text(d.as_str()),
        _ => resp,
    };
    if resp.clicked() {
        let pos = resp.interact_pointer_pos();
        let in_zone = |z: Rect| pos.is_some_and(|pt| z.contains(pt));
        if in_zone(menu_zone) {
            // handled by the MenuButton widget above
        } else if gh_zone.is_some_and(|z| in_zone(z)) {
            actions.push(Action::OpenGitHub(p.id.clone()));
        } else if badge_rect.is_some_and(|z| in_zone(z))
            && !matches!(p.state, State::Busy(_))
            && (info.enter.is_some() || !info.running)
        {
            if let Some(base) = info.enter {
                actions.push(Action::PullGroup(base.to_string()));
            } else {
                actions.push(Action::Pull(p.id.clone()));
            }
        } else if fail_rect.is_some_and(|z| in_zone(z)) {
            if let Some(fid) = info.failed_id {
                actions.push(Action::ToggleLogs(fid.to_string()));
            }
        } else if show_run && in_zone(run_zone) {
            actions.push(if info.running {
                Action::Stop(p.id.clone())
            } else {
                Action::Run(p.id.clone())
            });
        } else if let Some(base) = info.enter {
            actions.push(Action::EnterProject(base.to_string()));
        } else {
            actions.push(Action::CardClicked(p.id.clone()));
        }
    }
    resp.context_menu(|ui| card_menu(ui, p, &info, actions));
}

/// Dialog width that also fits small windows.
fn dialog_w(ctx: &egui::Context, want: f32) -> f32 {
    want.min((ctx.screen_rect().width() - 24.0).max(280.0))
}

/// Scroll-area height inside dialogs, clamped to the window height.
fn dialog_scroll_h(ctx: &egui::Context, want: f32) -> f32 {
    want.min((ctx.screen_rect().height() - 190.0).max(150.0))
}

/// User triage status of a repository (cfg key → UI label/color).
fn status_label(key: &str) -> &'static str {
    match key {
        "work" => "В работе",
        "done" => "Готово",
        "dead" => "Брошено",
        _ => "",
    }
}

fn status_color(key: &str) -> Color32 {
    match key {
        "work" => C_BLUE,
        "done" => C_GREEN,
        _ => Color32::from_rgb(150, 96, 84),
    }
}

fn status_of(p: &Project, info: &CardInfo) -> (Color32, String, Color32) {
    if info.running {
        return match (&info.url, info.port) {
            (Some(_), Some(port)) => (C_GREEN, format!(":{port}"), C_GREEN),
            _ => (C_AMBER, "ЗАПУСК".to_string(), C_AMBER),
        };
    }
    if info.failed_id.is_some() && !matches!(p.state, State::Busy(_)) {
        return (C_RED, "ОШИБКА".to_string(), C_RED);
    }
    match &p.state {
        State::Busy(label) => (C_AMBER, label.to_uppercase(), C_AMBER),
        State::Error(_) => (C_RED, "ОШИБКА".to_string(), C_RED),
        State::Idle => {
            if p.is_local() {
                (Color32::from_rgb(84, 88, 100), String::new(), C_DIM)
            } else {
                (Color32::from_rgb(58, 60, 68), "ОБЛАКО".to_string(), C_DIM)
            }
        }
    }
}

fn initials(name: &str) -> String {
    let mut parts: Vec<char> = Vec::new();
    for word in name.split(|c: char| !c.is_alphanumeric()) {
        if let Some(c) = word.chars().next() {
            parts.push(c.to_uppercase().next().unwrap_or(c));
        }
        if parts.len() >= 2 {
            break;
        }
    }
    if parts.is_empty() {
        return "?".to_string();
    }
    parts.into_iter().collect()
}

fn palette_color(name: &str) -> Color32 {
    const PAL: [(u8, u8, u8); 8] = [
        (33, 43, 58),
        (46, 38, 58),
        (34, 52, 44),
        (56, 45, 33),
        (52, 36, 44),
        (32, 50, 56),
        (44, 44, 54),
        (58, 40, 36),
    ];
    let mut h: u32 = 5381;
    for b in name.bytes() {
        h = h.wrapping_mul(33).wrapping_add(b as u32);
    }
    let (r, g, b) = PAL[(h as usize) % PAL.len()];
    Color32::from_rgb(r, g, b)
}

fn lang_color(lang: &str, kind: Kind) -> Color32 {
    match lang {
        "JavaScript" => Color32::from_rgb(241, 224, 90),
        "TypeScript" => Color32::from_rgb(49, 120, 198),
        "HTML" | "HTML / JS" => Color32::from_rgb(227, 76, 38),
        "CSS" => Color32::from_rgb(86, 61, 124),
        "Python" => Color32::from_rgb(53, 114, 165),
        "Rust" => Color32::from_rgb(222, 165, 132),
        "Go" => Color32::from_rgb(0, 173, 216),
        "Node.js" => Color32::from_rgb(95, 160, 78),
        "Vue" => Color32::from_rgb(65, 184, 131),
        "Svelte" => Color32::from_rgb(255, 62, 0),
        _ => match kind {
            Kind::Node => Color32::from_rgb(95, 160, 78),
            Kind::Deno => Color32::from_rgb(160, 160, 160),
            Kind::Bun => Color32::from_rgb(242, 201, 160),
            Kind::Static => Color32::from_rgb(227, 76, 38),
            Kind::Python => Color32::from_rgb(53, 114, 165),
            Kind::Php => Color32::from_rgb(119, 123, 180),
            Kind::Ruby => Color32::from_rgb(204, 52, 45),
            Kind::Rust => Color32::from_rgb(222, 165, 132),
            Kind::Go => Color32::from_rgb(0, 173, 216),
            Kind::DotNet => Color32::from_rgb(147, 112, 219),
            _ => Color32::from_rgb(130, 135, 145),
        },
    }
}

/// Crop-to-fill UVs. Vertically anchored to the TOP so screenshots
/// show the page header instead of the middle.
fn cover_uv(tex: Vec2, target: Vec2) -> Rect {
    if tex.x <= 0.0 || tex.y <= 0.0 || target.y <= 0.0 {
        return Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    }
    let ta = tex.x / tex.y;
    let ra = target.x / target.y;
    if ta > ra {
        let w = ra / ta;
        let x0 = (1.0 - w) / 2.0;
        Rect::from_min_max(Pos2::new(x0, 0.0), Pos2::new(x0 + w, 1.0))
    } else {
        let h = ta / ra;
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, h))
    }
}

fn fit(painter: &egui::Painter, text: &str, font: &FontId, max_w: f32) -> String {
    let g = painter.layout_no_wrap(text.to_string(), font.clone(), C_TEXT);
    if g.size().x <= max_w {
        return text.to_string();
    }
    let mut s = text.to_string();
    while !s.is_empty() {
        s.pop();
        let cand = format!("{s}…");
        let g = painter.layout_no_wrap(cand.clone(), font.clone(), C_TEXT);
        if g.size().x <= max_w {
            return cand;
        }
    }
    "…".to_string()
}

// ---------------------------------------------------------------------------
// Misc free helpers
// ---------------------------------------------------------------------------

fn attach_repo(mut p: Project, repo: &RepoInfo) -> Project {
    if let Some(ts) = repo
        .pushed_at
        .as_deref()
        .and_then(crate::util::parse_github_time)
    {
        p.last_commit_ts = Some(p.last_commit_ts.map_or(ts, |old| old.max(ts)));
    }
    p.repo = Some(repo.clone());
    p.repo_full_name = Some(repo.full_name.clone());
    p.language = repo.language.clone();
    p.description = repo.description.clone();
    p
}

fn filter_match(filter: &str, name: &str) -> bool {
    let f = filter.trim().to_lowercase();
    f.is_empty() || name.to_lowercase().contains(&f)
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").chars().take(160).collect()
}

fn remove_dir(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) => {
            // node_modules on Windows often defeats remove_dir_all
            // (deep paths); `rd /s /q` handles it.
            #[cfg(windows)]
            {
                let mut c = std::process::Command::new("cmd");
                c.args(["/C", "rd", "/s", "/q"]).arg(path);
                crate::util::no_window(&mut c);
                let st = c.status();
                if let Ok(s) = st {
                    if s.success() && !path.exists() {
                        return Ok(());
                    }
                }
            }
            Err(e.to_string())
        }
    }
}

fn load_texture(ctx: &egui::Context, id: &str, path: &Path) -> Option<TextureHandle> {
    let img = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let img = img.thumbnail(640, 400).to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let ci = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(format!("preview-{id}"), ci, egui::TextureOptions::LINEAR))
}

fn send(tx: &Sender<Msg>, ctx: &egui::Context, m: Msg) {
    let _ = tx.send(m);
    ctx.request_repaint();
}

fn setup_style(ctx: &egui::Context) {
    // ArtCraft-inspired theme: near-black, hairlines, square corners.
    let mut v = egui::Visuals::dark();
    v.panel_fill = C_BG;
    v.window_fill = Color32::from_rgb(15, 15, 17);
    v.extreme_bg_color = Color32::from_rgb(8, 8, 9);
    v.faint_bg_color = Color32::from_rgb(20, 20, 23);
    v.code_bg_color = Color32::from_rgb(20, 20, 23);
    v.hyperlink_color = C_BLUE;
    v.selection.bg_fill = Color32::from_rgb(38, 58, 96);
    v.selection.stroke = Stroke::new(1.0, C_TEXT);
    let r = Rounding::same(2.0);
    v.widgets.noninteractive.rounding = r;
    v.widgets.inactive.rounding = r;
    v.widgets.hovered.rounding = r;
    v.widgets.active.rounding = r;
    v.widgets.open.rounding = r;
    v.widgets.noninteractive.bg_fill = Color32::from_rgb(15, 15, 17);
    v.widgets.noninteractive.weak_bg_fill = Color32::from_rgb(15, 15, 17);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, C_BORDER);
    v.widgets.inactive.bg_fill = Color32::from_rgb(18, 18, 20);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(18, 18, 20);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, C_BORDER);
    v.widgets.hovered.bg_fill = Color32::from_rgb(31, 31, 35);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(31, 31, 35);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, C_BORDER_HOVER);
    v.widgets.active.bg_fill = Color32::from_rgb(40, 40, 45);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(40, 40, 45);
    v.widgets.active.bg_stroke = Stroke::new(1.0, C_BORDER_HOVER);
    v.widgets.open.bg_fill = Color32::from_rgb(31, 31, 35);
    v.widgets.open.weak_bg_fill = Color32::from_rgb(31, 31, 35);
    v.widgets.open.bg_stroke = Stroke::new(1.0, C_BORDER_HOVER);
    v.window_rounding = Rounding::same(3.0);
    v.menu_rounding = Rounding::same(3.0);
    v.window_stroke = Stroke::new(1.0, C_BORDER);
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    style
        .text_styles
        .insert(egui::TextStyle::Body, FontId::proportional(14.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, FontId::proportional(13.5));
    style
        .text_styles
        .insert(egui::TextStyle::Small, FontId::proportional(12.0));
    style
        .text_styles
        .insert(egui::TextStyle::Monospace, FontId::monospace(12.5));
    style
        .text_styles
        .insert(egui::TextStyle::Heading, FontId::proportional(18.0));
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.menu_margin = egui::Margin::same(6 as _);
    ctx.set_style(style);
}
