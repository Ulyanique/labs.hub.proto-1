//! Disk hygiene: size measuring, artifact cleanup, git gc, caches.

use super::*;

impl App {
    /// Measure every local project whose size is unknown (background,
    /// two walkers max — big node_modules/target trees are slow to walk).
    pub(crate) fn measure_missing_sizes(&mut self) {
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

    /// Shared caches that live under ~/.labshub (label, dir).
    pub(crate) fn cache_dirs(&self) -> Vec<(String, PathBuf)> {
        let root = crate::config::store_root(&self.cfg);
        let mut dirs = vec![
            (
                "pnpm store (общие Node-зависимости)".into(),
                root.join("pnpm-store"),
            ),
            ("uv cache (Python)".into(), root.join("uv-cache")),
            ("pip cache".into(), root.join("pip-cache")),
            (
                "cargo target (общий Rust, если включён)".into(),
                root.join("cargo-target"),
            ),
            ("превью проектов".into(), crate::config::previews_dir()),
        ];
        // Pre-.labshub-shared store location: keep it visible (and
        // cleanable) until the user wipes it for good.
        let legacy = crate::config::shared_dir().join("pnpm-store");
        if legacy != root.join("pnpm-store") && legacy.is_dir() {
            dirs.push(("pnpm store (старое место)".into(), legacy));
        }
        dirs
    }

    pub(crate) fn measure_caches(&mut self) {
        let dirs = self.cache_dirs();
        self.spawn(move |tx, ctx| {
            let sizes: Vec<(String, u64)> = dirs
                .into_iter()
                .map(|(label, dir)| (label, crate::util::dir_size(&dir)))
                .collect();
            send(&tx, &ctx, Msg::CacheSizes(sizes));
        });
    }

    pub(crate) fn clean_caches(&mut self) {
        if self
            .projects
            .iter()
            .any(|p| matches!(p.state, State::Busy(_)))
        {
            self.toast("Дождитесь окончания установок и других задач");
            return;
        }
        let dirs = self.cache_dirs();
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

    /// Prune the shared stores in place (pnpm store prune, uv cache
    /// prune) and delete orphaned per-repo cargo target dirs —
    /// gentler than clean_caches' full wipe: referenced packages
    /// stay, nothing needs re-downloading. Output goes to the
    /// "store-prune" log; a Toast + StorePruneDone round it off.
    pub(crate) fn do_prune_stores(&mut self) {
        if self.pruning_stores {
            return;
        }
        if self
            .projects
            .iter()
            .any(|p| matches!(p.state, State::Busy(_)))
        {
            self.toast("Дождитесь окончания установок и других задач");
            return;
        }
        self.pruning_stores = true;
        let root = crate::config::store_root(&self.cfg);
        let live: std::collections::HashSet<String> = self
            .projects
            .iter()
            .map(|p| crate::util::slug(&base_of_project(p)))
            .collect();
        let log_id = "store-prune".to_string();
        self.log_target = Some(log_id.clone());
        let logs = self.log_buf(&log_id);
        push_log(&logs, "[labshub] Прибираю общие сторы…".to_string());
        self.spawn(move |tx, ctx| {
            let mut freed = 0u64;
            // (label, command, dir the command prunes)
            let mut jobs: Vec<(&str, CmdSpec, PathBuf)> = Vec::new();
            let pnpm_dir = root.join("pnpm-store");
            if pnpm_dir.is_dir() {
                let store = pnpm_dir.to_string_lossy().to_string();
                if crate::util::exe_exists("pnpm") {
                    jobs.push((
                        "pnpm store",
                        CmdSpec::Args(
                            "pnpm".into(),
                            vec!["store".into(), "prune".into(), "--store-dir".into(), store],
                        ),
                        pnpm_dir.clone(),
                    ));
                } else if crate::util::exe_exists("corepack") {
                    jobs.push((
                        "pnpm store",
                        CmdSpec::Args(
                            "corepack".into(),
                            vec![
                                "pnpm".into(),
                                "store".into(),
                                "prune".into(),
                                "--store-dir".into(),
                                store,
                            ],
                        ),
                        pnpm_dir.clone(),
                    ));
                }
            }
            let uv_dir = root.join("uv-cache");
            if uv_dir.is_dir() && crate::util::exe_exists("uv") {
                jobs.push((
                    "uv cache",
                    CmdSpec::Args(
                        "uv".into(),
                        vec![
                            "cache".into(),
                            "prune".into(),
                            "--cache-dir".into(),
                            uv_dir.to_string_lossy().to_string(),
                        ],
                    ),
                    uv_dir.clone(),
                ));
            }
            for (label, spec, dir) in &jobs {
                let before = crate::util::dir_size(dir);
                push_log(&logs, format!("[labshub] {label}: prune…"));
                match run_captured(spec, &root, &logs, &[]) {
                    Ok(()) => {
                        let after = crate::util::dir_size(dir);
                        freed += before.saturating_sub(after);
                        push_log(
                            &logs,
                            format!(
                                "[labshub] {label}: {} → {}",
                                crate::util::human_size(before),
                                crate::util::human_size(after)
                            ),
                        );
                    }
                    Err(e) => {
                        push_log(&logs, format!("[labshub] {label}: prune не удался: {e}"));
                    }
                }
            }
            // Orphaned per-repo cargo targets (repo left the collection).
            let cargo_root = root.join("cargo-target");
            for dir in crate::util::orphaned_subdirs(&cargo_root, &live) {
                let size = crate::util::dir_size(&dir);
                match std::fs::remove_dir_all(&dir) {
                    Ok(()) => {
                        freed += size;
                        push_log(
                            &logs,
                            format!(
                                "[labshub] Удалён осиротевший cargo target {} ({})",
                                dir.display(),
                                crate::util::human_size(size)
                            ),
                        );
                    }
                    Err(e) => push_log(
                        &logs,
                        format!("[labshub] Не удалось удалить {}: {e}", dir.display()),
                    ),
                }
            }
            push_log(
                &logs,
                format!(
                    "[labshub] Готово: освобождено ≈ {}",
                    crate::util::human_size(freed)
                ),
            );
            send(
                &tx,
                &ctx,
                Msg::Toast(format!(
                    "Сторы прибраны: освобождено ≈ {}",
                    crate::util::human_size(freed)
                )),
            );
            send(&tx, &ctx, Msg::StorePruneDone);
        });
    }

    pub(crate) fn do_measure_size(&mut self, id: &str) {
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

    pub(crate) fn do_clean_artifacts(&mut self, id: &str) {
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
    pub(crate) fn maybe_auto_clean(&mut self) {
        if !self.cfg.auto_clean_artifacts || self.auto_cleaned || self.bulk_clean.is_some() {
            return;
        }
        self.auto_cleaned = true;
        self.run_stale_artifact_clean();
    }

    /// Clean build artifacts from copies not launched in 90+ days
    /// (the auto-pilot above and the Disk window's smart-clean plan).
    pub(crate) fn run_stale_artifact_clean(&mut self) {
        if self.bulk_clean.is_some() {
            return;
        }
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
    pub(crate) fn do_gc_base(&mut self, base: &str) {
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

    pub(crate) fn do_clean_all_artifacts(&mut self) {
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
    pub(crate) fn apply_disk_preset(&mut self, dead: bool) {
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
}
