//! Self-update probing and hand-over to the updater script.

use super::*;

impl App {
    /// Manual token check from the Settings window (uses the draft token).
    pub(crate) fn start_update_check(&mut self) {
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
                Msg::UpdateChecked(crate::self_update::effective_update(&token)),
            );
        });
    }

    /// The "Обновить и перезапустить" button: don't yank the rug from
    /// under running installs/clones — request the update and let the
    /// per-frame tick start it once everything is quiet.
    pub(crate) fn start_self_update(&mut self) {
        if self.update_pending || self.update_building {
            return;
        }
        self.update_pending = true;
        self.update_status = Some("Подготовка обновления…".to_string());
        self.toast("Обновление поставлено в очередь — дождусь фоновых задач и перезапущусь");
    }

    /// Called every frame after message handling: when an update was
    /// requested and nothing is busy anymore, actually start it.
    pub(crate) fn maybe_begin_update(&mut self) {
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
        self.journal(
            crate::util::JournalKind::UpdateApplied,
            "",
            match &self.update_latest {
                Some(sha) => format!("коммит {}", crate::self_update::short(sha)),
                None => String::new(),
            },
        );
        self.begin_self_update();
    }

    /// Find (or clone) the Labs Hub sources — preferring the checkout
    /// the running exe lives in, i.e. the program's main folder — then
    /// pull, rebuild and hand over to the updater script.
    pub(crate) fn begin_self_update(&mut self) {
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
                            clone_atomic(
                                &git,
                                &format!(
                                    "https://github.com/{}.git",
                                    crate::self_update::SELF_REPO
                                ),
                                &clone_dest,
                                false,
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
            // Self-report on EVERY rebuild (success AND failure): dump the
            // build output — including every compiler warning/error with its
            // location — into the hub log and push a diagnostics report, so
            // what happened in the build is always readable remotely.
            let (tail, warns) = {
                let log = logs.lock().unwrap();
                let all: Vec<&str> = log.iter().map(String::as_str).collect();
                let tail: String = all
                    .iter()
                    .rev()
                    .take(300)
                    .copied()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .join("\n");
                // Each warning/error header plus its `--> file:line` location.
                let mut warns = String::new();
                let mut prev_header = false;
                for line in all {
                    let low = line.to_lowercase();
                    let is_header = low.contains("warning:")
                        || low.contains("error[")
                        || low.contains("error:");
                    if is_header {
                        warns.push_str(line);
                        warns.push('\n');
                        prev_header = true;
                    } else if prev_header && line.trim_start().starts_with("-->") {
                        warns.push_str(line);
                        warns.push('\n');
                    } else {
                        prev_header = false;
                    }
                }
                (tail, warns)
            };
            let (outcome, detail) = match &result {
                Ok(exe) => ("self-update ok", exe.to_string_lossy().to_string()),
                Err(e) => ("self-update FAILED", e.clone()),
            };
            crate::util::hub_log_block(&format!(
                "\n[self-update] {outcome} — {detail}\n--- build warnings/errors ---\n{warns}\n--- output (tail 300) ---\n{tail}\n--- end ---\n"
            ));
            let diag_root = candidates
                .iter()
                .find(|p| p.join(".git").exists())
                .cloned()
                .or_else(|| {
                    if clone_dest.join(".git").exists() {
                        Some(clone_dest.clone())
                    } else {
                        None
                    }
                });
            if let Err(pe) = crate::util::push_diagnostics(diag_root.as_deref(), outcome) {
                crate::util::hub_log(&format!("[self-update] diagnostics push failed: {pe}"));
            }
            send(&tx, &ctx, Msg::UpdateBuilt(result));
        });
    }
}
