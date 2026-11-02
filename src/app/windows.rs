//! Modal windows: README, notes, servers, digest, wizard, delete.

use super::*;

impl App {
    /// Open the README viewer: local file first, GitHub as fallback.
    pub(crate) fn do_show_readme(&mut self, id: &str) {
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

    /// Built-in README viewer (lightweight markdown rendering).
    pub(crate) fn readme_window(&mut self, ctx: &egui::Context) {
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
    pub(crate) fn welcome_window(&mut self, ctx: &egui::Context) {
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

    pub(crate) fn finish_welcome(&mut self, apply: bool) {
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

    /// Full-text search across the files of local copies: query in,
    /// grouped file hits out; a group header click opens the project.
    pub(crate) fn content_search_window(&mut self, ctx: &egui::Context) {
        if !self.content_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.content_open = false;
            return;
        }
        ctx.memory_mut(|m| {
            let id = egui::Id::new("content_search");
            if m.focused() != Some(id) {
                m.request_focus(id);
            }
        });
        let mut run = false;
        let mut close = false;
        let mut open_base: Option<String> = None;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("content_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("content_search"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 640.0));
                    ui.set_max_width(dialog_w(ctx, 640.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Поиск по содержимому файлов")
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
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.content_query)
                                .id(egui::Id::new("content_search"))
                                .hint_text("Текст в файлах локальных копий…")
                                .desired_width(420.0),
                        );
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            run = true;
                        }
                        if ui
                            .add_enabled(
                                !self.content_busy,
                                egui::Button::new(if self.content_busy {
                                    "Ищу…"
                                } else {
                                    "Найти"
                                }),
                            )
                            .clicked()
                        {
                            run = true;
                        }
                    });
                    ui.add_space(4.0);
                    if self.content_busy {
                        ui.label(RichText::new("Ищу…").size(11.5).color(C_DIM));
                    } else if !self.content_done_query.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "По запросу «{}»: {} в содержимом, {} в именах файлов",
                                self.content_done_query,
                                self.content_hits.len(),
                                self.content_name_hits.len()
                            ))
                            .size(11.5)
                            .color(C_DIM),
                        );
                    }
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .max_height(dialog_scroll_h(ctx, 420.0))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            // Filename matches first: exact navigation.
                            let q_low = self.content_done_query.to_lowercase();
                            if !self.content_name_hits.is_empty() {
                                ui.label(
                                    RichText::new("ИМЕНА ФАЙЛОВ")
                                        .size(9.5)
                                        .strong()
                                        .color(C_DIM),
                                );
                                for (nth, (id, rel)) in self.content_name_hits.iter().enumerate() {
                                    if nth >= 50 {
                                        ui.label(
                                            RichText::new(format!(
                                                "…и ещё {}",
                                                self.content_name_hits.len() - 50
                                            ))
                                            .size(11.0)
                                            .color(C_DIM),
                                        );
                                        break;
                                    }
                                    let (name, base) = match self.project(id) {
                                        Some(pr) => (pr.name.clone(), base_of_project(pr)),
                                        None => (id.clone(), id.clone()),
                                    };
                                    let mut job = hit_job("", rel, &q_low, false);
                                    job.append(
                                        &format!("  · {name}"),
                                        0.0,
                                        egui::TextFormat {
                                            font_id: FontId::monospace(11.0),
                                            color: C_DIM,
                                            ..Default::default()
                                        },
                                    );
                                    if ui
                                        .add(egui::Label::new(job).sense(egui::Sense::click()))
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .clicked()
                                    {
                                        open_base = Some(base);
                                    }
                                }
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("СОДЕРЖИМОЕ").size(9.5).strong().color(C_DIM),
                                );
                            }
                            let mut last_id: Option<&str> = None;
                            for (id, hit) in &self.content_hits {
                                if last_id != Some(id.as_str()) {
                                    last_id = Some(id.as_str());
                                    let (name, base) = match self.project(id) {
                                        Some(pr) => (pr.name.clone(), base_of_project(pr)),
                                        None => (id.clone(), id.clone()),
                                    };
                                    if ui
                                        .button(
                                            RichText::new(name).size(12.0).strong().color(C_TEXT),
                                        )
                                        .on_hover_text("Открыть проект")
                                        .clicked()
                                    {
                                        open_base = Some(base);
                                    }
                                }
                                ui.add(egui::Label::new(hit_job(
                                    &format!("{}:{}  ", hit.file, hit.line),
                                    &hit.text,
                                    &q_low,
                                    true,
                                )));
                            }
                            if !self.content_busy
                                && !self.content_done_query.is_empty()
                                && self.content_hits.is_empty()
                                && self.content_name_hits.is_empty()
                            {
                                ui.label(
                                    RichText::new("Ничего не найдено").size(12.0).color(C_DIM),
                                );
                            }
                        });
                });
            });
        if close {
            self.content_open = false;
            return;
        }
        if let Some(base) = open_base {
            self.content_open = false;
            self.execute(Action::EnterProject(base));
            return;
        }
        if run {
            let q = self.content_query.trim().to_string();
            if !q.is_empty() && !self.content_busy {
                let roots: Vec<(String, PathBuf)> = self
                    .projects
                    .iter()
                    .filter(|p| p.is_local())
                    .filter_map(|p| p.path.clone().map(|path| (p.id.clone(), path)))
                    .collect();
                self.content_busy = true;
                self.spawn(move |tx, ctx| {
                    let hits = crate::util::search_in_files(&roots, &q, 5, 200);
                    let name_hits = crate::util::search_filenames(&roots, &q, 10, 100);
                    send(
                        &tx,
                        &ctx,
                        Msg::ContentSearchDone {
                            query: q,
                            hits,
                            name_hits,
                        },
                    );
                });
            }
        }
    }

    /// "Create from template" dialog: pick a template repo, name
    /// the new one; generation + clone run in the background and
    /// the new project's page opens when the clone lands.
    pub(crate) fn template_window(&mut self, ctx: &egui::Context) {
        if !self.template_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.template_open = false;
            return;
        }
        // Template repos among everything we know (dedup by full name).
        let templates: Vec<String> = {
            let mut seen = std::collections::HashSet::new();
            let mut v: Vec<String> = Vec::new();
            for p in &self.projects {
                if let Some(r) = &p.repo {
                    if r.is_template && seen.insert(r.full_name.clone()) {
                        v.push(r.full_name.clone());
                    }
                }
            }
            v.sort();
            v
        };
        let mut create = false;
        let mut close = false;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("template_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("template_create"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 520.0));
                    ui.set_max_width(dialog_w(ctx, 520.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Новый прототип из шаблона")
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
                        RichText::new("GitHub создаст репозиторий из шаблона, хаб сразу скачает его в папку проектов и откроет страницу.")
                            .size(11.5)
                            .color(C_DIM),
                    );
                    ui.add_space(8.0);
                    ui.label(RichText::new("Шаблон").size(11.0).strong().color(C_DIM));
                    egui::ComboBox::from_id_salt("template_pick")
                        .selected_text(
                            self.template_pick.as_deref().unwrap_or("— выберите шаблон —"),
                        )
                        .width(330.0)
                        .show_ui(ui, |ui| {
                            for full in &templates {
                                if ui
                                    .selectable_label(
                                        self.template_pick.as_deref() == Some(full.as_str()),
                                        full,
                                    )
                                    .clicked()
                                {
                                    self.template_pick = Some(full.clone());
                                }
                            }
                        });
                    if templates.is_empty() {
                        ui.label(
                            RichText::new("Шаблонных репозиториев не видно: отметьте репозиторий шаблоном в его настройках на GitHub — после синхронизации появится здесь.")
                                .size(11.0)
                                .color(C_DIM),
                        );
                    }
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Имя нового репозитория").size(11.0).strong().color(C_DIM),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.template_name)
                            .hint_text("my-new-proto")
                            .desired_width(330.0),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Владелец (пусто = ваш аккаунт)")
                            .size(11.0)
                            .strong()
                            .color(C_DIM),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut self.template_owner)
                            .hint_text("логин или организация")
                            .desired_width(330.0),
                    );
                    ui.add_space(6.0);
                    ui.checkbox(&mut self.template_private, "Приватный репозиторий");
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !self.template_busy,
                                egui::Button::new(if self.template_busy {
                                    "Создаю…"
                                } else {
                                    "Создать и скачать"
                                }),
                            )
                            .clicked()
                        {
                            create = true;
                        }
                        if ui.button("Отмена").clicked() {
                            close = true;
                        }
                    });
                });
            });
        if close {
            self.template_open = false;
            return;
        }
        if create {
            let name = self.template_name.trim().to_string();
            if !crate::util::valid_repo_name(&name) {
                self.toast("Имя репозитория: латиница, цифры, . _ - (1–100 символов, не с точки)");
            } else if self.template_pick.is_none() {
                self.toast("Выберите шаблон");
            } else if self.cfg.token.is_empty() {
                self.toast("Нужен GitHub-токен в настройках");
            } else {
                self.template_open = false;
                self.do_create_from_template();
            }
        }
    }

    /// Activity journal: persistent event log (launches, crashes,
    /// installs, clones, updates), newest first, day-grouped.
    pub(crate) fn journal_window(&mut self, ctx: &egui::Context) {
        if !self.journal_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.journal_open = false;
            return;
        }
        if self.journal_dirty {
            self.journal_dirty = false;
            self.journal_events = crate::util::journal_load(&crate::config::journal_path());
        }
        let mut close = false;
        let mut open_base: Option<String> = None;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("journal_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("journal"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 640.0));
                    ui.set_max_width(dialog_w(ctx, 640.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Журнал активности")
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
                    ui.add(
                        egui::TextEdit::singleline(&mut self.journal_filter)
                            .hint_text("Фильтр: проект или текст…")
                            .desired_width(320.0),
                    );
                    ui.add_space(6.0);
                    let f = self.journal_filter.trim().to_lowercase();
                    egui::ScrollArea::vertical()
                        .max_height(dialog_scroll_h(ctx, 460.0))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mut last_day = String::new();
                            let mut shown = 0usize;
                            for ev in self.journal_events.iter().rev().take(300) {
                                let (name, base) =
                                    match self.projects.iter().find(|p| p.id == ev.project) {
                                        Some(p) => (p.name.clone(), base_of_project(p)),
                                        None => (ev.project.clone(), ev.project.clone()),
                                    };
                                if !f.is_empty()
                                    && !name.to_lowercase().contains(&f)
                                    && !ev.msg.to_lowercase().contains(&f)
                                {
                                    continue;
                                }
                                shown += 1;
                                let day = crate::util::date_stamp(ev.ts);
                                if day != last_day {
                                    ui.label(
                                        RichText::new(day_header(&day))
                                            .size(11.0)
                                            .strong()
                                            .color(C_DIM),
                                    );
                                    last_day = day;
                                }
                                ui.horizontal(|ui| {
                                    let (label, color) = kind_label_color(ev.kind);
                                    ui.label(
                                        RichText::new(clock_hm(ev.ts))
                                            .monospace()
                                            .size(11.0)
                                            .color(C_DIM),
                                    );
                                    if ev.project.is_empty() {
                                        ui.label(
                                            RichText::new("Labs Hub").size(11.5).color(C_TEXT),
                                        );
                                    } else if ui
                                        .button(RichText::new(&name).size(11.5))
                                        .on_hover_text("Открыть проект")
                                        .clicked()
                                    {
                                        open_base = Some(base.clone());
                                    }
                                    ui.label(RichText::new(label).size(11.0).color(color));
                                    if !ev.msg.is_empty() {
                                        ui.label(RichText::new(&ev.msg).size(11.0).color(C_DIM));
                                    }
                                });
                            }
                            if shown == 0 {
                                ui.label(
                                    RichText::new(if self.journal_events.is_empty() {
                                        "Журнал пуст"
                                    } else {
                                        "Ничего не находится"
                                    })
                                    .size(12.0)
                                    .color(C_DIM),
                                );
                            }
                        });
                });
            });
        if close {
            self.journal_open = false;
            return;
        }
        if let Some(base) = open_base {
            self.journal_open = false;
            self.execute(Action::EnterProject(base));
        }
    }

    /// Command palette (Ctrl+K): jump to a project or fire a global
    /// action by typing. Enter/click runs, arrows move, Esc closes.
    pub(crate) fn palette_window(&mut self, ctx: &egui::Context) {
        if !self.palette_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.palette_open = false;
            return;
        }
        enum Pick {
            Project(String),
            Sync,
            StopAll,
            Disk,
            Servers,
            WhatsNew,
            Settings,
            Content,
        }
        let q = self.palette_query.trim().to_lowercase();
        let mut items: Vec<(String, Pick)> = Vec::new();
        let act = |label: &str| q.is_empty() || label.to_lowercase().contains(&q);
        if act("синхронизировать сейчас") {
            items.push(("Синхронизировать сейчас".to_string(), Pick::Sync));
        }
        if !self.running.is_empty() && act("остановить все серверы") {
            items.push(("Остановить все серверы".to_string(), Pick::StopAll));
        }
        if act("диск") {
            items.push(("Диск: размеры и очистка".to_string(), Pick::Disk));
        }
        if act("серверы") {
            items.push(("Серверы: обзор запущенных".to_string(), Pick::Servers));
        }
        if act("что нового") {
            items.push(("Что нового".to_string(), Pick::WhatsNew));
        }
        if act("поиск по содержимому") {
            items.push(("Поиск по содержимому файлов…".to_string(), Pick::Content));
        }
        if act("настройки") {
            items.push(("Настройки…".to_string(), Pick::Settings));
        }
        // Projects: fuzzy by base; empty query = most recently run first.
        let running_bases: std::collections::HashSet<String> = self
            .running
            .keys()
            .filter_map(|id| self.project(id).map(base_of_project))
            .collect();
        let mut recent: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
        for pr in &self.projects {
            if let Some(ts) = self.cfg.recent_runs.get(&pr.id) {
                let e = recent.entry(base_of_project(pr)).or_insert(0);
                *e = (*e).max(*ts);
            }
        }
        let mut scored: Vec<(i64, String, usize)> = Vec::new();
        for (base, _rep, copies) in self.repo_groups() {
            if self.cfg.hidden.contains(&base) {
                continue;
            }
            let s = if q.is_empty() {
                Some(recent.get(&base).copied().unwrap_or(0))
            } else {
                crate::util::fuzzy_score(&q, &base)
            };
            if let Some(s) = s {
                scored.push((s, base, copies));
            }
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, base, copies) in scored.into_iter().take(12) {
            let mut label = base.clone();
            if running_bases.contains(&base) {
                label.push_str("  ●");
            }
            if copies > 0 {
                label.push_str(&format!("  · копий: {copies}"));
            } else {
                label.push_str("  · облако");
            }
            items.push((label, Pick::Project(base)));
        }
        if self.palette_sel >= items.len() {
            self.palette_sel = items.len().saturating_sub(1);
        }
        let (mut up, mut down, mut enter) = (false, false, false);
        ctx.input(|i| {
            up = i.key_pressed(egui::Key::ArrowUp);
            down = i.key_pressed(egui::Key::ArrowDown);
            enter = i.key_pressed(egui::Key::Enter);
        });
        if down && self.palette_sel + 1 < items.len() {
            self.palette_sel += 1;
        }
        if up && self.palette_sel > 0 {
            self.palette_sel -= 1;
        }
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("palette_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("palette"))
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 90.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 560.0));
                    ui.set_max_width(dialog_w(ctx, 560.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.palette_query)
                            .id(egui::Id::new("palette_search"))
                            .hint_text("Проект или действие…")
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(6.0);
                    if items.is_empty() {
                        ui.label(RichText::new("Ничего не находится").size(12.0).color(C_DIM));
                    }
                    for (i, (label, _)) in items.iter().enumerate() {
                        if ui
                            .selectable_label(
                                i == self.palette_sel,
                                RichText::new(label).size(12.5),
                            )
                            .clicked()
                        {
                            self.palette_sel = i;
                            enter = true;
                        }
                    }
                });
            });
        let chosen = if enter {
            items.into_iter().nth(self.palette_sel).map(|(_, p)| p)
        } else {
            None
        };
        if let Some(pick) = chosen {
            self.palette_open = false;
            self.palette_query.clear();
            self.palette_sel = 0;
            match pick {
                Pick::Project(base) => self.execute(Action::EnterProject(base)),
                Pick::Sync => self.start_sync(),
                Pick::StopAll => {
                    let ids: Vec<String> = self.running.keys().cloned().collect();
                    let n = ids.len();
                    for id in ids {
                        self.do_stop(&id);
                    }
                    self.toast(format!("Остановлено серверов: {n}"));
                }
                Pick::Disk => self.disk_open = true,
                Pick::Servers => self.servers_open = true,
                Pick::WhatsNew => self.whatsnew_open = true,
                Pick::Settings => {
                    self.draft = self.cfg.clone();
                    self.settings_open = true;
                }
                Pick::Content => self.content_open = true,
            }
        }
    }

    /// Local run-override editor: machine-local run/install/port/env
    /// for one repository, stored in the hub config (never in the repo).
    pub(crate) fn override_window(&mut self, ctx: &egui::Context) {
        let Some((base, _)) = self.override_edit.clone() else {
            return;
        };
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.override_edit = None;
            return;
        }
        let mut save = false;
        let mut reset = false;
        let mut cancel = false;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("override_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("override_edit"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 520.0));
                    ui.set_max_width(dialog_w(ctx, 520.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Локальный запуск — {base}"))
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
                        RichText::new("Хранится только в конфиге хаба на этой машине и перекрывает hub.json поле за полем. В репозиторий не попадает; пустые поля = как обычно.")
                            .size(11.5)
                            .color(C_DIM),
                    );
                    ui.add_space(8.0);
                    if let Some((_, d)) = &mut self.override_edit {
                        ui.label(
                            RichText::new("Команда запуска").size(11.0).strong().color(C_DIM),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut d.run)
                                .hint_text("например: npm run dev -- --host")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Команда установки").size(11.0).strong().color(C_DIM),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut d.install)
                                .hint_text("например: pnpm install --frozen-lockfile")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Порт (пусто = авто)").size(11.0).strong().color(C_DIM),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut d.port)
                                .hint_text("5173")
                                .desired_width(120.0),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Переменные окружения (КЛЮЧ=значение, по строке)")
                                .size(11.0)
                                .strong()
                                .color(C_DIM),
                        );
                        ui.add(
                            egui::TextEdit::multiline(&mut d.env)
                                .desired_rows(3)
                                .desired_width(f32::INFINITY),
                        );
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Сохранить").clicked() {
                            save = true;
                        }
                        if ui.button("Сбросить всё").clicked() {
                            reset = true;
                        }
                        if ui.button("Отмена").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if cancel {
            self.override_edit = None;
            return;
        }
        if reset {
            self.cfg.overrides.remove(&base);
            self.cfg.save();
            self.override_edit = None;
            self.toast("Локальные настройки запуска сброшены");
            return;
        }
        if save {
            let Some((_, d)) = self.override_edit.take() else {
                return;
            };
            let port: Option<u16> = {
                let t = d.port.trim();
                if t.is_empty() {
                    None
                } else {
                    match t.parse::<u16>() {
                        Ok(p) => Some(p),
                        Err(_) => {
                            self.toast("Порт должен быть числом 0–65535");
                            self.override_edit = Some((base, d));
                            return;
                        }
                    }
                }
            };
            let env = match crate::config::parse_env_lines(&d.env) {
                Ok(m) => m,
                Err(line) => {
                    self.toast(format!("Строка env без '=': {line}"));
                    self.override_edit = Some((base, d));
                    return;
                }
            };
            let ov = crate::config::RunOverride {
                run: Some(d.run.trim().to_string()).filter(|s| !s.is_empty()),
                install: Some(d.install.trim().to_string()).filter(|s| !s.is_empty()),
                port,
                env,
            };
            if ov.run.is_none() && ov.install.is_none() && ov.port.is_none() && ov.env.is_empty() {
                self.cfg.overrides.remove(&base);
            } else {
                self.cfg.overrides.insert(base, ov);
            }
            self.cfg.save();
            self.toast("Локальные настройки запуска сохранены");
        }
    }

    pub(crate) fn note_window(&mut self, ctx: &egui::Context) {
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
    pub(crate) fn servers_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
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
    pub(crate) fn whatsnew_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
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

    pub(crate) fn delete_window(&mut self, ctx: &egui::Context) {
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
}

/// One result line as a text job: dim prefix, then the text with
/// case-insensitive query matches tinted blue. Match offsets come
/// from the lowercased copy, so segments are only used when they
/// land on char boundaries of the original (else: plain line).
fn hit_job(prefix: &str, text: &str, q_low: &str, dim_text: bool) -> egui::text::LayoutJob {
    let font = FontId::monospace(11.0);
    let mut job = egui::text::LayoutJob::default();
    if !prefix.is_empty() {
        job.append(
            prefix,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: C_DIM,
                ..Default::default()
            },
        );
    }
    let base = if dim_text {
        C_DIM
    } else {
        Color32::from_rgb(190, 195, 205)
    };
    let plain = |job: &mut egui::text::LayoutJob| {
        job.append(
            text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: base,
                ..Default::default()
            },
        );
    };
    if q_low.is_empty() {
        plain(&mut job);
        return job;
    }
    let lower = text.to_lowercase();
    let mut marks: Vec<(usize, usize)> = Vec::new();
    let mut from = 0usize;
    while let Some(pos) = lower[from..].find(q_low) {
        let start = from + pos;
        marks.push((start, start + q_low.len()));
        from = start + q_low.len();
    }
    if marks
        .iter()
        .any(|(s, e)| !text.is_char_boundary(*s) || !text.is_char_boundary(*e))
    {
        plain(&mut job);
        return job;
    }
    let mut i = 0usize;
    for (s, e) in marks {
        if s > i {
            job.append(
                &text[i..s],
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color: base,
                    ..Default::default()
                },
            );
        }
        job.append(
            &text[s..e],
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: C_BLUE,
                ..Default::default()
            },
        );
        i = e;
    }
    if i < text.len() {
        job.append(
            &text[i..],
            0.0,
            egui::TextFormat {
                font_id: font,
                color: base,
                ..Default::default()
            },
        );
    }
    job
}

fn kind_label_color(kind: crate::util::JournalKind) -> (&'static str, Color32) {
    use crate::util::JournalKind::*;
    match kind {
        RunStarted => ("запуск", C_GREEN),
        RunExited => ("остановился", C_DIM),
        RunFailed => ("упал", C_RED),
        Installed => ("установлен", C_BLUE),
        InstallFailed => ("установка не удалась", C_RED),
        Cloned => ("скачан", C_BLUE),
        CloneFailed => ("клон не удался", C_RED),
        Updated => ("обновлён", C_BLUE),
        UpdateApplied => ("самообновление", C_AMBER),
    }
}

/// "20251101" -> "01.11.2025" for journal day headers.
fn day_header(stamp: &str) -> String {
    if stamp.len() == 8 {
        format!("{}.{}.{}", &stamp[6..8], &stamp[4..6], &stamp[0..4])
    } else {
        stamp.to_string()
    }
}

/// "HH:MM" (UTC) for a unix timestamp.
fn clock_hm(ts: i64) -> String {
    let s = ts.rem_euclid(86_400);
    format!("{:02}:{:02}", s / 3600, (s % 3600) / 60)
}
