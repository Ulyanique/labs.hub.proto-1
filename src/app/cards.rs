//! Gallery card + list-row painting (pure egui painter code).

use super::*;

pub(crate) struct CardInfo<'a> {
    pub(crate) tex: Option<(egui::TextureId, Vec2)>,
    pub(crate) running: bool,
    pub(crate) url: Option<&'a str>,
    pub(crate) port: Option<u16>,
    /// Title override (repo base name in the gallery, branch name
    /// on the project page). Falls back to the project name.
    pub(crate) title: Option<&'a str>,
    /// Some(base) on gallery repo cards: a click enters the project
    /// page instead of running (a small ▶ button still runs directly).
    pub(crate) enter: Option<&'a str>,
    /// Installed local copies in this repo group (gallery badge).
    pub(crate) copies: usize,
    /// Preformatted newest-commit age ("3 дн.") when known.
    pub(crate) age: Option<&'a str>,
    /// Preformatted folder size ("1,2 ГБ") when measured.
    pub(crate) size: Option<&'a str>,
    /// This copy's branch was deleted on the remote.
    pub(crate) gone: bool,
    /// Repository pinned to the top of the gallery.
    pub(crate) pinned: bool,
    /// Commits the upstream has that this copy (group) lacks.
    pub(crate) behind: usize,
    /// Behind AND dirty: auto-update cannot fix it by itself.
    pub(crate) behind_dirty: bool,
    /// Id of the copy whose last run/install failed (this copy, or
    /// the first failed copy of the group): red «ошибка» chip, a
    /// click on it opens that copy's log.
    pub(crate) failed_id: Option<&'a str>,
    /// Repository hidden from the gallery (menu label flips).
    pub(crate) hidden: bool,
    /// Repository archived on GitHub (dimmed, «архив» in the sub-line).
    pub(crate) archived: bool,
    /// Dependencies stale after a lockfile moved («зависимости» pill;
    /// the next run reinstalls first).
    pub(crate) deps_stale: bool,
    /// Context-menu comparison item label (local git copies only).
    pub(crate) compare_label: Option<&'a str>,
    /// User triage status key of this repository ("work"/"done"/"dead").
    pub(crate) status: Option<&'a str>,
    /// Repositories in this name family, this one included.
    pub(crate) family: usize,
    /// A local copy of this group has no matching GitHub repo.
    pub(crate) missing_gh: bool,
    /// Cell width in points (fluid in the gallery grid).
    pub(crate) cell_w: f32,
    /// Cell height in points (the gallery adapts it to the width).
    pub(crate) cell_h: f32,
    pub(crate) time: f64,
    /// Preformatted user tags ("#ui #parser") for the sub-line.
    pub(crate) tag_line: Option<&'a str>,
    /// Keyboard selection ring (arrows + Enter in the gallery).
    pub(crate) selected: bool,
    /// In the multi-selection set (bulk actions).
    pub(crate) in_multi: bool,
    /// Ready-to-run inference for this copy (Some(Ready)/NeedsInstall/
    /// MissingTools from metadata); None = not inferable (cloud/custom).
    pub(crate) readiness: Option<crate::project::Readiness>,
}

/// Card for a branch that has no local copy yet (project page).
/// No preview — just the branch name. A click only SELECTS the
/// branch; downloading happens via the explicit button that
/// appears on the selected card (nothing loads on a stray click).
#[allow(clippy::too_many_arguments)]
pub(crate) fn ghost_branch_card(
    ui: &mut egui::Ui,
    anchor_id: &str,
    branch: &str,
    cloud: bool,
    run_after: bool,
    selected: bool,
    size_hint: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(CARD_W, CARD_H), Sense::click());
    let hovered = resp.hovered();
    let painter = ui.painter();

    painter.rect_filled(rect, Rounding::ZERO, C_CARD);
    let prev = Rect::from_min_size(
        rect.min + Vec2::new(1.0, 1.0),
        Vec2::new(CARD_W - 2.0, PREVIEW_H),
    );
    painter.text(
        prev.center(),
        Align2::CENTER_CENTER,
        if selected {
            "выбрана"
        } else if hovered {
            "клик — выбрать ветку"
        } else {
            "не установлена"
        },
        FontId::proportional(12.5),
        if hovered { C_TEXT } else { C_DIM },
    );
    painter.line_segment(
        [
            Pos2::new(rect.left() + 1.0, prev.bottom()),
            Pos2::new(rect.right() - 1.0, prev.bottom()),
        ],
        Stroke::new(1.0_f32, C_BORDER),
    );
    let border = if hovered { C_BORDER_HOVER } else { C_BORDER };
    painter.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, border));

    let name_font = FontId::proportional(14.5);
    let name = fit(painter, branch, &name_font, CARD_W - 40.0);
    painter.text(
        Pos2::new(rect.left() + 12.0, prev.bottom() + 10.0),
        Align2::LEFT_TOP,
        name.as_str(),
        name_font,
        C_DIM,
    );
    let subline = if cloud {
        match size_hint {
            Some(s) => format!("ветка на GitHub · не скачан · размер ≈ {s}"),
            None => "ветка на GitHub · репозиторий не скачан".to_string(),
        }
    } else {
        "ветка · нет локальной копии".to_string()
    };
    painter.text(
        Pos2::new(rect.left() + 26.0, prev.bottom() + 34.0),
        Align2::LEFT_TOP,
        subline.as_str(),
        FontId::proportional(11.5),
        C_DIM,
    );

    // Downloads happen only on the explicit button below: a plain
    // click merely selects the branch (and keeps the selection).
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() && !selected {
        actions.push(Action::SelectGhost(
            anchor_id.to_string(),
            branch.to_string(),
        ));
    }
    if selected {
        painter.rect_stroke(rect, Rounding::ZERO, Stroke::new(1.0_f32, C_BLUE));
        let btn = Rect::from_min_max(
            Pos2::new(rect.left() + 12.0, rect.bottom() - 41.0),
            Pos2::new(rect.right() - 12.0, rect.bottom() - 13.0),
        );
        let bresp = ui.interact(
            btn,
            ui.id().with(("ghost_dl", anchor_id, branch)),
            Sense::click(),
        );
        painter.rect_filled(
            btn,
            Rounding::ZERO,
            if bresp.hovered() {
                C_CARD_HOVER
            } else {
                C_CARD
            },
        );
        painter.rect_stroke(btn, Rounding::ZERO, Stroke::new(1.0_f32, C_BORDER_HOVER));
        let label = if cloud {
            "СКАЧАТЬ РЕПОЗИТОРИЙ И ВЕТКУ"
        } else if run_after {
            "СКАЧАТЬ КОПИЮ И ЗАПУСТИТЬ"
        } else {
            "СКАЧАТЬ КОПИЮ ВЕТКИ"
        };
        painter.text(
            btn.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(11.0),
            C_TEXT,
        );
        let bresp = bresp.on_hover_cursor(egui::CursorIcon::PointingHand);
        if bresp.clicked() {
            if cloud {
                actions.push(Action::CloneBranch(
                    anchor_id.to_string(),
                    branch.to_string(),
                ));
            } else {
                actions.push(Action::OpenBranch(
                    anchor_id.to_string(),
                    branch.to_string(),
                ));
            }
        }
    }
}

/// Pre-computed display data for one compact gallery row.
pub(crate) struct RowInfo<'a> {
    pub(crate) base: &'a str,
    pub(crate) running: bool,
    pub(crate) url: Option<&'a str>,
    pub(crate) port: Option<u16>,
    pub(crate) behind: usize,
    pub(crate) behind_dirty: bool,
    pub(crate) failed: bool,
    pub(crate) deps_stale: bool,
    pub(crate) status: Option<&'a str>,
    pub(crate) pinned: bool,
    pub(crate) hidden: bool,
    pub(crate) archived: bool,
    pub(crate) copies: usize,
    pub(crate) family: usize,
    pub(crate) missing_gh: bool,
    pub(crate) age: Option<&'a str>,
    pub(crate) size: Option<&'a str>,
    /// Keyboard selection highlight (arrows + Enter in the gallery).
    pub(crate) selected: bool,
    /// In the multi-selection set (bulk actions).
    pub(crate) in_multi: bool,
}

pub(crate) fn row_paint(ui: &mut egui::Ui, p: &Project, info: RowInfo, actions: &mut Vec<Action>) {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new((ui.available_width() - 14.0).max(160.0), 34.0),
        Sense::click(),
    );
    let hovered = resp.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, Rounding::ZERO, C_CARD_HOVER);
    }
    if info.selected {
        // Keyboard selection: filled row + blue left edge.
        painter.rect_filled(rect, Rounding::ZERO, C_CARD_HOVER);
        painter.rect_filled(
            Rect::from_min_max(rect.min, Pos2::new(rect.left() + 3.0, rect.bottom())),
            Rounding::ZERO,
            C_BLUE,
        );
    }
    if info.in_multi && !info.selected {
        // Multi-select: amber left edge (blue keyboard edge wins).
        painter.rect_filled(
            Rect::from_min_max(rect.min, Pos2::new(rect.left() + 3.0, rect.bottom())),
            Rounding::ZERO,
            C_AMBER,
        );
    }
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0_f32, C_BORDER),
    );
    let mid_y = rect.center().y;
    // Run/stop quick zone on the right (local copies only).
    let zone = Rect::from_min_size(
        Pos2::new(rect.right() - 38.0, rect.top() + 4.0),
        Vec2::splat(26.0),
    );
    let show_zone = info.running || p.is_local();
    if show_zone {
        painter.rect_filled(
            zone,
            Rounding::same(5.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, 14),
        );
        painter.text(
            zone.center(),
            Align2::CENTER_CENTER,
            if info.running { "■" } else { "▶" },
            FontId::proportional(11.0),
            C_TEXT,
        );
    }
    let limit = if show_zone {
        zone.left() - 8.0
    } else {
        rect.right() - 10.0
    };
    let mut x = rect.left() + 10.0;
    if info.pinned {
        painter.circle_filled(Pos2::new(x + 3.0, mid_y), 3.2, C_AMBER);
        x += 12.0;
    }
    if let Some(key) = info.status {
        painter.circle_filled(Pos2::new(x + 3.0, mid_y), 3.4, status_color(key));
        x += 12.0;
    }
    let dim_font = FontId::proportional(11.5);
    let seg = |x: &mut f32, text: &str, color: Color32, font: &FontId| {
        let g = painter.layout_no_wrap(text.to_string(), font.clone(), color);
        let w = g.size().x;
        if *x + w <= limit {
            let y = mid_y - g.size().y / 2.0;
            painter.galley(Pos2::new(*x, y), g, color);
            *x += w + 10.0;
        }
    };
    let name_font = FontId::proportional(13.0);
    let name_color = if !p.is_local() || info.archived || info.status == Some("dead") {
        C_DIM
    } else {
        C_TEXT
    };
    let name = fit(
        painter,
        info.base,
        &name_font,
        (limit - x - 150.0).max(80.0),
    );
    seg(&mut x, &name, name_color, &name_font);
    seg(&mut x, &p.display_language(), C_DIM, &dim_font);
    if info.running {
        let where_ = match (info.url, info.port) {
            (Some(u), _) => u
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .to_string(),
            (_, Some(port)) => format!(":{port}"),
            _ => "запуск…".to_string(),
        };
        seg(&mut x, &where_, C_GREEN, &dim_font);
    }
    if info.behind > 0 {
        let c = if info.behind_dirty { C_AMBER } else { C_BLUE };
        seg(&mut x, &format!("↓{}", info.behind), c, &dim_font);
    }
    if info.failed {
        seg(&mut x, "ошибка", C_RED, &dim_font);
    }
    if info.deps_stale {
        seg(&mut x, "зависимости", C_AMBER, &dim_font);
    }
    if let Some(b) = &p.branch {
        seg(&mut x, b, C_DIM, &dim_font);
    }
    if info.copies > 1 {
        seg(&mut x, &format!("копий: {}", info.copies), C_DIM, &dim_font);
    }
    if info.family > 1 {
        seg(
            &mut x,
            &format!("версий: {}", info.family),
            C_DIM,
            &dim_font,
        );
    }
    if let Some(s) = info.size {
        seg(&mut x, s, C_DIM, &dim_font);
    }
    if let Some(a) = info.age {
        seg(&mut x, a, C_DIM, &dim_font);
    }
    if info.archived {
        seg(&mut x, "архив", C_DIM, &dim_font);
    }
    if let Some(key) = info.status {
        seg(&mut x, status_label(key), status_color(key), &dim_font);
    }
    if info.missing_gh {
        seg(&mut x, "нет на GitHub", C_AMBER, &dim_font);
    }

    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        let in_zone = show_zone
            && resp
                .interact_pointer_pos()
                .is_some_and(|pt| zone.contains(pt));
        if in_zone {
            actions.push(if info.running {
                Action::Stop(p.id.clone())
            } else {
                Action::Run(p.id.clone())
            });
        } else if ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
            actions.push(Action::ToggleMulti(info.base.to_string()));
        } else {
            actions.push(Action::EnterProject(info.base.to_string()));
        }
    }
    resp.context_menu(|ui| {
        ui.set_min_width(200.0);
        let id = p.id.clone();
        if ui.button("Открыть проект").clicked() {
            actions.push(Action::EnterProject(info.base.to_string()));
            ui.close_menu();
        }
        if info.running {
            if ui.button("Остановить").clicked() {
                actions.push(Action::Stop(id.clone()));
                ui.close_menu();
            }
            if info.url.is_some() && ui.button("Открыть в браузере").clicked() {
                actions.push(Action::OpenBrowser(id.clone()));
                ui.close_menu();
            }
        } else if p.is_local() && ui.button("Запустить").clicked() {
            actions.push(Action::Run(id.clone()));
            ui.close_menu();
        }
        ui.separator();
        let pin_label = if info.pinned {
            "Открепить"
        } else {
            "Закрепить в начале галереи"
        };
        if ui.button(pin_label).clicked() {
            actions.push(Action::TogglePin(info.base.to_string()));
            ui.close_menu();
        }
        let hide_label = if info.hidden {
            "Показать в галерее"
        } else {
            "Скрыть из галереи"
        };
        if ui.button(hide_label).clicked() {
            actions.push(Action::ToggleHide(info.base.to_string()));
            ui.close_menu();
        }
        if ui.button("Заметка…").clicked() {
            actions.push(Action::EditNote(info.base.to_string()));
            ui.close_menu();
        }
        if ui.button("README").clicked() {
            actions.push(Action::ShowReadme(id.clone()));
            ui.close_menu();
        }
        ui.menu_button("Статус", |ui| {
            for (key, label) in [
                ("work", "В работе"),
                ("done", "Готово"),
                ("dead", "Брошено"),
            ] {
                if ui
                    .selectable_label(info.status == Some(key), label)
                    .clicked()
                {
                    actions.push(Action::SetStatus(info.base.to_string(), key));
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui
                .selectable_label(info.status.is_none(), "Без статуса")
                .clicked()
            {
                actions.push(Action::SetStatus(info.base.to_string(), ""));
                ui.close_menu();
            }
        });
        if p.is_local() {
            ui.separator();
            if ui.button("Показать логи").clicked() {
                actions.push(Action::ToggleLogs(id.clone()));
                ui.close_menu();
            }
        }
    });
}

/// Card menu shared by the right-click context menu and the
/// cell's «…» button.
pub(crate) fn card_menu(
    ui: &mut egui::Ui,
    p: &Project,
    info: &CardInfo,
    actions: &mut Vec<Action>,
) {
    ui.set_min_width(200.0);
    let id = p.id.clone();
    if info.running {
        if ui.button("Открыть в браузере").clicked() {
            actions.push(Action::OpenBrowser(id.clone()));
            ui.close_menu();
        }
        if let Some(u) = info.url {
            if ui.button("Копировать URL").clicked() {
                ui.ctx().copy_text(u.to_string());
                ui.close_menu();
            }
        }
        if ui.button("Перезапустить").clicked() {
            actions.push(Action::Restart(id.clone()));
            ui.close_menu();
        }
        if ui.button("Остановить").clicked() {
            actions.push(Action::Stop(id.clone()));
            ui.close_menu();
        }
    } else if p.is_local() {
        if ui.button("Запустить").clicked() {
            actions.push(Action::Run(id.clone()));
            ui.close_menu();
        }
    } else if ui.button("Скачать (клонировать)").clicked() {
        actions.push(Action::Clone(id.clone()));
        ui.close_menu();
    }
    ui.separator();
    let pin_label = if info.pinned {
        "Открепить"
    } else {
        "Закрепить в начале галереи"
    };
    if ui.button(pin_label).clicked() {
        actions.push(Action::TogglePin(base_of_project(p)));
        ui.close_menu();
    }
    let hide_label = if info.hidden {
        "Показать в галерее"
    } else {
        "Скрыть из галереи"
    };
    if ui.button(hide_label).clicked() {
        actions.push(Action::ToggleHide(base_of_project(p)));
        ui.close_menu();
    }
    if info.family > 1 && ui.button("Скрыть другие версии").clicked() {
        actions.push(Action::HideFamilySiblings(base_of_project(p)));
        ui.close_menu();
    }
    if ui.button("Заметка…").clicked() {
        actions.push(Action::EditNote(base_of_project(p)));
        ui.close_menu();
    }
    if ui.button("README").clicked() {
        actions.push(Action::ShowReadme(id.clone()));
        ui.close_menu();
    }
    if p.is_local() && p.hub.commands.iter().any(|c| !c.run.trim().is_empty()) {
        ui.menu_button("Команды", |ui| {
            for (i, c) in p.hub.commands.iter().enumerate() {
                if c.run.trim().is_empty() {
                    continue;
                }
                let label = if c.name.trim().is_empty() {
                    c.run.as_str()
                } else {
                    c.name.as_str()
                };
                if ui.button(label).clicked() {
                    actions.push(Action::RunExtra(id.clone(), i));
                    ui.close_menu();
                }
            }
        });
    }
    ui.menu_button("Статус", |ui| {
        let base = base_of_project(p);
        for (key, label) in [
            ("work", "В работе"),
            ("done", "Готово"),
            ("dead", "Брошено"),
        ] {
            if ui
                .selectable_label(info.status == Some(key), label)
                .clicked()
            {
                actions.push(Action::SetStatus(base.clone(), key));
                ui.close_menu();
            }
        }
        ui.separator();
        if ui
            .selectable_label(info.status.is_none(), "Без статуса")
            .clicked()
        {
            actions.push(Action::SetStatus(base.clone(), ""));
            ui.close_menu();
        }
    });

    if p.is_local() {
        ui.separator();
        if ui.button("Показать логи").clicked() {
            actions.push(Action::ToggleLogs(id.clone()));
            ui.close_menu();
        }
        if let Some(label) = info.compare_label {
            if ui.button(label).clicked() {
                actions.push(Action::ComparePick(id.clone()));
                ui.close_menu();
            }
        }
        if p.is_git && ui.button("Обновить (git pull)").clicked() {
            actions.push(Action::Pull(id.clone()));
            ui.close_menu();
        }
        if ui.button("Установить зависимости").clicked() {
            actions.push(Action::Install(id.clone()));
            ui.close_menu();
        }
        if ui
            .button("Очистить артефакты (node_modules, target…)")
            .clicked()
        {
            actions.push(Action::CleanArtifacts(id.clone()));
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Открыть папку").clicked() {
            actions.push(Action::OpenFolder(id.clone()));
            ui.close_menu();
        }
        if ui.button("Открыть в VS Code").clicked() {
            actions.push(Action::OpenEditor(id.clone()));
            ui.close_menu();
        }
        if ui.button("Открыть в терминале").clicked() {
            actions.push(Action::OpenTerminal(id.clone()));
            ui.close_menu();
        }
        if ui.button("Обновить превью").clicked() {
            actions.push(Action::RefreshPreview(id.clone()));
            ui.close_menu();
        }
    }
    if p.repo.is_some() && ui.button("Открыть на GitHub").clicked() {
        actions.push(Action::OpenGitHub(id.clone()));
        ui.close_menu();
    }
    if p.is_local() {
        ui.separator();
        if ui
            .button(RichText::new("Удалить локальную копию").color(C_RED))
            .clicked()
        {
            actions.push(Action::AskDelete(id.clone()));
            ui.close_menu();
        }
    }
}

pub(crate) fn card_paint(
    ui: &mut egui::Ui,
    p: &Project,
    info: CardInfo,
    actions: &mut Vec<Action>,
) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(info.cell_w, info.cell_h), Sense::click());
    let hovered = resp.hovered();
    let hover_pos = resp.hover_pos();
    let painter = ui.painter();
    let is_cloud = !p.is_local();

    // Cell: near-black fill, hairline frame (edge-to-edge grid).
    painter.rect_filled(
        rect,
        Rounding::ZERO,
        if hovered { C_CARD_HOVER } else { C_CARD },
    );
    painter.rect_stroke(
        rect,
        Rounding::ZERO,
        Stroke::new(1.0_f32, if hovered { C_BORDER_HOVER } else { C_BORDER }),
    );
    if info.selected {
        // Keyboard selection ring (arrows + Enter in the gallery).
        painter.rect_stroke(rect, Rounding::ZERO, Stroke::new(2.0_f32, C_BLUE));
    }
    if info.in_multi {
        // Multi-select check: filled amber chip over the preview.
        let chip = Rect::from_min_size(rect.min + Vec2::new(6.0, 30.0), Vec2::splat(16.0));
        painter.rect_filled(chip, Rounding::ZERO, C_AMBER);
        painter.text(
            chip.center(),
            Align2::CENTER_CENTER,
            "✓",
            FontId::proportional(11.0),
            C_BG,
        );
    }

    let pad = 13.0;
    let left = rect.left() + pad;
    let right = rect.right() - pad;
    let lang = p.display_language();

    // Top micro row: stack in mono (language color), GITHUB ↗ link.
    let micro = FontId::monospace(9.5);
    painter.text(
        Pos2::new(left, rect.top() + 10.0),
        Align2::LEFT_TOP,
        lang.to_uppercase(),
        micro.clone(),
        lang_color(&lang, p.kind),
    );
    let gh_zone: Option<Rect> = if p.repo_full_name.is_some() {
        let g = painter.layout_no_wrap("GITHUB ↗".to_string(), micro.clone(), C_DIM);
        let w = g.size().x;
        let zone = Rect::from_min_size(
            Pos2::new(right - w - 4.0, rect.top() + 6.0),
            Vec2::new(w + 8.0, 16.0),
        );
        let col = if hover_pos.is_some_and(|pt| zone.contains(pt)) {
            C_TEXT
        } else {
            C_DIM
        };
        painter.galley(Pos2::new(right - w, rect.top() + 9.0), g, col);
        Some(zone)
    } else {
        None
    };

    // Preview band: full-width cover-cropped screenshot, or a
    // monogram panel in the project palette color. Its height is
    // whatever the cell leaves above the fixed text block (180).
    let band_h = (rect.height() - 180.0).max(40.0);
    let band = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 26.0),
        Pos2::new(rect.right() - 1.0, rect.top() + 26.0 + band_h),
    );
    match info.tex {
        Some((tid, tsize)) => {
            let uv = cover_uv(tsize, band.size());
            let tint = if is_cloud {
                Color32::from_gray(140)
            } else {
                Color32::WHITE
            };
            painter.image(tid, band, uv, tint);
        }
        None => {
            painter.rect_filled(band, Rounding::ZERO, palette_color(&p.name));
            painter.text(
                band.center(),
                Align2::CENTER_CENTER,
                initials(&p.name).as_str(),
                FontId::proportional((band_h * 0.33).clamp(26.0, 58.0)),
                Color32::from_rgba_unmultiplied(255, 255, 255, 80),
            );
        }
    }
    painter.line_segment(
        [
            Pos2::new(rect.left(), band.bottom()),
            Pos2::new(rect.right(), band.bottom()),
        ],
        Stroke::new(1.0_f32, C_BORDER),
    );

    // Name (run state at the right), meta sub-line under it.
    let (dot, status_text, state_color) = status_of(p, &info);
    let name_y = band.bottom() + 9.0;
    let mut name_x = left;
    if info.pinned {
        painter.circle_filled(Pos2::new(name_x + 3.0, name_y + 7.0), 3.2, C_AMBER);
        name_x += 11.0;
    }
    let name_font = FontId::proportional(15.0);
    let name = fit(
        painter,
        info.title.unwrap_or(&p.name),
        &name_font,
        (right - name_x - 64.0).max(40.0),
    );
    painter.text(
        Pos2::new(name_x, name_y),
        Align2::LEFT_TOP,
        name.as_str(),
        name_font.clone(),
        if is_cloud || info.archived || info.status == Some("dead") {
            C_DIM
        } else {
            C_TEXT
        },
    );
    if let Some(key) = info.status {
        let w = painter
            .layout_no_wrap(name.clone(), name_font, C_TEXT)
            .size()
            .x;
        painter.circle_filled(
            Pos2::new(name_x + w + 8.0, name_y + 7.0),
            3.4,
            status_color(key),
        );
    }
    if !status_text.is_empty() {
        painter.text(
            Pos2::new(right - 14.0, name_y + 2.0),
            Align2::RIGHT_TOP,
            status_text.as_str(),
            FontId::proportional(10.5),
            state_color,
        );
    }
    painter.circle_filled(Pos2::new(right - 4.0, name_y + 7.0), 3.6, dot);

    let mut parts: Vec<String> = Vec::new();
    if let Some(b) = &p.branch {
        parts.push(b.clone());
    }
    if let Some(s) = info.size {
        parts.push(s.to_string());
    }
    if p.variant_of.is_some() {
        parts.push("вариант".to_string());
    }
    if p.dirty {
        parts.push("изменён".to_string());
    }
    if info.copies > 1 {
        parts.push(format!("копий: {}", info.copies));
    }
    if info.family > 1 {
        parts.push(format!("версий: {}", info.family));
    }
    if info.missing_gh {
        parts.push("нет на GitHub".to_string());
    }
    if info.gone {
        parts.push("ветка удалена".to_string());
    }
    if info.archived {
        parts.push("архив".to_string());
    }
    if p.repo.as_ref().is_some_and(|r| r.is_template) {
        parts.push("шаблон".to_string());
    }
    if let Some(tags) = info.tag_line {
        parts.push(tags.to_string());
    }
    if !parts.is_empty() {
        let sub_font = FontId::proportional(11.0);
        let sub = fit(painter, &parts.join("  ·  "), &sub_font, right - name_x);
        painter.text(
            Pos2::new(name_x, name_y + 23.0),
            Align2::LEFT_TOP,
            sub.as_str(),
            sub_font,
            C_DIM,
        );
    }

    let desc_y = if parts.is_empty() {
        name_y + 23.0
    } else {
        name_y + 42.0
    };
    // One-line description (full text stays in the hover tooltip).
    if let Some(d) = p
        .description
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        let dfont = FontId::proportional(11.5);
        let d = fit(painter, d, &dfont, rect.width() - 2.0 * pad);
        painter.text(
            Pos2::new(left, desc_y),
            Align2::LEFT_TOP,
            d.as_str(),
            dfont,
            Color32::from_rgb(176, 177, 183),
        );
    }

    // Chips row: updates / failure / stale deps / triage status.
    // Chips + date are pinned to the bottom (above the buttons)
    // so cells without a description don't get a void in between,
    // and dates align across a row.
    let btn_y = rect.bottom() - pad - 28.0;
    let has_chips = info.behind > 0
        || (info.failed_id.is_some() && !info.running)
        || info.deps_stale
        || info.status.is_some()
        || info.running;
    let mut by = btn_y - 8.0;
    let date_y = info.age.map(|_| {
        by -= 13.0;
        by
    });
    let cy = if has_chips { by - 23.0 } else { by };
    let mut cx = left;
    let chip = |cx: &mut f32, text: &str, color: Color32| -> Option<Rect> {
        let g = painter.layout_no_wrap(text.to_string(), FontId::monospace(9.5), color);
        let size = Vec2::new(g.size().x + 12.0, 17.0);
        if *cx + size.x > right {
            return None;
        }
        let r = Rect::from_min_size(Pos2::new(*cx, cy), size);
        painter.rect_stroke(r, Rounding::same(2.0), Stroke::new(1.0_f32, color));
        painter.galley(Pos2::new(*cx + 6.0, cy + 3.0), g, color);
        *cx += size.x + 6.0;
        Some(r)
    };
    let badge_rect = if info.behind > 0 {
        let c = if info.behind_dirty { C_AMBER } else { C_BLUE };
        chip(&mut cx, &format!("↓ {}", info.behind), c)
    } else {
        None
    };
    let fail_rect = if info.failed_id.is_some() && !info.running {
        chip(&mut cx, "ОШИБКА", C_RED)
    } else {
        None
    };
    if info.deps_stale {
        chip(&mut cx, "ЗАВИСИМОСТИ", C_AMBER);
    }
    // Ready-to-run inference: warn only when the copy cannot run as-is.
    match info.readiness {
        Some(crate::project::Readiness::MissingTools) => {
            let _ = chip(&mut cx, "НЕТ СРЕДЫ", C_RED);
        }
        Some(crate::project::Readiness::NeedsInstall) => {
            let _ = chip(&mut cx, "УСТАНОВИТЬ", C_AMBER);
        }
        _ => {}
    }
    if let Some(key) = info.status {
        chip(
            &mut cx,
            &status_label(key).to_uppercase(),
            status_color(key),
        );
    }
    if info.running {
        let where_ = match (info.url, info.port) {
            (Some(u), _) => u
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .to_string(),
            (_, Some(port)) => format!(":{port}"),
            _ => "ЗАПУСК…".to_string(),
        };
        let g = painter.layout_no_wrap(where_, FontId::monospace(10.0), C_GREEN);
        if cx + g.size().x <= right {
            painter.galley(Pos2::new(cx, cy + 2.0), g, C_GREEN);
        }
    }

    // Updated date.
    if let (Some(date), Some(y)) = (info.age, date_y) {
        painter.text(
            Pos2::new(left, y),
            Align2::LEFT_TOP,
            format!("Обновлено: {date}"),
            FontId::proportional(10.5),
            C_DIM,
        );
    }

    // Bottom actions: ОТКРЫТЬ (wide) + ▶/■ quick zone + «…» menu.
    let menu_zone = Rect::from_min_size(Pos2::new(right - 30.0, btn_y), Vec2::new(30.0, 28.0));
    let show_run =
        info.running || (p.is_local() && matches!(p.state, State::Idle | State::Error(_)));
    let run_zone = Rect::from_min_size(
        Pos2::new(menu_zone.left() - 36.0, btn_y),
        Vec2::new(30.0, 28.0),
    );
    let open_right = if show_run {
        run_zone.left() - 6.0
    } else {
        menu_zone.left() - 6.0
    };
    let open_zone = Rect::from_min_max(Pos2::new(left, btn_y), Pos2::new(open_right, btn_y + 28.0));
    let zone_btn = |zone: Rect, label: &str| {
        let hov = hover_pos.is_some_and(|pt| zone.contains(pt));
        if hov {
            painter.rect_filled(zone, Rounding::same(2.0), Color32::from_rgb(30, 30, 34));
        }
        painter.rect_stroke(
            zone,
            Rounding::same(2.0),
            Stroke::new(1.0_f32, if hov { C_BORDER_HOVER } else { C_BORDER }),
        );
        painter.text(
            zone.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(10.0),
            if hov { C_TEXT } else { C_DIM },
        );
    };
    zone_btn(open_zone, "ОТКРЫТЬ");
    if show_run {
        zone_btn(run_zone, if info.running { "■" } else { "▶" });
    }

    // Busy dim over the whole cell.
    if let State::Busy(label) = &p.state {
        painter.rect_filled(
            rect,
            Rounding::ZERO,
            Color32::from_rgba_unmultiplied(8, 8, 10, 196),
        );
        let dots = ".".repeat(1 + ((info.time * 2.0) as usize % 3));
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            format!("{label}{dots}"),
            FontId::monospace(11.0),
            C_AMBER,
        );
    }

    // «…» — a real menu button widget inside its zone.
    let mut menu_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(menu_zone)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    menu_ui.spacing_mut().button_padding = Vec2::new(7.0, 4.0);
    menu_ui.menu_button("…", |ui| card_menu(ui, p, &info, actions));

    // Interaction (zones; the «…» widget handles its own clicks).
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let resp = match &p.description {
        Some(d) if !d.trim().is_empty() => resp.on_hover_text(d.as_str()),
        _ => resp,
    };
    if resp.clicked() {
        let pos = resp.interact_pointer_pos();
        let in_zone = |z: Rect| pos.is_some_and(|pt| z.contains(pt));
        if in_zone(menu_zone) {
            // handled by the MenuButton widget above
        } else if gh_zone.is_some_and(in_zone) {
            actions.push(Action::OpenGitHub(p.id.clone()));
        } else if badge_rect.is_some_and(in_zone)
            && !matches!(p.state, State::Busy(_))
            && (info.enter.is_some() || !info.running)
        {
            if let Some(base) = info.enter {
                actions.push(Action::PullGroup(base.to_string()));
            } else {
                actions.push(Action::Pull(p.id.clone()));
            }
        } else if fail_rect.is_some_and(in_zone) {
            if let Some(fid) = info.failed_id {
                actions.push(Action::ToggleLogs(fid.to_string()));
            }
        } else if show_run && in_zone(run_zone) {
            actions.push(if info.running {
                Action::Stop(p.id.clone())
            } else {
                Action::Run(p.id.clone())
            });
        } else if ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
            actions.push(Action::ToggleMulti(base_of_project(p)));
        } else if let Some(base) = info.enter {
            actions.push(Action::EnterProject(base.to_string()));
        } else {
            actions.push(Action::CardClicked(p.id.clone()));
        }
    }
    resp.context_menu(|ui| card_menu(ui, p, &info, actions));
}

pub(crate) fn status_of(p: &Project, info: &CardInfo) -> (Color32, String, Color32) {
    if info.running {
        return match (&info.url, info.port) {
            (Some(_), Some(port)) => (C_GREEN, format!(":{port}"), C_GREEN),
            _ => (C_AMBER, "ЗАПУСК".to_string(), C_AMBER),
        };
    }
    if info.failed_id.is_some() && !matches!(p.state, State::Busy(_)) {
        return (C_RED, "ОШИБКА".to_string(), C_RED);
    }
    match &p.state {
        State::Busy(label) => (C_AMBER, label.to_uppercase(), C_AMBER),
        State::Error(_) => (C_RED, "ОШИБКА".to_string(), C_RED),
        State::Idle => {
            if p.is_local() {
                (Color32::from_rgb(84, 88, 100), String::new(), C_DIM)
            } else {
                (Color32::from_rgb(58, 60, 68), "ОБЛАКО".to_string(), C_DIM)
            }
        }
    }
}
