/// The per-frame render/event loop, extracted from `App::update` so the
/// eframe trait impl stays a thin dispatcher and the drawing code has its
/// own module.
use super::{Action, App};
use crate::logic::base_of_project;
use crate::project::State;
use std::path::PathBuf;
use std::time::{Duration, Instant};

impl App {
    pub(crate) fn draw(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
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
}
