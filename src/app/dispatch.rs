//! Action dispatch (UI intents) and background message handling.

use super::*;

impl App {
    /// Park a network operation until GitHub is reachable again.
    pub(crate) fn queue_op(&mut self, op: QueuedOp) {
        if self.op_queue.is_empty() {
            self.toast("Нет связи с GitHub — поставлю в очередь и выполню при подключении");
        }
        self.op_queue.push(op);
    }

    /// Replay everything queued while offline (connectivity is back).
    pub(crate) fn drain_op_queue(&mut self) {
        if self.op_queue.is_empty() {
            return;
        }
        let ops: Vec<QueuedOp> = std::mem::take(&mut self.op_queue);
        self.toast(format!(
            "Сеть появилась — выполняю отложенные операции: {}",
            ops.len()
        ));
        for op in ops {
            match op {
                QueuedOp::Clone(id) => self.execute(Action::Clone(id)),
                QueuedOp::CloneBranch(id, br) => self.execute(Action::CloneBranch(id, br)),
                QueuedOp::Pull(id) => self.execute(Action::Pull(id)),
                QueuedOp::PullGroup(base) => self.execute(Action::PullGroup(base)),
            }
        }
    }

    pub(crate) fn execute(&mut self, a: Action) {
        // Offline: downloads/pulls queue up instead of failing.
        if self.offline {
            match &a {
                Action::Clone(id) => return self.queue_op(QueuedOp::Clone(id.clone())),
                Action::CloneBranch(id, br) => {
                    return self.queue_op(QueuedOp::CloneBranch(id.clone(), br.clone()))
                }
                Action::Pull(id) => return self.queue_op(QueuedOp::Pull(id.clone())),
                Action::PullGroup(base) => return self.queue_op(QueuedOp::PullGroup(base.clone())),
                _ => {}
            }
        }
        match a {
            Action::CardClicked(id) => self.card_clicked(&id),
            Action::ToggleMulti(base) => {
                if !self.gallery_multi.remove(&base) {
                    self.gallery_multi.insert(base);
                }
            }
            Action::Run(id) => {
                self.auto_restarts.remove(&id);
                self.do_run(&id, true);
            }
            Action::Stop(id) => self.do_stop(&id),
            Action::Restart(id) => {
                self.auto_restarts.remove(&id);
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
            Action::SelectGhost(anchor, branch) => self.ghost_sel = Some((anchor, branch)),
            Action::EditNote(base) => {
                let text = self.cfg.notes.get(&base).cloned().unwrap_or_default();
                self.note_edit = Some((base, text));
            }
            Action::EditOverride(base) => {
                let ov = self.cfg.overrides.get(&base);
                let draft = OverrideDraft {
                    run: ov.and_then(|o| o.run.clone()).unwrap_or_default(),
                    install: ov.and_then(|o| o.install.clone()).unwrap_or_default(),
                    port: ov
                        .and_then(|o| o.port)
                        .map(|p| p.to_string())
                        .unwrap_or_default(),
                    env: ov
                        .map(|o| {
                            o.env
                                .iter()
                                .map(|(k, v)| format!("{k}={v}"))
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default(),
                };
                self.override_edit = Some((base, draft));
            }
            Action::OpenTerminal(id) => self.open_terminal(&id),
        }
    }

    // -- messages from background threads ------------------------------------

    pub(crate) fn handle_msgs(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Scanned(list) => {
                    self.merge_scanned(list);
                    // Optional startup scene: launch once, after the
                    // first scan has populated the gallery.
                    if !self.startup_scene_done {
                        self.startup_scene_done = true;
                        let scene = self.cfg.startup_scene.trim().to_string();
                        if !scene.is_empty() && self.cfg.scenes.contains_key(&scene) {
                            self.run_scene(&scene);
                        }
                    }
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
                Msg::Repos(Err(e)) => {
                    self.offline = true;
                    self.toast(e);
                }
                Msg::UpdateChecked(res) => {
                    self.update_checking = false;
                    match res {
                        Ok(check) => match check.reason {
                            crate::self_update::UpdateReason::Available => {
                                let skipped = self.cfg.skip_update_sha == check.latest;
                                let ci_note = match check.ci {
                                    crate::github::CiStatus::Green => " · CI зелёный",
                                    _ => "",
                                };
                                self.update_latest = Some(check.latest.clone());
                                self.update_status = Some(format!(
                                    "Доступно обновление: коммит {} (у вас {}){}{}",
                                    crate::self_update::short(&check.latest),
                                    crate::self_update::short(&check.current),
                                    if skipped {
                                        " · авто-сборка этого коммита уже падала — обновитесь вручную"
                                    } else {
                                        ""
                                    },
                                    ci_note
                                ));
                                // A new CI-green code build: queue the auto-update
                                // (the build still waits for a quiet moment). A commit
                                // whose build already failed once is never auto-retried.
                                let auto = self.cfg.auto_self_update
                                    && self.shot.is_none()
                                    && !skipped
                                    && !self.update_pending
                                    && !self.update_building;
                                if auto {
                                    self.update_hint_shown = true;
                                    self.toast(
                                        "Вышло обновление Labs Hub — обновляюсь автоматически (отключается в настройках)",
                                    );
                                    self.start_self_update();
                                } else if !self.update_hint_shown {
                                    self.update_hint_shown = true;
                                    self.toast(
                                        "Доступно обновление Labs Hub — Настройки → LABS HUB",
                                    );
                                }
                            }
                            crate::self_update::UpdateReason::CiFailed => {
                                self.update_latest = None;
                                self.update_status = Some(format!(
                                    "Новый коммит {} есть, но его CI-сборка упала — остаёмся на рабочей версии.",
                                    crate::self_update::short(&check.latest),
                                ));
                            }
                            crate::self_update::UpdateReason::CiOnly => {
                                self.update_latest = None;
                                self.update_status = Some(
                                    "Установлена последняя версия (в коде изменений нет)."
                                        .to_string(),
                                );
                            }
                            crate::self_update::UpdateReason::UpToDate => {
                                self.update_latest = None;
                                self.update_status = Some(
                                    if check.current == "unknown" || check.current.is_empty() {
                                        "Текущий коммит неизвестен (сборка без git) — свежесть определить нельзя."
                                            .to_string()
                                    } else {
                                        "Установлена последняя версия.".to_string()
                                    },
                                );
                            }
                        },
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
                                // Real quit: let the window actually close
                                // (the close-to-tray handler must not cancel
                                // this into the tray).
                                self.force_close = true;
                                self.egui_ctx
                                    .send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            Err(e) => {
                                if let Some(sha) = self.update_latest.clone() {
                                    self.cfg.skip_update_sha = sha;
                                    self.cfg.save();
                                }
                                self.update_status = Some(e.clone());
                                self.toast(format!("Обновление: {}", first_line(&e)));
                            }
                        },
                        Err(e) => {
                            // Never auto-retry this commit: a broken
                            // build would otherwise loop on every sync
                            // (the manual button ignores the skip).
                            if let Some(sha) = self.update_latest.clone() {
                                self.cfg.skip_update_sha = sha;
                                self.cfg.save();
                            }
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
                            if !was_manual {
                                self.token_broken = None;
                                if self.offline {
                                    self.offline = false;
                                    self.drain_op_queue();
                                }
                            }
                        }
                        Err(e) => {
                            self.token_status = Some(e.clone());
                            if was_manual {
                                self.toast(e);
                            } else {
                                self.offline = true;
                                self.token_broken = Some(first_line(&e));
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
                        self.journal(crate::util::JournalKind::Cloned, &pid, String::new());
                        self.upsert(p);
                        if !ctx.input(|i| i.focused) {
                            crate::tray::os_notify(
                                "Labs Hub",
                                &format!("Репозиторий скачан: {pname}"),
                            );
                        }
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
                    saved_patch,
                    deps_changed,
                    new_commits,
                    new_count,
                } => {
                    if deps_changed {
                        self.mark_deps_stale(&id);
                    }
                    if updated && new_count > 0 {
                        self.record_whatsnew(&id, new_commits, new_count);
                        self.journal(
                            crate::util::JournalKind::Updated,
                            &id,
                            format!("+{new_count} коммитов"),
                        );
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
                            match &saved_patch {
                                Some(f) => format!(
                                    "Обновлён с GitHub, локальные изменения сброшены (патч сохранён: {f}): {name}"
                                ),
                                None => format!(
                                    "Обновлён с GitHub, локальные изменения сброшены: {name}"
                                ),
                            }
                        } else {
                            format!("Обновлён: {name}")
                        });
                    }
                    if !updated {
                        if let Some(f) = &saved_patch {
                            self.toast(format!(
                                "Локальные изменения сброшены по зеркалу; патч сохранён: {f}"
                            ));
                        }
                    }
                }
                Msg::Installed { id, result } => match result {
                    Ok(()) => {
                        self.journal(crate::util::JournalKind::Installed, &id, String::new());
                        if !ctx.input(|i| i.focused) {
                            let name = self
                                .project(&id)
                                .map(|p| p.name.clone())
                                .unwrap_or_else(|| id.clone());
                            crate::tray::os_notify(
                                "Labs Hub",
                                &format!("Зависимости установлены: {name}"),
                            );
                        }
                        self.install_pnpm.remove(&id);
                        self.installed_once.insert(id.clone());
                        if !ctx.input(|i| i.focused) {
                            let name = self
                                .project(&id)
                                .map(|p| p.name.clone())
                                .unwrap_or_else(|| id.clone());
                            crate::tray::os_notify(
                                "Labs Hub",
                                &format!("Зависимости установлены: {name}"),
                            );
                        }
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
                        self.journal(crate::util::JournalKind::InstallFailed, &id, String::new());
                        // Smart fallback: a failed pnpm install gets
                        // one automatic npm retry (strict pnpm layout
                        // breaks some projects); the repo is then
                        // remembered as npm-first in the config.
                        let pnpm_failed = self.install_pnpm.remove(&id);
                        if pnpm_failed && self.retry_install_with_npm(&id) {
                            let logs = self.log_buf(&id);
                            push_log(
                                &logs,
                                format!("[labshub] pnpm не справился ({e}) — пробую npm"),
                            );
                        } else {
                            self.run_after_install.remove(&id);
                            self.failed_runs.insert(id.clone());
                            self.set_state(
                                &id,
                                State::Error("Ошибка установки зависимостей".into()),
                            );
                            let logs = self.log_buf(&id);
                            push_log(&logs, format!("[labshub] Ошибка установки: {e}"));
                            self.log_target = Some(id);
                        }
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
                    // Disk budget heads-up (once per session; re-arms
                    // after dropping back under 90% of the limit).
                    if self.cfg.disk_budget_gb > 0 {
                        let limit = self.cfg.disk_budget_gb as u64 * 1_000_000_000;
                        let total: u64 = self.dir_sizes.values().sum();
                        if total > limit {
                            if !self.budget_warned {
                                self.budget_warned = true;
                                self.toast(format!(
                                    "Копии занимают {} — больше порога {} ГБ. Загляните в «Диск»",
                                    crate::util::human_size(total),
                                    self.cfg.disk_budget_gb
                                ));
                            }
                        } else if total < limit * 9 / 10 {
                            self.budget_warned = false;
                        }
                    }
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
                    let uptime = ran
                        .as_ref()
                        .map(|r| r.started_at.elapsed())
                        .unwrap_or_default();
                    if was_tracked {
                        self.persist_running();
                    }
                    if was_tracked && !requested {
                        let (kind, msg) = if code == Some(0) {
                            (crate::util::JournalKind::RunExited, String::new())
                        } else {
                            (
                                crate::util::JournalKind::RunFailed,
                                format!("код {code:?} после {} с", uptime.as_secs()),
                            )
                        };
                        self.journal(kind, &id, msg);
                    }
                    let want_open = self.open_when_ready.remove(&id);
                    if was_tracked {
                        if requested || code == Some(0) {
                            self.failed_runs.remove(&id);
                            self.set_state(&id, State::Idle);
                        } else if self.maybe_restart_crashed(&id, uptime, want_open) {
                            // Auto-restart scheduled: no error state,
                            // no failure chip (tick_restarts fires it).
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
                Msg::Toast(t) => {
                    if !ctx.input(|i| i.focused) {
                        crate::tray::os_notify("Labs Hub", &t);
                    }
                    self.toast(t);
                }
                Msg::StorePruneDone => {
                    self.pruning_stores = false;
                    self.measure_caches();
                }
                Msg::ArchivedOnGitHub { base, result } => match result {
                    Ok(()) => {
                        for pr in &mut self.projects {
                            if base_of_project(pr) == base {
                                if let Some(r) = &mut pr.repo {
                                    r.archived = true;
                                }
                            }
                        }
                        if !self.cfg.hidden.contains(&base) {
                            self.cfg.hidden.push(base.clone());
                            self.cfg.save();
                        }
                        self.toast(format!("«{base}» заархивирован на GitHub и скрыт"));
                    }
                    Err(e) => {
                        self.toast(format!("Не удалось заархивировать: {e}"));
                    }
                },
                Msg::TemplateCreated { name, result } => {
                    self.template_busy = false;
                    match result {
                        Ok((repo_name, clone_url)) => {
                            self.toast(format!("Репозиторий создан: {repo_name} — скачиваю…"));
                            self.pending_open_base = Some((repo_name.clone(), Instant::now()));
                            let dest = self.cfg.projects_path().join(&repo_name);
                            if dest.exists() {
                                self.start_scan();
                            } else {
                                let token = self.cfg.token.clone();
                                let key = repo_name.clone();
                                self.spawn(move |tx, ctx| {
                                    let git = Git::new(&token);
                                    let result = clone_atomic(&git, &clone_url, &dest, false)
                                        .map(|_| load_local(dest, &git));
                                    send(&tx, &ctx, Msg::Cloned { key, result });
                                });
                            }
                        }
                        Err(e) => {
                            self.toast(format!("Не удалось создать «{name}» из шаблона: {e}"));
                        }
                    }
                }
                Msg::ScanCollisions(list) => {
                    self.scan_collisions = list;
                }
                Msg::ContentSearchDone {
                    query,
                    hits,
                    name_hits,
                } => {
                    self.content_busy = false;
                    if query == self.content_query.trim() {
                        self.content_hits = hits;
                        self.content_name_hits = name_hits;
                        self.content_done_query = query;
                    }
                }
                Msg::Dropped(n) => {
                    if n > 0 {
                        self.toast(format!("Добавлено проектов из перетаскивания: {n}"));
                        self.start_scan();
                    } else {
                        self.toast("Не удалось скопировать перетащенные папки");
                    }
                }
            }
        }
    }
}
