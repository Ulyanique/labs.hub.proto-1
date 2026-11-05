//! The Disk overview window.

use super::*;

impl App {
    /// Disk usage overview: repo groups by total local size (or by
    /// staleness), with one-click open / clean-artifacts per row.
    pub(crate) fn disk_window(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.disk_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.disk_open = false;
            return;
        }

        // Aggregate per repo group: total size, copies, last activity.
        struct Row {
            base: String,
            total: u64,
            measured: bool,
            copies: usize,
            activity: i64,
        }
        let mut rows: Vec<Row> = Vec::new();
        for proj in &self.projects {
            if !proj.is_local() {
                continue;
            }
            let base = base_of_project(proj);
            let act = proj
                .last_commit_ts
                .unwrap_or(0)
                .max(self.cfg.recent_runs.get(&proj.id).copied().unwrap_or(0));
            let size = self.dir_sizes.get(&proj.id).copied();
            match rows.iter_mut().find(|r| r.base == base) {
                Some(r) => {
                    r.copies += 1;
                    if let Some(b) = size {
                        r.total += b;
                        r.measured = true;
                    }
                    r.activity = r.activity.max(act);
                }
                None => rows.push(Row {
                    base,
                    total: size.unwrap_or(0),
                    measured: size.is_some(),
                    copies: 1,
                    activity: act,
                }),
            }
        }
        match self.disk_sort {
            DiskSort::Size => {
                rows.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.base.cmp(&b.base)))
            }
            DiskSort::Stale => rows.sort_by(|a, b| {
                a.activity
                    .cmp(&b.activity)
                    .then_with(|| b.total.cmp(&a.total))
            }),
        }
        let grand_total: u64 = rows.iter().map(|r| r.total).sum();
        let copies_total: usize = rows.iter().map(|r| r.copies).sum();
        let group_count = rows.len();
        let shown = group_count.min(120);
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let mut close = false;
        let mut remeasure = false;
        let mut clean_all = false;
        let mut clean_stale = false;
        let mut sort_pick: Option<DiskSort> = None;
        let mut clean_bases: Vec<String> = Vec::new();
        let mut gc_bases: Vec<String> = Vec::new();
        let mut toggle_sel: Vec<String> = Vec::new();
        let mut preset_dead = false;
        let mut preset_stale = false;
        let mut clear_sel = false;
        let mut arm_delete = false;
        let mut disarm_delete = false;
        let mut confirm_delete_sel = false;
        let screen = ctx.screen_rect();
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("disk_dim"),
        ))
        .rect_filled(
            screen,
            Rounding::same(0.0),
            Color32::from_rgba_unmultiplied(0, 0, 0, 130),
        );
        egui::Area::new(egui::Id::new("disk"))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::window(&ctx.style()).show(ui, |ui| {
                    ui.set_min_width(dialog_w(ctx, 640.0));
                    ui.set_max_width(dialog_w(ctx, 640.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Использование диска")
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
                    // Collection at a glance: stacks, version
                    // families and recent activity across all repos.
                    {
                        let mut langs: std::collections::HashMap<String, usize> =
                            std::collections::HashMap::new();
                        let mut bases: std::collections::HashSet<String> =
                            std::collections::HashSet::new();
                        for p in &self.projects {
                            *langs.entry(p.display_language()).or_default() += 1;
                            bases.insert(base_of_project(p));
                        }
                        let mut top: Vec<(String, usize)> = langs.into_iter().collect();
                        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                        let stacks = top
                            .iter()
                            .take(5)
                            .map(|(l, n)| format!("{l} {n}"))
                            .collect::<Vec<_>>()
                            .join(" · ");
                        let mut fams: std::collections::HashMap<String, usize> =
                            std::collections::HashMap::new();
                        for b in &bases {
                            *fams.entry(crate::util::family_key(b)).or_default() += 1;
                        }
                        let fam_n = fams.values().filter(|n| **n > 1).count();
                        let fresh_n = rows
                            .iter()
                            .filter(|r| r.activity > 0 && now_ts - r.activity < 90 * 86_400)
                            .count();
                        ui.label(
                            RichText::new(format!(
                                "Коллекция: репозиториев {} · семейств версий {fam_n} · активных за 90 дней {fresh_n}",
                                bases.len()
                            ))
                            .size(11.5)
                            .color(C_DIM),
                        );
                        if !stacks.is_empty() {
                            ui.label(
                                RichText::new(format!("Стеки: {stacks}"))
                                    .size(11.5)
                                    .color(C_DIM),
                            );
                        }
                    }
                    // Smart cleanup plan: what the one-click actions
                    // below would reclaim, computed read-only.
                    {
                        let stale_copies = self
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
                                        .is_none_or(|ts| now_ts - ts > 90 * 86_400)
                            })
                            .count();
                        let mut big: Vec<(u64, &str)> = rows
                            .iter()
                            .filter(|r| r.measured && r.total > 200_000_000 && r.copies > 0)
                            .map(|r| (r.total, r.base.as_str()))
                            .collect();
                        big.sort_by_key(|x| std::cmp::Reverse(x.0));
                        big.truncate(5);
                        let (old_rollbacks, rollback_bytes) = self
                            .projects
                            .iter()
                            .filter(|p| {
                                p.is_local()
                                    && p.branch
                                        .as_deref()
                                        .is_some_and(|b| b.starts_with('@'))
                                    && self
                                        .cfg
                                        .recent_runs
                                        .get(&p.id)
                                        .is_none_or(|ts| now_ts - ts > 180 * 86_400)
                            })
                            .fold((0usize, 0u64), |(n, bytes), p| {
                                (
                                    n + 1,
                                    bytes + self.dir_sizes.get(&p.id).copied().unwrap_or(0),
                                )
                            });
                        if stale_copies > 0 || !big.is_empty() || old_rollbacks > 0 {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("УМНАЯ ОЧИСТКА")
                                    .size(9.5)
                                    .strong()
                                    .color(C_DIM),
                            );
                            ui.horizontal_wrapped(|ui| {
                                if stale_copies > 0
                                    && ui
                                        .button(
                                            RichText::new(format!(
                                                "Очистить артефакты у давно не запускавшихся ({stale_copies})"
                                            ))
                                            .size(11.5),
                                        )
                                        .clicked()
                                {
                                    clean_stale = true;
                                }
                                if !big.is_empty()
                                    && ui
                                        .button(
                                            RichText::new(format!(
                                                "Сжать (gc) самые большие ({})",
                                                big.len()
                                            ))
                                            .size(11.5),
                                        )
                                        .clicked()
                                {
                                    gc_bases.extend(big.iter().map(|(_, b)| b.to_string()));
                                }
                            });
                            if old_rollbacks > 0 {
                                ui.label(
                                    RichText::new(format!(
                                        "Старых копий-откатов: {old_rollbacks} ≈ {} — удаляются по одной со страницы проекта",
                                        crate::util::human_size(rollback_bytes)
                                    ))
                                    .size(11.5)
                                    .color(C_DIM),
                                );
                            }
                        }
                    }
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Проектов с копиями: {group_count} · копий: {copies_total} · занято: {}",
                                crate::util::human_size(grand_total)
                            ))
                            .size(12.0)
                            .color(C_DIM),
                        );
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .button(RichText::new("Очистить артефакты везде").size(11.5))
                                    .on_hover_text("Удалить артефакты сборки (node_modules, target, .venv…) во всех локальных копиях, кроме запущенных. Зависимости переустановятся при следующем запуске")
                                    .clicked()
                                {
                                    clean_all = true;
                                }
                                if ui
                                    .button(RichText::new("Перемерить всё").size(11.5))
                                    .on_hover_text("Забыть измеренные размеры и замерить заново в фоне (например, после ручных удалений вне хаба)")
                                    .clicked()
                                {
                                    remeasure = true;
                                }
                            },
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Порядок:").size(11.5).color(C_DIM));
                        if ui
                            .selectable_label(self.disk_sort == DiskSort::Size, "по размеру")
                            .clicked()
                        {
                            sort_pick = Some(DiskSort::Size);
                        }
                        if ui
                            .selectable_label(self.disk_sort == DiskSort::Stale, "давно не трогали")
                            .clicked()
                        {
                            sort_pick = Some(DiskSort::Stale);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Выбрать:").size(11.5).color(C_DIM));
                        if ui
                            .button(RichText::new("брошенные").size(11.5))
                            .on_hover_text("Отметить все проекты со статусом «Брошено», у которых есть локальные копии")
                            .clicked()
                        {
                            preset_dead = true;
                        }
                        if ui
                            .button(RichText::new("не запускались 90+ дн.").size(11.5))
                            .on_hover_text("Отметить проекты, ни одна копия которых не запускалась из хаба больше 90 дней (или никогда)")
                            .clicked()
                        {
                            preset_stale = true;
                        }
                        if !self.disk_selected.is_empty()
                            && ui.button(RichText::new("снять выбор").size(11.5)).clicked()
                        {
                            clear_sel = true;
                        }
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("disk_body")
                        .max_height((screen.height() - 230.0).max(240.0))
                        .show(ui, |ui| {
                            ui.set_min_width((dialog_w(ctx, 640.0) - 16.0).max(200.0));
                            if rows.is_empty() {
                                ui.label(
                                    RichText::new("Локальных копий пока нет — откройте проект в галерее и скачайте ветку, тогда здесь появятся размеры и очистка.")
                                        .size(12.5)
                                        .color(C_DIM),
                                );
                            }
                            for r in rows.iter().take(shown) {
                                ui.horizontal(|ui| {
                                    let mut sel = self.disk_selected.contains(&r.base);
                                    if ui.checkbox(&mut sel, "").changed() {
                                        toggle_sel.push(r.base.clone());
                                    }
                                    if ui
                                        .button(RichText::new(r.base.as_str()).size(12.5))
                                        .on_hover_text("Открыть страницу проекта")
                                        .clicked()
                                    {
                                        actions.push(Action::EnterProject(r.base.clone()));
                                        close = true;
                                    }
                                    let size_txt = if r.measured {
                                        crate::util::human_size(r.total)
                                    } else {
                                        "замеряется…".to_string()
                                    };
                                    let mut meta = format!("{size_txt} · копий: {}", r.copies);
                                    if r.activity > 0 {
                                        meta.push_str(&format!(
                                            " · активность {}",
                                            crate::util::age_string(r.activity, now_ts)
                                        ));
                                    }
                                    ui.label(RichText::new(meta).size(11.5).color(C_DIM));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .button(
                                                    RichText::new("Очистить артефакты")
                                                        .size(11.0),
                                                )
                                                .on_hover_text("Удалить node_modules, target, dist и т. п. во всех локальных копиях этого репозитория; зависимости при следующем запуске встанут из общих кэшей")
                                                .clicked()
                                            {
                                                clean_bases.push(r.base.clone());
                                            }
                                            if ui
                                                .button(RichText::new("Сжать (gc)").size(11.0))
                                                .on_hover_text("git gc во всех локальных копиях: упаковать объекты и освободить место в папках .git")
                                                .clicked()
                                            {
                                                gc_bases.push(r.base.clone());
                                            }
                                        },
                                    );
                                });
                            }
                            if group_count > shown {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "…и ещё {} (меньше по списку)",
                                        group_count - shown
                                    ))
                                    .size(11.5)
                                    .color(C_DIM),
                                );
                            }
                        });
                    if !self.disk_selected.is_empty() {
                        ui.add_space(6.0);
                        ui.separator();
                        let (sel_copies, sel_bytes) = rows
                            .iter()
                            .filter(|r| self.disk_selected.contains(&r.base))
                            .fold((0usize, 0u64), |(c, b), r| (c + r.copies, b + r.total));
                        ui.label(
                            RichText::new(format!(
                                "Выбрано проектов: {} · копий: {} · освободится ≈ {}",
                                self.disk_selected.len(),
                                sel_copies,
                                crate::util::human_size(sel_bytes)
                            ))
                            .size(12.0)
                            .color(C_TEXT),
                        );
                        ui.horizontal(|ui| {
                            if self.disk_delete_armed {
                                if ui
                                    .button(
                                        RichText::new("Подтвердить удаление")
                                            .size(11.5)
                                            .color(C_RED),
                                    )
                                    .clicked()
                                {
                                    confirm_delete_sel = true;
                                }
                                if ui.button(RichText::new("Отмена").size(11.5)).clicked() {
                                    disarm_delete = true;
                                }
                                ui.label(
                                    RichText::new("Папки копий удалятся безвозвратно; с GitHub можно скачать заново")
                                        .size(11.0)
                                        .color(C_DIM),
                                );
                            } else if ui
                                .button(RichText::new("Удалить выбранные копии").size(11.5))
                                .on_hover_text("Удалить локальные папки всех копий выбранных проектов, включая варианты веток и откатов. Сами репозитории останутся в галерее как облачные")
                                .clicked()
                            {
                                arm_delete = true;
                            }
                        });
                    }
                });
            });

        if let Some(s) = sort_pick {
            self.disk_sort = s;
        }
        if close {
            self.disk_open = false;
        }
        if clean_all {
            self.do_clean_all_artifacts();
        }
        if clean_stale {
            self.run_stale_artifact_clean();
        }
        if remeasure {
            // Keep showing the old numbers until fresh ones land.
            self.sizes_fresh.clear();
            self.measure_missing_sizes();
        }
        for base in gc_bases {
            self.do_gc_base(&base);
        }
        for base in clean_bases {
            let ids: Vec<String> = self
                .projects
                .iter()
                .filter(|p| base_of_project(p) == base && p.is_local())
                .map(|p| p.id.clone())
                .collect();
            for id in ids {
                self.do_clean_artifacts(&id);
            }
        }
        for base in toggle_sel {
            if !self.disk_selected.remove(&base) {
                self.disk_selected.insert(base);
            }
            self.disk_delete_armed = false;
        }
        if clear_sel {
            self.disk_selected.clear();
            self.disk_delete_armed = false;
        }
        if preset_dead {
            self.apply_disk_preset(true);
        }
        if preset_stale {
            self.apply_disk_preset(false);
        }
        if arm_delete {
            self.disk_delete_armed = true;
        }
        if disarm_delete || close {
            self.disk_delete_armed = false;
        }
        if confirm_delete_sel {
            self.disk_delete_armed = false;
            self.do_delete_selected();
        }
    }
}
