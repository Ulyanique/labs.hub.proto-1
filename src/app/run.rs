//! Running projects: installs, servers, extra hub.json commands.

use super::*;

impl App {
    pub(crate) fn do_run(&mut self, id: &str, open_browser: bool) {
        if self.running.contains_key(id) {
            return;
        }
        if matches!(self.project(id).map(|p| &p.state), Some(State::Busy(_))) {
            return;
        }
        let snap = self.project(id).map(|p| {
            // Local override port beats hub.json's (machine-local fix).
            let port = self
                .cfg
                .overrides
                .get(&base_of_project(p))
                .and_then(|o| o.port)
                .or(p.hub.port);
            (p.path.clone(), port, p.name.clone())
        });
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
        if hub_port.is_some() && std::net::TcpListener::bind(("127.0.0.1", port)).is_err() {
            // A fixed hub.json port is the user's explicit choice —
            // don't silently move, just warn where they'll look.
            let logs = self.log_buf(id);
            push_log(
                &logs,
                format!(
                    "[labshub] Внимание: фиксированный порт {port} уже занят — сервер может не подняться"
                ),
            );
        }
        let plans = match self
            .project(id)
            .map(|p| build_plans(p, &self.cfg, &crate::config::store_root(&self.cfg), port))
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

    pub(crate) fn start_install(&mut self, id: &str, spec: CmdSpec, path: PathBuf) {
        // Remember pnpm-family installs: a failure gets one npm retry.
        let pnpmish = match &spec {
            CmdSpec::Args(exe, _) => exe == "pnpm" || exe == "corepack",
            CmdSpec::Shell(s) => {
                let s = s.trim_start();
                s.starts_with("pnpm") || s.starts_with("corepack pnpm")
            }
        };
        if pnpmish {
            self.install_pnpm.insert(id.to_string());
        } else {
            self.install_pnpm.remove(id);
        }
        self.set_state(id, State::Busy("Установка"));
        let logs = self.log_buf(id);
        push_log(&logs, "[labshub] Установка зависимостей…".to_string());
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let result = run_captured(&spec, &path, &logs, &[]);
            send(&tx, &ctx, Msg::Installed { id: id2, result });
        });
    }

    /// Second attempt for a failed pnpm install: remember this repo
    /// as npm-first (persisted) and immediately retry with npm.
    /// Returns false when a retry makes no sense (custom install
    /// command, not a Node project, already remembered, no spec).
    pub(crate) fn retry_install_with_npm(&mut self, id: &str) -> bool {
        let Some(p) = self.project(id) else {
            return false;
        };
        if p.hub.install.is_some() || !matches!(p.kind, Kind::Node) {
            return false;
        }
        let base = base_of_project(p);
        if self.cfg.npm_fallback.contains(&base) {
            return false;
        }
        let Some(path) = p.path.clone() else {
            return false;
        };
        let mut cfg = self.cfg.clone();
        cfg.package_manager = "npm".into();
        cfg.pnpm_for_npm = false;
        let Ok(plans) = build_plans(
            p,
            &cfg,
            &crate::config::store_root(&self.cfg),
            self.cfg.base_port,
        ) else {
            return false;
        };
        let Some(spec) = plans.install else {
            return false;
        };
        self.cfg.npm_fallback.push(base);
        self.cfg.save();
        self.toast("pnpm не справился — пробую npm и запомню это для репозитория");
        self.start_install(id, spec, path);
        true
    }

    /// Run one extra hub.json command (build/test/lint…) with live
    /// logs, mirroring installs. Refuses while the copy is busy.
    /// A tracked server died on its own. If it genuinely ran for a
    /// while (>=10 s), schedule up to two automatic restarts; an
    /// instant crash (bad config/port) is not retried — it would
    /// just loop. Attempts older than 10 minutes are forgiven.
    /// Returns true when a restart was scheduled.
    pub(crate) fn maybe_restart_crashed(&mut self, id: &str, uptime: Duration, open: bool) -> bool {
        let tries = match self.auto_restarts.get(id) {
            Some(&(n, at)) if at.elapsed() < Duration::from_secs(600) => n,
            _ => 0,
        };
        if uptime < Duration::from_secs(10) || tries >= 2 {
            return false;
        }
        self.auto_restarts
            .insert(id.to_string(), (tries + 1, Instant::now()));
        self.set_state(id, State::Idle);
        let logs = self.log_buf(id);
        push_log(
            &logs,
            format!(
                "[labshub] Процесс упал после {} с — автоперезапуск {}/2 через 3 с",
                uptime.as_secs(),
                tries + 1
            ),
        );
        self.toast("Сервер упал — перезапускаю автоматически");
        if open {
            self.open_when_ready.insert(id.to_string());
        }
        self.pending_restarts
            .push((id.to_string(), Instant::now() + Duration::from_secs(3)));
        true
    }

    /// Fire due auto-restarts; keeps repainting while any are pending.
    pub(crate) fn tick_restarts(&mut self, ctx: &egui::Context) {
        if self.pending_restarts.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut due: Vec<String> = Vec::new();
        self.pending_restarts.retain(|(id, at)| {
            if *at <= now {
                due.push(id.clone());
                false
            } else {
                true
            }
        });
        for id in due {
            self.do_run(&id, false);
        }
        if !self.pending_restarts.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    /// Start every project of a scene (best local copy per base;
    /// a cloud base goes through the usual clone-then-run path).
    pub(crate) fn run_scene(&mut self, name: &str) {
        let Some(bases) = self.cfg.scenes.get(name).cloned() else {
            return;
        };
        let groups = self.repo_groups();
        let mut started = 0usize;
        for base in &bases {
            if let Some((_, rep, _)) = groups.iter().find(|(b, _, _)| b == base) {
                let id = self.projects[*rep].id.clone();
                if !self.running.contains_key(&id) {
                    self.auto_restarts.remove(&id);
                    self.do_run(&id, false);
                    started += 1;
                }
            }
        }
        self.toast(format!("Сцена «{name}»: запускаю проектов: {started}"));
    }

    /// Stop every running server whose repo belongs to a scene.
    pub(crate) fn stop_scene(&mut self, name: &str) {
        let Some(bases) = self.cfg.scenes.get(name).cloned() else {
            return;
        };
        let ids: Vec<String> = self
            .running
            .keys()
            .filter(|id| {
                self.project(id)
                    .is_some_and(|p| bases.contains(&base_of_project(p)))
            })
            .cloned()
            .collect();
        let n = ids.len();
        for id in ids {
            self.do_stop(&id);
        }
        self.toast(format!("Сцена «{name}»: остановлено серверов: {n}"));
    }

    pub(crate) fn do_run_extra(&mut self, id: &str, idx: usize) {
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

    pub(crate) fn do_install(&mut self, id: &str) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        let plans = match self.project(id).map(|p| {
            build_plans(
                p,
                &self.cfg,
                &crate::config::store_root(&self.cfg),
                self.cfg.base_port,
            )
        }) {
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

    pub(crate) fn spawn_project_server(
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
                self.journal(crate::util::JournalKind::RunStarted, id, String::new());
                self.failed_runs.remove(id);
                self.persist_running();
                self.set_state(id, State::Idle);
                self.sort_projects();
                if let Some(u) = url_now {
                    self.on_url_ready(id, &u);
                }
            }
            Err(e) => {
                self.journal(
                    crate::util::JournalKind::RunFailed,
                    id,
                    "не удалось запустить".to_string(),
                );
                self.toast(e.clone());
                let logs = self.log_buf(id);
                push_log(&logs, format!("[labshub] {e}"));
                self.failed_runs.insert(id.to_string());
                self.set_state(id, State::Error(e));
            }
        }
    }

    pub(crate) fn do_stop(&mut self, id: &str) {
        self.open_when_ready.remove(id);
        if let Some(r) = self.running.remove(id) {
            r.stop();
            self.set_state(id, State::Idle);
            self.persist_running();
            self.sort_projects();
        }
    }

    pub(crate) fn on_url_ready(&mut self, id: &str, url: &str) {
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

    pub(crate) fn persist_running(&mut self) {
        let mut ids: Vec<String> = self.running.keys().cloned().collect();
        ids.sort();
        if ids != self.cfg.running_ids {
            self.cfg.running_ids = ids;
            self.cfg.save();
        }
    }

    /// Re-run whatever was running when Labs Hub last closed.
    pub(crate) fn resume_servers(&mut self) {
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
}
