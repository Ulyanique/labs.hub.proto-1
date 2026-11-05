//! Window chrome: top bar, status bar and the log panel.

use super::*;

impl App {
    pub(crate) fn top_bar(&mut self, ctx: &egui::Context) {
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
        let mut run_scene: Option<String> = None;
        let mut preset_commit = false;
        let mut preset_del: Option<usize> = None;
        let mut stop_scene: Option<String> = None;
        let mut delete_scene: Option<String> = None;
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(7.0);
            // Wrapped rows: on narrow windows the controls flow onto
            // the next line instead of clipping off-screen.
            ui.horizontal_wrapped(|ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("LABS HUB").size(16.0).strong().color(C_TEXT));
                ui.add_space(16.0);
                let search_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .id(egui::Id::new("hub_search"))
                        .hint_text("Поиск проектов… (Ctrl+F)")
                        .desired_width(if ctx.screen_rect().width() < 900.0 {
                            120.0
                        } else {
                            210.0
                        }),
                );
                if search_resp.has_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    self.search.clear();
                }
                if ui
                    .button(RichText::new("По содержимому").size(11.5))
                    .on_hover_text("Полнотекстовый поиск по файлам локальных копий")
                    .clicked()
                {
                    self.content_open = true;
                }
                if ui
                    .button(RichText::new("Журнал").size(11.5))
                    .on_hover_text("Журнал активности: запуски, установки, обновления")
                    .clicked()
                {
                    self.journal_open = true;
                }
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
                // Saved filter presets ("smart collections"): a chip
                // applies the stored stack/status/tag combination.
                for (i, pr) in self.cfg.filter_presets.clone().iter().enumerate() {
                    let active = self.kind_filter.map(|k| k.label().to_string()) == pr.kind
                        && self.status_filter.map(|s| s.to_string()) == pr.status
                        && self.tag_filter == pr.tag;
                    let resp = ui.selectable_label(
                        active,
                        RichText::new(format!("★ {}", pr.name)).size(11.5),
                    );
                    if resp.clicked() {
                        self.kind_filter = pr
                            .kind
                            .as_deref()
                            .and_then(crate::project::Kind::from_label);
                        self.status_filter = match pr.status.as_deref() {
                            Some("work") => Some("work"),
                            Some("done") => Some("done"),
                            Some("dead") => Some("dead"),
                            _ => None,
                        };
                        self.tag_filter = pr.tag.clone();
                    }
                    resp.context_menu(|ui| {
                        if ui.button("Удалить пресет").clicked() {
                            preset_del = Some(i);
                            ui.close_menu();
                        }
                    });
                }
                match &mut self.preset_draft {
                    None => {
                        if ui
                            .button(RichText::new("＋ Фильтр").size(11.5))
                            .on_hover_text(
                                "Сохранить текущую комбинацию фильтров (стек/статус/тег) как пресет",
                            )
                            .clicked()
                        {
                            self.preset_draft = Some(String::new());
                        }
                    }
                    Some(text) => {
                        let resp = ui.add(
                            egui::TextEdit::singleline(text)
                                .hint_text("имя пресета")
                                .desired_width(110.0),
                        );
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            preset_commit = true;
                        }
                        if ui.button("OK").clicked() {
                            preset_commit = true;
                        }
                        if ui.button("×").clicked() {
                            self.preset_draft = None;
                        }
                    }
                }
                if preset_commit {
                    if let Some(name) = self.preset_draft.take() {
                        let name = name.trim().to_string();
                        if !name.is_empty() {
                            self.cfg.filter_presets.retain(|p| p.name != name);
                            self.cfg
                                .filter_presets
                                .push(crate::config::FilterPreset {
                                    name,
                                    kind: self.kind_filter.map(|k| k.label().to_string()),
                                    status: self.status_filter.map(|s| s.to_string()),
                                    tag: self.tag_filter.clone(),
                                });
                            self.cfg.save();
                        }
                    }
                }
                if let Some(i) = preset_del {
                    if i < self.cfg.filter_presets.len() {
                        self.cfg.filter_presets.remove(i);
                        self.cfg.save();
                    }
                }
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
                if !self.cfg.tags.is_empty() || self.tag_filter.is_some() {
                    ui.add_space(6.0);
                    let tag_text = match &self.tag_filter {
                        Some(t) => format!("#{t}"),
                        None => "Тег: все".to_string(),
                    };
                    egui::ComboBox::from_id_salt("tag_filter")
                        .selected_text(tag_text)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.tag_filter.is_none(), "Любой тег")
                                .clicked()
                            {
                                self.tag_filter = None;
                            }
                            let mut all: Vec<&String> =
                                self.cfg.tags.values().flatten().collect();
                            all.sort();
                            all.dedup();
                            for t in all {
                                if ui
                                    .selectable_label(
                                        self.tag_filter.as_deref() == Some(t.as_str()),
                                        format!("#{t}"),
                                    )
                                    .clicked()
                                {
                                    self.tag_filter = Some(t.clone());
                                }
                            }
                        });
                }
                if !self.cfg.scenes.is_empty() {
                    ui.menu_button(RichText::new("Сцены").size(11.5), |ui| {
                        for (name, members) in &self.cfg.scenes {
                            ui.horizontal(|ui| {
                                if ui
                                    .button(
                                        RichText::new(format!("▶ {name} ({})", members.len()))
                                            .size(11.5),
                                    )
                                    .on_hover_text("Запустить все проекты сцены")
                                    .clicked()
                                {
                                    run_scene = Some(name.clone());
                                    ui.close_menu();
                                }
                                if ui
                                    .button("■")
                                    .on_hover_text("Остановить серверы сцены")
                                    .clicked()
                                {
                                    stop_scene = Some(name.clone());
                                    ui.close_menu();
                                }
                                if ui
                                    .button("×")
                                    .on_hover_text("Удалить сцену")
                                    .clicked()
                                {
                                    delete_scene = Some(name.clone());
                                    ui.close_menu();
                                }
                            });
                        }
                        ui.separator();
                        ui.label(RichText::new("При старте хаба:").size(11.0).color(C_DIM));
                        if ui
                            .selectable_label(
                                self.cfg.startup_scene.is_empty(),
                                RichText::new("— ничего —").size(11.5),
                            )
                            .clicked()
                        {
                            self.cfg.startup_scene.clear();
                            self.cfg.save();
                            ui.close_menu();
                        }
                        for name in self.cfg.scenes.keys() {
                            if ui
                                .selectable_label(
                                    self.cfg.startup_scene == *name,
                                    RichText::new(name.as_str()).size(11.5),
                                )
                                .clicked()
                            {
                                self.cfg.startup_scene = name.clone();
                                self.cfg.save();
                                ui.close_menu();
                            }
                        }
                    });
                }
                {
                    let has_templates = self
                        .projects
                        .iter()
                        .any(|p| p.repo.as_ref().is_some_and(|r| r.is_template));
                    if has_templates
                        && ui
                            .button(RichText::new("Из шаблона…").size(11.5))
                            .on_hover_text("Создать новый репозиторий из шаблона на GitHub и скачать его")
                            .clicked()
                    {
                        self.template_open = true;
                    }
                }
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
        if let Some(name) = run_scene {
            self.run_scene(&name);
        }
        if let Some(name) = stop_scene {
            self.stop_scene(&name);
        }
        if let Some(name) = delete_scene {
            self.cfg.scenes.remove(&name);
            self.cfg.save();
            self.toast(format!("Сцена «{name}» удалена"));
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
        if let Some(err) = self.token_broken.clone() {
            egui::TopBottomPanel::top("token_broken").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Проблема с доступом к GitHub: {err} — синхронизация и загрузки на паузе{}",
                            if self.op_queue.is_empty() {
                                String::new()
                            } else {
                                format!(" (в очереди: {})", self.op_queue.len())
                            }
                        ))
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

    /// Bottom hairline status strip (ArtCraft-style): last check
    /// time on the left, collection counters on the right.
    pub(crate) fn status_bar(&self, ctx: &egui::Context) {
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
                    if self.offline || !self.op_queue.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "НЕТ СЕТИ · В ОЧЕРЕДИ: {}   ",
                                self.op_queue.len()
                            ))
                            .size(9.5)
                            .color(C_AMBER),
                        );
                    }
                });
            });
            ui.add_space(3.0);
        });
    }

    pub(crate) fn log_panel(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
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
        let logs_lines: Vec<String> = match self.logs.get(&id) {
            Some(b) => match b.lock() {
                Ok(g) => g.iter().cloned().collect(),
                Err(_) => Vec::new(),
            },
            None => Vec::new(),
        };
        let logs_text = logs_lines.join("\n");

        let mut close = false;
        let mut clear = false;
        let mut copy = false;
        let mut save = false;
        let mut toggle_errors = false;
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
                    ui.add(
                        egui::TextEdit::singleline(&mut self.log_find)
                            .hint_text("Найти в логе…")
                            .desired_width(150.0),
                    );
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
                        if ui
                            .selectable_label(
                                self.log_errors_only,
                                RichText::new("Только ошибки").size(11.5),
                            )
                            .clicked()
                        {
                            toggle_errors = true;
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
                let find = self.log_find.trim().to_lowercase();
                egui::ScrollArea::both()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Per-line labels so error lines can stand out
                        // (and be filtered to); was one joined label.
                        let mut shown = 0usize;
                        for line in &logs_lines {
                            let kind = crate::runner::log_line_kind(line);
                            if self.log_errors_only && kind != crate::runner::LogKind::Error {
                                continue;
                            }
                            if !find.is_empty() && !line.to_lowercase().contains(&find) {
                                continue;
                            }
                            shown += 1;
                            let color = match kind {
                                crate::runner::LogKind::Error => C_RED,
                                crate::runner::LogKind::Warn => C_AMBER,
                                crate::runner::LogKind::Normal => Color32::from_rgb(190, 195, 205),
                            };
                            ui.add(egui::Label::new(
                                RichText::new(line.as_str())
                                    .monospace()
                                    .size(12.0)
                                    .color(color),
                            ));
                        }
                        if shown == 0 {
                            ui.label(
                                RichText::new(if !find.is_empty() {
                                    "Совпадений нет"
                                } else if self.log_errors_only {
                                    "Ошибок в логе нет"
                                } else {
                                    "Лог пуст"
                                })
                                .size(12.0)
                                .color(C_DIM),
                            );
                        }
                    });
            });
        if toggle_errors {
            self.log_errors_only = !self.log_errors_only;
        }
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
}
