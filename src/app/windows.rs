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
