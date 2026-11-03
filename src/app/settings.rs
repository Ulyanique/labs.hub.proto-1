//! The Settings window.

use super::*;

impl App {
    pub(crate) fn settings_window(&mut self, ctx: &egui::Context) {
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
        let mut browse_extra = false;
        let mut create_token = false;
        let mut check_token_click = false;
        let mut check_update_click = false;
        let mut do_update_click = false;
        let mut clean_caches_click = false;
        let mut prune_stores_click = false;
        let mut diag_click = false;
        let mut diag_open_base: Option<String> = None;
        let mut diag_delete: Option<String> = None;
        let mut diag_reclone: Option<String> = None;
        let mut diag_archive_arm: Option<String> = None;
        let mut diag_archive_github: Option<(String, String)> = None;
        let mut diag_hide_base: Option<String> = None;
        let mut diag_hide_archives = false;
        let mut archive_bases: Vec<String> = Vec::new();
        let mut open_discarded = false;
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
                {
                    let mut remove_extra: Option<usize> = None;
                    for (i, dir) in self.draft.extra_dirs.clone().iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("+ {dir}")).size(11.5).color(C_DIM));
                            if ui.button("✕").on_hover_text("Убрать папку из сканирования").clicked() {
                                remove_extra = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove_extra {
                        self.draft.extra_dirs.remove(i);
                    }
                }
                if ui
                    .button("Добавить папку…")
                    .on_hover_text("Ещё одна папка с проектами для сканирования; скачивание копий по-прежнему идёт в основную папку выше")
                    .clicked()
                {
                    browse_extra = true;
                }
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
                ui.horizontal(|ui| {
                    ui.label("Предупреждать, когда копии занимают больше (ГБ, 0 — выкл):");
                    ui.add(egui::DragValue::new(&mut self.draft.disk_budget_gb).range(0..=2000));
                });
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
                    &mut self.draft.pnpm_for_npm,
                    "pnpm и для npm-проектов (экономия диска)",
                );
                ui.label(
                    RichText::new("Проекты с package-lock.json будут ставиться через pnpm: при первой установке локфайл сконвертируется (pnpm import), а node_modules станут жёсткими ссылками в общий стор рядом с папкой проектов — пакеты хранятся на диске один раз на все проекты. Если какой-то проект сломается от строгой структуры pnpm — отключите.")
                        .size(11.5)
                        .color(C_DIM),
                );
                ui.checkbox(
                    &mut self.draft.shared_rust_target,
                    "Общий cargo target для копий одного Rust-репозитория",
                );
                ui.label(
                    RichText::new("CARGO_TARGET_DIR — одна папка на репозиторий и все его ветки/откаты (.labshub-shared/cargo-target рядом с проектами): зависимости компилируются один раз и переиспользуются всеми копиями. Если найден sccache — включится и он.")
                        .size(11.5)
                        .color(C_DIM),
                );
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
                        "Общие сторы зависимостей (pnpm, uv/pip, cargo target) лежат рядом с папкой проектов, в .labshub-shared, и переиспользуются всеми проектами. «Прибрать сторы» — мягкий prune без повторных скачиваний; «Очистить кэши» — полная очистка.",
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
                if !self.cache_sizes.is_empty()
                    && ui
                        .add_enabled(
                            !self.pruning_stores,
                            egui::Button::new(RichText::new(if self.pruning_stores {
                                "Прибираю сторы…"
                            } else {
                                "Прибрать сторы (prune)"
                            })
                            .size(11.5)),
                        )
                        .on_hover_text("Мягкая уборка без повторных скачиваний: pnpm store prune, uv cache prune и удаление cargo target репозиториев, которых больше нет в коллекции. Ход — в панели логов")
                        .clicked()
                {
                    prune_stores_click = true;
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
                // What the environment is missing to run the installed projects.
                if let Some(tools) = &self.diag {
                    let missing = crate::project::env_missing(tools, &self.projects);
                    if !missing.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Не хватает для запуска проектов:")
                                .size(11.5)
                                .color(C_RED),
                        );
                        for (name, count) in missing {
                            ui.label(
                                RichText::new(format!(
                                    "  • {} — не найден в PATH ({} {})",
                                    name,
                                    count,
                                    crate::util::plural(count, "проект", "проекта", "проектов")
                                ))
                                .size(11.5)
                                .color(C_RED),
                            )
                            .on_hover_text("Сколько локальных проектов без этого не запустятся");
                        }
                    }
                }
                // Collection insight: at-a-glance summary over the local copies.
                {
                    let ins = crate::project::project_insights(
                        &self.projects,
                        crate::self_update::now_secs() as i64,
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Сводка по проектам: {} локальных копий",
                            ins.local_copies
                        ))
                        .size(11.5)
                        .color(C_DIM),
                    );
                    if !ins.need_update.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "  • ждёт обновления — {} {}",
                                ins.need_update.len(),
                                crate::util::plural(
                                    ins.need_update.len(),
                                    "копия",
                                    "копии",
                                    "копий"
                                )
                            ))
                            .size(11.5)
                            .color(C_AMBER),
                        );
                    }
                    if !ins.dirty.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "  • с локальными изменениями — {} {}",
                                ins.dirty.len(),
                                crate::util::plural(ins.dirty.len(), "копия", "копии", "копий")
                            ))
                            .size(11.5)
                            .color(C_AMBER),
                        );
                    }
                    if !ins.stale.is_empty() {
                        for (id, days) in &ins.stale {
                            ui.label(
                                RichText::new(format!(
                                    "  • заброшен {} дней: {}",
                                    days, id
                                ))
                                .size(11.5)
                                .color(C_DIM),
                            );
                        }
                    }
                }
                // Collection health: copies whose GitHub repo is gone
                // or whose git metadata looks empty/damaged.
                let mut problems: Vec<(String, String, String)> = Vec::new();
                for p in &self.projects {
                    if !p.is_local() {
                        continue;
                    }
                    if self.missing_on_github(p) {
                        problems.push((
                            base_of_project(p),
                            p.id.clone(),
                            "репозиторий не найден на GitHub (удалён, переименован или токен потерял доступ)".to_string(),
                        ));
                    } else if p.git_broken {
                        problems.push((
                            base_of_project(p),
                            p.id.clone(),
                            "git пустой или повреждён (нет HEAD)".to_string(),
                        ));
                    }
                }
                // Possible duplicates: different repositories sharing
                // one root commit (clones/forks of the same origin).
                {
                    let mut by_root: std::collections::HashMap<&str, Vec<(String, String)>> =
                        std::collections::HashMap::new();
                    for p in &self.projects {
                        if !p.is_local() {
                            continue;
                        }
                        if let Some(root) = p.root_commit.as_deref() {
                            by_root
                                .entry(root)
                                .or_default()
                                .push((base_of_project(p), p.id.clone()));
                        }
                    }
                    for group in by_root.values() {
                        let mut bases: Vec<&str> =
                            group.iter().map(|(b, _)| b.as_str()).collect();
                        bases.sort();
                        bases.dedup();
                        if bases.len() < 2 {
                            continue;
                        }
                        for (base, id) in group {
                            let others: Vec<&str> = bases
                                .iter()
                                .copied()
                                .filter(|b| *b != base.as_str())
                                .collect();
                            problems.push((
                                base.clone(),
                                id.clone(),
                                format!(
                                    "возможный дубль: общий корневой коммит с {}",
                                    others.join(", ")
                                ),
                            ));
                        }
                    }
                }
                // Archive candidates: every local copy quiet for a
                // year+ (no commits AND no launches). One fresh copy
                // or one recent launch keeps the repo off the list.
                {
                    let now_ts = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    let mut cand: std::collections::HashMap<String, bool> =
                        std::collections::HashMap::new();
                    for p in &self.projects {
                        if !p.is_local() {
                            continue;
                        }
                        let base = base_of_project(p);
                        if self.cfg.hidden.contains(&base) {
                            continue;
                        }
                        let quiet_commit = p
                            .last_commit_ts
                            .is_some_and(|ts| now_ts - ts > 365 * 86_400);
                        let quiet_run = self
                            .cfg
                            .recent_runs
                            .get(&p.id)
                            .is_none_or(|ts| now_ts - ts > 365 * 86_400);
                        let e = cand.entry(base).or_insert(true);
                        *e = *e && quiet_commit && quiet_run;
                    }
                    archive_bases = cand
                        .into_iter()
                        .filter(|(_, all_quiet)| *all_quiet)
                        .map(|(base, _)| base)
                        .collect();
                    archive_bases.sort();
                    if !archive_bases.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Кандидаты в архив ({})",
                                    archive_bases.len()
                                ))
                                .size(11.5)
                                .color(C_DIM),
                            );
                            if archive_bases.len() > 1
                                && ui
                                    .button(RichText::new("Скрыть все").size(11.0))
                                    .on_hover_text("Скрыть все эти репозитории из галереи (вернуть — фильтр «Скрытые»)")
                                    .clicked()
                            {
                                diag_hide_archives = true;
                            }
                        });
                        for base in archive_bases.iter().take(10) {
                            ui.horizontal(|ui| {
                                if ui
                                    .button(RichText::new(base.as_str()).size(11.5))
                                    .clicked()
                                {
                                    diag_open_base = Some(base.clone());
                                }
                                ui.label(
                                    RichText::new("нет коммитов и запусков больше года")
                                        .size(11.0)
                                        .color(C_DIM),
                                );
                                if ui
                                    .button(RichText::new("Скрыть").size(11.0))
                                    .on_hover_text("Скрыть репозиторий из галереи (вернуть — фильтр «Скрытые»)")
                                    .clicked()
                                {
                                    diag_hide_base = Some(base.clone());
                                }
                                let row_full = self
                                    .projects
                                    .iter()
                                    .find(|p| {
                                        &base_of_project(p) == base
                                            && p.repo.as_ref().is_some_and(|r| !r.archived)
                                    })
                                    .and_then(|p| p.repo_full_name.clone());
                                if let Some(full) = &row_full {
                                    let armed =
                                        diag_archive_arm.as_deref() == Some(base.as_str());
                                    if ui
                                        .button(
                                            RichText::new(if armed {
                                                "Точно в архив на GitHub?"
                                            } else {
                                                "В архив на GitHub"
                                            })
                                            .size(11.0),
                                        )
                                        .on_hover_text("Заархивировать репозиторий на GitHub (read-only) и скрыть локально. Разархивировать можно на github.com")
                                        .clicked()
                                    {
                                        if armed {
                                            diag_archive_github =
                                                Some((base.clone(), full.clone()));
                                        } else {
                                            diag_archive_arm = Some(base.clone());
                                        }
                                    }
                                }
                            });
                        }
                        if archive_bases.len() > 10 {
                            ui.label(
                                RichText::new(format!("…и ещё {}", archive_bases.len() - 10))
                                    .size(11.5)
                                    .color(C_DIM),
                            );
                        }
                    }
                }
                // Insurance patches saved before mirror resets.
                {
                    let dir = crate::config::discarded_dir();
                    let mut patches: Vec<(String, u64)> = std::fs::read_dir(&dir)
                        .map(|rd| {
                            rd.flatten()
                                .filter(|e| e.file_name().to_string_lossy().ends_with(".patch"))
                                .map(|e| {
                                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                                    (e.file_name().to_string_lossy().to_string(), size)
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    patches.sort();
                    patches.reverse();
                    if !patches.is_empty() {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Сброшенные правки ({})",
                                    patches.len()
                                ))
                                .size(11.5)
                                .color(C_DIM),
                            );
                            if ui
                                .button(RichText::new("Открыть папку").size(11.0))
                                .on_hover_text("Патчи изменений, которые зеркальная синхронизация сбросила при обновлении копий; вернуть можно вручную через git apply")
                                .clicked()
                            {
                                open_discarded = true;
                            }
                        });
                        for (name, size) in patches.iter().take(10) {
                            ui.label(
                                RichText::new(format!(
                                    "{name} · {}",
                                    crate::util::human_size(*size)
                                ))
                                .size(11.0)
                                .color(C_DIM),
                            );
                        }
                        if patches.len() > 10 {
                            ui.label(
                                RichText::new(format!("…и ещё {}", patches.len() - 10))
                                    .size(11.5)
                                    .color(C_DIM),
                            );
                        }
                    }
                }
                if !self.scan_collisions.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Коллизии имён папок ({})",
                            self.scan_collisions.len()
                        ))
                        .size(11.5)
                        .color(C_AMBER),
                    );
                    for (folder, kept, skipped) in self.scan_collisions.iter().take(10) {
                        ui.label(
                            RichText::new(format!(
                                "«{folder}» из {skipped} пропущена — имя занято корнем {kept}"
                            ))
                            .size(11.0)
                            .color(C_DIM),
                        );
                    }
                    if self.scan_collisions.len() > 10 {
                        ui.label(
                            RichText::new(format!("…и ещё {}", self.scan_collisions.len() - 10))
                                .size(11.5)
                                .color(C_DIM),
                        );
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
                            ui.label(RichText::new(what.as_str()).size(11.0).color(C_DIM));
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
                ui.checkbox(
                    &mut self.draft.auto_self_update,
                    "Обновляться автоматически при новом коммите",
                );
                ui.label(
                    RichText::new("Проверка идёт при каждой синхронизации. Сборка дождётся тихого момента (без установок и клонов), а запущенные серверы после перезапуска поднимутся сами, если включено их возобновление. Если сборка какого-то коммита упадёт, автоматически он больше не попробуется — только вручную по кнопке выше.")
                        .size(11.5)
                        .color(C_DIM),
                );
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
        if browse_extra {
            let start = self
                .draft
                .extra_dirs
                .last()
                .cloned()
                .unwrap_or_else(|| self.draft.projects_dir.clone());
            if let Some(p) = rfd::FileDialog::new()
                .set_title("Дополнительная папка проектов")
                .set_directory(Path::new(&start))
                .pick_folder()
            {
                let s = p.to_string_lossy().to_string();
                if s != self.draft.projects_dir && !self.draft.extra_dirs.contains(&s) {
                    self.draft.extra_dirs.push(s);
                }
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
        if let Some((base, full)) = diag_archive_github {
            self.do_archive_on_github(&base, &full);
        }
        if open_discarded {
            let _ = open::that(crate::config::discarded_dir());
        }
        if let Some(base) = diag_hide_base {
            self.toggle_hide(&base);
        }
        if diag_hide_archives {
            let mut n = 0;
            for base in &archive_bases {
                if !self.cfg.hidden.contains(base) {
                    self.cfg.hidden.push(base.clone());
                    n += 1;
                }
            }
            if n > 0 {
                self.cfg.save();
                self.toast(format!(
                    "Скрыто репозиториев: {n} (вернуть — фильтр «Скрытые»)"
                ));
            }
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
                        let (h, pi, s, n, tg) = self.cfg.import_curation(c);
                        self.cfg.save();
                        // The open Settings draft holds a pre-import
                        // snapshot; refresh it so Save can't undo this.
                        self.draft = self.cfg.clone();
                        self.toast(format!(
                            "Импортировано: скрытых +{h}, закреплённых +{pi}, статусов {s}, заметок {n}, с тегами {tg}"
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
        if prune_stores_click {
            self.do_prune_stores();
        }
        if cancel {
            self.settings_open = false;
        }
        if save {
            let old_dir = self.cfg.projects_dir.clone();
            let old_extra = self.cfg.extra_dirs.clone();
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
            } else if old_extra != self.cfg.extra_dirs {
                self.start_scan();
            } else if old_token != self.cfg.token {
                self.start_sync();
            }
            self.toast("Настройки сохранены");
        }
    }
}
