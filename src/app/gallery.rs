//! The gallery: filtering, ordering and card/row composition.

use super::*;

impl App {
    /// Per-filter repository-group counts for the filter buttons,
    /// mirroring the gallery predicate (search/stack excluded).
    pub(crate) fn filter_counts(&self) -> Vec<usize> {
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut counts = vec![0usize; FILTERS.len()];
        // Group membership in one pass (was: full scan per group).
        let mut by_base: std::collections::HashMap<String, Vec<&Project>> =
            std::collections::HashMap::new();
        for p in &self.projects {
            by_base.entry(base_of_project(p)).or_default().push(p);
        }
        for (base, _rep, copies) in self.repo_groups() {
            let members: Vec<&Project> = by_base.get(&base).cloned().unwrap_or_default();
            let is_hidden = self.cfg.hidden.iter().any(|h| h == &base);
            for (i, (f, _)) in FILTERS.iter().enumerate() {
                let ok = match f {
                    Filter::Hidden => is_hidden,
                    _ if is_hidden => false,
                    Filter::All => true,
                    Filter::Running => members.iter().any(|p| self.running.contains_key(&p.id)),
                    Filter::Recent => members
                        .iter()
                        .any(|p| self.cfg.recent_runs.contains_key(&p.id)),
                    Filter::Local => copies > 0,
                    Filter::Cloud => copies == 0,
                    Filter::Dirty => members.iter().any(|p| p.dirty),
                    Filter::Updates => members.iter().any(|p| p.behind > 0),
                    Filter::Stale => is_stale_group(&members, now_ts),
                };
                if ok {
                    counts[i] += 1;
                }
            }
        }
        counts
    }

    /// Hide (or, in the «Скрытые» filter, unhide) every repository
    /// visible under the current search + filters.
    pub(crate) fn toggle_hide_visible(&mut self) {
        let bases = self.visible_bases.clone();
        if bases.is_empty() {
            return;
        }
        let n = bases.len();
        if self.filter == Filter::Hidden {
            self.cfg.hidden.retain(|h| !bases.contains(h));
            self.toast(format!("Возвращено в галерею репозиториев: {n}"));
        } else {
            for b in &bases {
                if !self.cfg.hidden.contains(b) {
                    self.cfg.hidden.push(b.clone());
                }
            }
            self.toast(format!(
                "Скрыто из галереи репозиториев: {n} (вернуть — фильтр «Скрытые»)"
            ));
        }
        self.cfg.save();
    }

    pub(crate) fn toggle_hide(&mut self, base: &str) {
        if let Some(pos) = self.cfg.hidden.iter().position(|h| h == base) {
            self.cfg.hidden.remove(pos);
            self.toast(format!("Снова в галерее: {base}"));
        } else {
            self.cfg.hidden.push(base.to_string());
            if self.open_repo.as_deref() == Some(base) {
                self.open_repo = None;
            }
            self.toast(format!(
                "Скрыто из галереи: {base} (вернуть — фильтр «Скрытые»)"
            ));
        }
        self.cfg.save();
    }

    pub(crate) fn toggle_pin(&mut self, base: &str) {
        if let Some(pos) = self.cfg.pinned.iter().position(|b| b == base) {
            self.cfg.pinned.remove(pos);
        } else {
            self.cfg.pinned.push(base.to_string());
        }
        self.cfg.save();
    }

    pub(crate) fn card_clicked(&mut self, id: &str) {
        if self.running.contains_key(id) {
            match self.running.get(id).and_then(|r| r.url()) {
                Some(u) => {
                    let _ = open::that(&u);
                }
                None => self.log_target = Some(id.to_string()),
            }
            return;
        }
        let (is_local, busy) = match self.project(id) {
            Some(p) => (p.is_local(), matches!(p.state, State::Busy(_))),
            None => return,
        };
        if busy {
            self.log_target = Some(id.to_string());
        } else if is_local {
            self.do_run(id, true);
        } else {
            self.do_clone(id, true);
        }
    }

    pub(crate) fn gallery(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        // Persist gallery filters when they change (the top-bar
        // combos just mutate the fields; this sees every change).
        {
            let want_status: Option<String> = self.status_filter.map(|s| s.to_string());
            let want_kind: Option<String> = self.kind_filter.map(|k| k.label().to_string());
            if self.cfg.filter_status != want_status
                || self.cfg.filter_kind != want_kind
                || self.cfg.filter_tag != self.tag_filter
            {
                self.cfg.filter_status = want_status;
                self.cfg.filter_kind = want_kind;
                self.cfg.filter_tag = self.tag_filter.clone();
                self.cfg.save();
            }
        }
        if self.open_repo.is_some() {
            self.repo_page(ctx, actions);
            return;
        }
        let q = self.search.trim().to_lowercase();
        if q != self.search_index_q {
            // Notes + local READMEs join the name/description search
            // (index rebuilt only when the query actually changes).
            self.search_index_q = q.clone();
            self.search_extra.clear();
            if !q.is_empty() {
                for p in &self.projects {
                    let base = base_of_project(p);
                    if self.search_extra.contains(&base) {
                        continue;
                    }
                    let note_hit = self
                        .cfg
                        .notes
                        .get(&base)
                        .is_some_and(|n| n.to_lowercase().contains(&q));
                    let readme_hit = !note_hit
                        && p.path.as_ref().is_some_and(|dir| {
                            [
                                "README.md",
                                "readme.md",
                                "Readme.md",
                                "README.txt",
                                "readme.txt",
                                "README",
                            ]
                            .into_iter()
                            .filter_map(|n| std::fs::read_to_string(dir.join(n)).ok())
                            .next()
                            .is_some_and(|text| {
                                text.chars()
                                    .take(16_384)
                                    .collect::<String>()
                                    .to_lowercase()
                                    .contains(&q)
                            })
                        });
                    if note_hit || readme_hit {
                        self.search_extra.insert(base);
                    }
                }
            }
        }
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        // One card per repository; branch copies live on its page.
        let groups = self.repo_groups();
        // Group membership in one pass (was: full scan per group).
        let mut by_base: std::collections::HashMap<String, Vec<&Project>> =
            std::collections::HashMap::new();
        for p in &self.projects {
            by_base.entry(base_of_project(p)).or_default().push(p);
        }
        let visible: Vec<(String, usize, usize)> = groups
            .into_iter()
            .filter(|(base, rep, copies)| {
                let members: Vec<&Project> =
                    by_base.get(base.as_str()).cloned().unwrap_or_default();
                let is_hidden = self.cfg.hidden.iter().any(|h| h == base);
                let f_ok = match self.filter {
                    Filter::Hidden => is_hidden,
                    _ if is_hidden => false,
                    Filter::All => true,
                    Filter::Running => members.iter().any(|p| self.running.contains_key(&p.id)),
                    Filter::Recent => members
                        .iter()
                        .any(|p| self.cfg.recent_runs.contains_key(&p.id)),
                    Filter::Local => *copies > 0,
                    Filter::Cloud => *copies == 0,
                    Filter::Dirty => members.iter().any(|p| p.dirty),
                    Filter::Updates => members.iter().any(|p| p.behind > 0),
                    Filter::Stale => is_stale_group(&members, now_ts),
                };
                let k_ok = match self.kind_filter {
                    None => true,
                    Some(k) => members.iter().any(|p| p.matches_kind(k)),
                };
                let s_ok = match self.status_filter {
                    None => true,
                    Some(k) => self.cfg.statuses.get(base.as_str()).map(|v| v.as_str()) == Some(k),
                };
                let t_ok = match &self.tag_filter {
                    None => true,
                    Some(tag) => self
                        .cfg
                        .tags
                        .get(base.as_str())
                        .is_some_and(|ts| ts.contains(tag)),
                };
                let q_ok = q.is_empty()
                    || self.search_extra.contains(base.as_str())
                    || crate::util::fuzzy_score(&q, base).is_some()
                    || members.iter().any(|p| {
                        crate::util::fuzzy_score(&q, &p.name).is_some()
                            || p.description
                                .as_deref()
                                .unwrap_or("")
                                .to_lowercase()
                                .contains(&q)
                    });
                let _ = rep;
                f_ok && k_ok && s_ok && t_ok && q_ok
            })
            .collect();
        // Order: search → best fuzzy score; otherwise freshest group
        // first (newest commit or most recent run) or plain A–Z.
        let mut visible = visible;
        if !q.is_empty() {
            let score = |base: &str| {
                let mut best = crate::util::fuzzy_score(&q, base).unwrap_or(0);
                if let Some(members) = by_base.get(base) {
                    for p in members {
                        if let Some(s) = crate::util::fuzzy_score(&q, &p.name) {
                            best = best.max(s);
                        }
                    }
                }
                best
            };
            // Keys once per group, not once per sort comparison.
            let scores: std::collections::HashMap<String, _> = visible
                .iter()
                .map(|(b, _, _)| (b.clone(), score(b)))
                .collect();
            visible.sort_by(|a, b| scores[&b.0].cmp(&scores[&a.0]).then(a.0.cmp(&b.0)));
        } else if self.cfg.sort_runs || self.filter == Filter::Recent {
            // Most recently launched first (the «Недавние» filter is
            // a shelf of what you actually run, newest on top).
            // Keys once per group, not once per sort comparison.
            let mut last_run: std::collections::HashMap<String, i64> =
                std::collections::HashMap::new();
            for p in &self.projects {
                if let Some(ts) = self.cfg.recent_runs.get(&p.id) {
                    let e = last_run.entry(base_of_project(p)).or_insert(0);
                    *e = (*e).max(*ts);
                }
            }
            visible.sort_by(|a, b| {
                last_run
                    .get(&b.0)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&last_run.get(&a.0).copied().unwrap_or(0))
                    .then(a.0.cmp(&b.0))
            });
        } else if self.cfg.sort_size {
            // Keys once per group, not once per sort comparison.
            let mut group_size: std::collections::HashMap<String, u64> =
                std::collections::HashMap::new();
            for p in &self.projects {
                if let Some(bytes) = self.dir_sizes.get(&p.id) {
                    *group_size.entry(base_of_project(p)).or_default() += bytes;
                }
            }
            visible.sort_by(|a, b| {
                group_size
                    .get(&b.0)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&group_size.get(&a.0).copied().unwrap_or(0))
                    .then(a.0.cmp(&b.0))
            });
        } else if self.cfg.sort_fresh {
            // Keys once per group, not once per sort comparison.
            let mut fresh: std::collections::HashMap<String, i64> =
                std::collections::HashMap::new();
            for p in &self.projects {
                let v = p
                    .last_commit_ts
                    .unwrap_or(0)
                    .max(self.cfg.recent_runs.get(&p.id).copied().unwrap_or(0));
                let e = fresh.entry(base_of_project(p)).or_insert(0);
                *e = (*e).max(v);
            }
            visible.sort_by(|a, b| {
                fresh
                    .get(&b.0)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&fresh.get(&a.0).copied().unwrap_or(0))
                    .then(a.0.cmp(&b.0))
            });
        }
        // Pinned repositories always float to the top (stable sort
        // keeps the relative order inside each half).
        if !self.cfg.pinned.is_empty() {
            let pinned = self.cfg.pinned.clone();
            visible.sort_by_key(|(base, _, _)| !pinned.contains(base));
        }
        self.visible_bases = visible.iter().map(|(b, _, _)| b.clone()).collect();

        // Keyboard navigation: arrows move the selection ring,
        // Enter opens the project. Skipped while typing anywhere.
        if !ctx.wants_keyboard_input() && !visible.is_empty() {
            let cols = if self.cfg.view_list {
                1
            } else {
                self.gallery_cols.max(1)
            };
            let cur = self
                .gallery_sel
                .as_ref()
                .and_then(|sel| visible.iter().position(|(b, _, _)| b == sel));
            let mut next: Option<usize> = None;
            ctx.input(|i| {
                let c = cur.unwrap_or(0);
                if i.key_pressed(egui::Key::ArrowRight) {
                    next = Some((c + 1).min(visible.len() - 1));
                }
                if i.key_pressed(egui::Key::ArrowLeft) {
                    next = Some(c.saturating_sub(1));
                }
                if i.key_pressed(egui::Key::ArrowDown) {
                    next = Some((c + cols).min(visible.len() - 1));
                }
                if i.key_pressed(egui::Key::ArrowUp) {
                    next = Some(c.saturating_sub(cols));
                }
                if i.key_pressed(egui::Key::Enter) {
                    if let Some(sel) = self.gallery_sel.clone() {
                        actions.push(Action::EnterProject(sel));
                    }
                }
                if i.key_pressed(egui::Key::Space) {
                    if let Some(sel) = self.gallery_sel.clone() {
                        actions.push(Action::ToggleMulti(sel));
                    }
                }
            });
            if let Some(n) = next {
                self.gallery_sel = Some(visible[n].0.clone());
                let stride = if self.cfg.view_list {
                    38.0
                } else {
                    self.gallery_card_h
                };
                self.gallery_scroll = Some((n / cols) as f32 * stride);
            }
        }
        // Bulk action bar for the multi-selection.
        let mut bulk_run = false;
        let mut bulk_stop = false;
        let mut bulk_pull = false;
        let mut bulk_hide = false;
        let mut bulk_clear = false;
        let mut bulk_tag_apply = false;
        let mut bulk_scene: Option<String> = None;
        if !self.gallery_multi.is_empty() {
            egui::TopBottomPanel::top("bulk_bar").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("Выбрано: {}", self.gallery_multi.len()))
                            .size(12.0)
                            .strong()
                            .color(C_AMBER),
                    );
                    if ui.button("Запустить").clicked() {
                        bulk_run = true;
                    }
                    if ui.button("Остановить").clicked() {
                        bulk_stop = true;
                    }
                    if ui.button("Обновить").clicked() {
                        bulk_pull = true;
                    }
                    if ui.button("Скрыть").clicked() {
                        bulk_hide = true;
                    }
                    if !self.cfg.scenes.is_empty() {
                        ui.menu_button("В сцену…", |ui| {
                            for name in self.cfg.scenes.keys() {
                                if ui.button(name.as_str()).clicked() {
                                    bulk_scene = Some(name.clone());
                                    ui.close_menu();
                                }
                            }
                        });
                    }
                    match &mut self.bulk_tag_draft {
                        None => {
                            if ui.button("Тег…").clicked() {
                                self.bulk_tag_draft = Some(String::new());
                            }
                        }
                        Some(text) => {
                            let resp = ui.add(
                                egui::TextEdit::singleline(text)
                                    .hint_text("тег для всех")
                                    .desired_width(110.0),
                            );
                            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                bulk_tag_apply = true;
                            }
                            if ui.button("OK").clicked() {
                                bulk_tag_apply = true;
                            }
                            if ui.button("×").clicked() {
                                self.bulk_tag_draft = None;
                            }
                        }
                    }
                    if ui.button("Снять выбор").clicked() {
                        bulk_clear = true;
                    }
                });
                ui.add_space(3.0);
            });
        }
        if bulk_clear {
            self.gallery_multi.clear();
        }
        if bulk_hide {
            let mut n = 0;
            for base in self.gallery_multi.clone() {
                if !self.cfg.hidden.contains(&base) {
                    self.cfg.hidden.push(base);
                    n += 1;
                }
            }
            if n > 0 {
                self.cfg.save();
                self.toast(format!("Скрыто репозиториев: {n}"));
            }
            self.gallery_multi.clear();
        }
        if bulk_stop {
            let ids: Vec<String> = self
                .running
                .keys()
                .filter(|id| {
                    self.project(id)
                        .is_some_and(|p| self.gallery_multi.contains(&base_of_project(p)))
                })
                .cloned()
                .collect();
            let n = ids.len();
            for id in ids {
                self.do_stop(&id);
            }
            self.toast(format!("Остановлено серверов: {n}"));
        }
        if bulk_pull {
            let items: Vec<(String, PathBuf)> = self
                .projects
                .iter()
                .filter(|p| {
                    p.is_local() && p.behind > 0 && self.gallery_multi.contains(&base_of_project(p))
                })
                .filter_map(|p| p.path.clone().map(|path| (p.id.clone(), path)))
                .collect();
            if items.is_empty() {
                self.toast("Нет отстающих копий среди выбранных");
            } else {
                self.spawn_pulls(items);
            }
        }
        if bulk_run {
            let mut started = 0usize;
            let mut skipped_cloud = 0usize;
            for (base, rep, copies) in &visible {
                if started >= 3 {
                    break;
                }
                if !self.gallery_multi.contains(base) {
                    continue;
                }
                if *copies == 0 {
                    skipped_cloud += 1;
                    continue;
                }
                let id = self.projects[*rep].id.clone();
                if !self.running.contains_key(&id) {
                    self.auto_restarts.remove(&id);
                    self.do_run(&id, false);
                    started += 1;
                }
            }
            self.toast(format!("Запускаю из выбранных: {started}"));
            if skipped_cloud > 0 {
                self.toast(format!(
                    "Облачные пропущены ({skipped_cloud}) — скачивание со страницы проекта"
                ));
            }
        }
        if let Some(scene) = bulk_scene {
            let list = self.cfg.scenes.entry(scene).or_default();
            let mut added = 0;
            for base in self.gallery_multi.clone() {
                if !list.contains(&base) {
                    list.push(base);
                    added += 1;
                }
            }
            if added > 0 {
                self.cfg.save();
            }
            self.toast(format!("Добавлено в сцену: {added}"));
        }
        if bulk_tag_apply {
            if let Some(raw) = self.bulk_tag_draft.take() {
                let mut n = 0;
                for base in self.gallery_multi.clone() {
                    if self.cfg.add_tag(&base, &raw) {
                        n += 1;
                    }
                }
                if n > 0 {
                    self.cfg.save();
                    self.toast(format!("Тег присвоен репозиториям: {n}"));
                } else {
                    self.toast("Тег не применён (пустой или уже стоит везде)");
                }
            }
        }
        let (empty_title, empty_sub) = if self.projects.is_empty() {
            if self.cfg.token.is_empty() {
                (
                    "Пока нет проектов",
                    "Добавьте GitHub-токен в настройках — или просто положите папки проектов в папку проектов.",
                )
            } else {
                (
                    "Пока нет проектов",
                    "Идёт синхронизация с GitHub… Если репозитории не появятся — проверьте фильтр в настройках.",
                )
            }
        } else if !q.is_empty() {
            (
                "Ничего не найдено",
                "По этому запросу пусто: поиск смотрит имя, описание, заметку и README.",
            )
        } else {
            match self.filter {
                Filter::Recent => (
                    "Пока пусто",
                    "Здесь появятся проекты, которые вы запускали, — самые свежие сверху.",
                ),
                Filter::Running => (
                    "Ничего не запущено",
                    "Запустите что-нибудь кнопкой ▶ на карточке — серверы появятся здесь.",
                ),
                Filter::Hidden => (
                    "Нет скрытых",
                    "Скрывать репозитории можно из контекстного меню карточки.",
                ),
                Filter::Updates => ("Всё актуально", "Отстающих от GitHub копий сейчас нет."),
                Filter::Local => (
                    "Нет локальных копий",
                    "Откройте проект и скачайте ветку — копия появится здесь.",
                ),
                Filter::Cloud => (
                    "Нет облачных",
                    "Все видимые репозитории уже скачаны — или GitHub пока не подключён.",
                ),
                Filter::Dirty => ("Чисто", "Копий с локальными изменениями нет."),
                Filter::Stale => (
                    "Нет заброшенных",
                    "Все проекты трогали за последние 60 дней.",
                ),
                Filter::All => ("Ничего не найдено", "Попробуйте другой запрос или фильтр."),
            }
        };

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(C_BG))
            .show(ctx, |ui| {
                if visible.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(130.0);
                        ui.label(RichText::new(empty_title).size(16.0).color(C_DIM));
                        ui.add_space(6.0);
                        ui.label(RichText::new(empty_sub).size(12.5).color(C_DIM));
                    });
                    return;
                }
                ui.add_space(14.0);
                // Virtualized in both views (show_rows): only rows
                // inside the viewport are laid out, so hundreds of
                // groups stay cheap — and cloud previews fetch only
                // for cards that actually scroll into view. Row gaps
                // come from item_spacing, as show_rows expects.
                if self.cfg.view_list {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let mut area = egui::ScrollArea::vertical()
                        .id_salt("gallery_scroll")
                        .auto_shrink([false, false]);
                    if let Some(off) = self.gallery_scroll.take() {
                        area = area.vertical_scroll_offset(off);
                    }
                    area.show_rows(ui, 34.0, visible.len(), |ui, range| {
                        for r in range {
                            let (base, rep, copies) = &visible[r];
                            self.row_ui(ui, *rep, base, *copies, actions);
                        }
                    });
                } else {
                    let avail = ui.available_width() - 16.0;
                    let cols = (avail / 320.0).round().max(1.0) as usize;
                    self.gallery_cols = cols;
                    let cell_w = avail / cols as f32;
                    // Preview band height follows the cell width so
                    // screenshots stay readable at any window size.
                    let card_h = (cell_w * 0.42).clamp(108.0, 172.0) + 180.0;
                    self.gallery_card_h = card_h;
                    let rows = visible.len().div_ceil(cols);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut area = egui::ScrollArea::vertical()
                        .id_salt("gallery_scroll")
                        .auto_shrink([false, false]);
                    if let Some(off) = self.gallery_scroll.take() {
                        area = area.vertical_scroll_offset(off);
                    }
                    area.show_rows(ui, card_h, rows, |ui, range| {
                        for r in range {
                            let start = r * cols;
                            let end = ((r + 1) * cols).min(visible.len());
                            let chunk = &visible[start..end];
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for (base, rep, copies) in chunk {
                                    let is_variant = self.projects[*rep].variant_of.is_some();
                                    let title = if is_variant { Some(base.clone()) } else { None };
                                    // Every repo card opens its branch
                                    // page — downloading happens there,
                                    // never straight from the gallery.
                                    let enter = Some(base.clone());
                                    let commit_ts = self
                                        .projects
                                        .iter()
                                        .filter(|p| base_of_project(p) == *base)
                                        .filter_map(|p| p.last_commit_ts)
                                        .max();
                                    self.card_ui(
                                        ui,
                                        *rep,
                                        actions,
                                        title,
                                        enter,
                                        *copies,
                                        commit_ts,
                                        false,
                                        {
                                            let mut sum = 0u64;
                                            let mut any = false;
                                            for q in self
                                                .projects
                                                .iter()
                                                .filter(|q| base_of_project(q) == *base)
                                            {
                                                if let Some(b) = self.dir_sizes.get(&q.id) {
                                                    sum += b;
                                                    any = true;
                                                }
                                            }
                                            if any {
                                                Some(sum)
                                            } else {
                                                None
                                            }
                                        },
                                        cell_w,
                                        card_h,
                                    );
                                }
                            });
                        }
                    });
                }
            });
    }

    /// One compact gallery row (list view): same group aggregates as
    /// the card, painted as a single line.
    pub(crate) fn row_ui(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        base: &str,
        copies: usize,
        actions: &mut Vec<Action>,
    ) {
        let id = self.projects[idx].id.clone();
        let running = self.running.contains_key(&id);
        let url = self.running.get(&id).and_then(|r| r.url());
        let port = self.running.get(&id).map(|r| r.port);
        let mut behind = 0usize;
        let mut behind_dirty = false;
        let mut failed = false;
        let mut deps_stale = false;
        let mut archived = false;
        let mut size_sum = 0u64;
        let mut any_size = false;
        let mut commit_ts: Option<i64> = None;
        for q in self.projects.iter().filter(|q| base_of_project(q) == base) {
            behind = behind.max(q.behind);
            behind_dirty |= q.dirty;
            failed |= self.failed_runs.contains(&q.id);
            deps_stale |= q.deps_stale;
            archived |= q.repo.as_ref().is_some_and(|r| r.archived);
            if let Some(b) = self.dir_sizes.get(&q.id) {
                size_sum += b;
                any_size = true;
            }
            commit_ts = commit_ts.max(q.last_commit_ts);
        }
        let behind_dirty = behind_dirty && !self.cfg.force_sync;
        let pinned = self.cfg.pinned.iter().any(|b| b == base);
        let hidden = self.cfg.hidden.iter().any(|h| h == base);
        let status: Option<String> = self.cfg.statuses.get(base).cloned();
        let family = self.family_count(base);
        let missing_gh = self
            .projects
            .iter()
            .filter(|q| base_of_project(q) == base)
            .any(|q| self.missing_on_github(q));
        let now_ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let age = commit_ts.map(|ts| crate::util::age_string(ts, now_ts));
        let size = if any_size {
            Some(crate::util::human_size(size_sum))
        } else {
            None
        };
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.push_id(&id, |ui| {
                let p = &self.projects[idx];
                let info = RowInfo {
                    base,
                    running,
                    url: url.as_deref(),
                    port,
                    behind,
                    behind_dirty,
                    failed,
                    deps_stale,
                    status: status.as_deref(),
                    pinned,
                    hidden,
                    archived,
                    copies,
                    family,
                    missing_gh,
                    age: age.as_deref(),
                    size: size.as_deref(),
                    selected: self.gallery_sel.as_deref() == Some(base),
                    in_multi: self.gallery_multi.contains(base),
                };
                row_paint(ui, p, info, actions);
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn card_ui(
        &mut self,
        ui: &mut egui::Ui,
        idx: usize,
        actions: &mut Vec<Action>,
        title: Option<String>,
        enter: Option<String>,
        copies: usize,
        fresh_ts: Option<i64>,
        gone: bool,
        size_bytes: Option<u64>,
        cell_w: f32,
        cell_h: f32,
    ) {
        let id = self.projects[idx].id.clone();
        self.ensure_preview(ui.ctx(), &id);
        self.ensure_cloud_preview(&id);
        let tex = self.previews.get(&id).map(|t| (t.id(), t.size_vec2()));
        let running = self.running.contains_key(&id);
        let url = self.running.get(&id).and_then(|r| r.url());
        let port = self.running.get(&id).map(|r| r.port);
        let age = fresh_ts.map(crate::util::format_date);
        let size = size_bytes.map(crate::util::human_size);
        let pinned = self
            .cfg
            .pinned
            .contains(&base_of_project(&self.projects[idx]));
        // "Update available" badge data: gallery repo cards aggregate
        // the whole group (max behind, any dirty); branch cards show
        // this copy's own state.
        let (behind, behind_dirty) = if enter.is_some() {
            let base = base_of_project(&self.projects[idx]);
            let mut max_b = 0usize;
            let mut any_dirty = false;
            for q in self.projects.iter().filter(|q| base_of_project(q) == base) {
                max_b = max_b.max(q.behind);
                any_dirty |= q.dirty;
            }
            (max_b, any_dirty)
        } else {
            (self.projects[idx].behind, self.projects[idx].dirty)
        };
        // In mirror mode a dirty straggler is reset by the next sync,
        // so it is not "stuck" — no amber warning needed.
        let behind_dirty = behind_dirty && !self.cfg.force_sync;
        let failed_id: Option<String> = if enter.is_some() {
            let base = base_of_project(&self.projects[idx]);
            self.projects
                .iter()
                .filter(|q| base_of_project(q) == base)
                .find(|q| self.failed_runs.contains(&q.id))
                .map(|q| q.id.clone())
        } else if self.failed_runs.contains(&id) {
            Some(id.clone())
        } else {
            None
        };
        let base_self = base_of_project(&self.projects[idx]);
        let hidden = self.cfg.hidden.iter().any(|h| h == &base_self);
        let archived = self
            .projects
            .iter()
            .filter(|q| base_of_project(q) == base_self)
            .any(|q| q.repo.as_ref().is_some_and(|r| r.archived));
        let deps_stale = self
            .projects
            .iter()
            .filter(|q| base_of_project(q) == base_self)
            .any(|q| q.deps_stale);
        let status: Option<String> = self.cfg.statuses.get(base_self.as_str()).cloned();
        let family = self.family_count(&base_self);
        let missing_gh = self
            .projects
            .iter()
            .filter(|q| base_of_project(q) == base_self)
            .any(|q| self.missing_on_github(q));
        let me = &self.projects[idx];
        let compare_label: Option<String> = if me.is_local() && me.is_git {
            Some(match &self.compare_from {
                Some(from) if from == &id => "Отменить выбор для сравнения".to_string(),
                Some(from)
                    if self.project(from).map(base_of_project).as_ref() == Some(&base_self) =>
                {
                    format!("Сравнить с «{from}»")
                }
                _ => "Сравнить с другой копией…".to_string(),
            })
        } else {
            None
        };
        let gone = gone
            || self.projects[idx].upstream_gone
            || (enter.is_some()
                && self
                    .projects
                    .iter()
                    .filter(|q| base_of_project(q) == base_self)
                    .any(|q| q.upstream_gone));
        let tag_line: Option<String> = self.cfg.tags.get(base_self.as_str()).map(|ts| {
            ts.iter()
                .map(|t| format!("#{t}"))
                .collect::<Vec<_>>()
                .join(" ")
        });
        let time = ui.ctx().input(|i| i.time);

        ui.push_id(&id, |ui| {
            let p = &self.projects[idx];
            let info = CardInfo {
                tex,
                running,
                url: url.as_deref(),
                port,
                title: title.as_deref(),
                enter: enter.as_deref(),
                copies,
                age: age.as_deref(),
                size: size.as_deref(),
                gone,
                pinned,
                behind,
                behind_dirty,
                failed_id: failed_id.as_deref(),
                hidden,
                archived,
                deps_stale,
                compare_label: compare_label.as_deref(),
                status: status.as_deref(),
                family,
                missing_gh,
                cell_w,
                cell_h,
                time,
                tag_line: tag_line.as_deref(),
                selected: self.gallery_sel.as_deref() == Some(base_self.as_str()),
                in_multi: self.gallery_multi.contains(base_self.as_str()),
                readiness: self
                    .diag
                    .as_ref()
                    .map(|tools| crate::project::run_readiness(&self.projects[idx], tools))
                    .flatten(),
            };
            card_paint(ui, p, info, actions);
        });
    }
}
