//! Copy comparison: numstat summary and per-file diffs.

use super::*;

impl App {
    /// Remember an applied update for the «Что нового» digest
    /// (newest first, one entry per copy).
    pub(crate) fn compare_pick(&mut self, id: &str) {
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

    pub(crate) fn start_compare(&mut self, a: &str, b: &str) {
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

    pub(crate) fn spawn_diff_text(&mut self, a: &str, b: &str, file: String) {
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

    /// Copy comparison: per-file +/- counts of B relative to A.
    pub(crate) fn compare_window(&mut self, ctx: &egui::Context) {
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
}
