//! One repository's page: copies, branches, history, notes.

use super::*;

impl App {
    /// Project page: the repository "folder" with one card per branch.
    /// Installed branches are full cards with previews; the rest are
    /// ghost cards that install (worktree) + run on click.
    pub(crate) fn repo_page(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let base = match self.open_repo.clone() {
            Some(b) => b,
            None => return,
        };
        let members: Vec<usize> = self
            .projects
            .iter()
            .enumerate()
            .filter(|(_, p)| base_of_project(p) == base)
            .map(|(i, _)| i)
            .collect();
        if members.is_empty() {
            self.open_repo = None;
            return;
        }
        let anchor = self.branch_anchor(&base);
        let anchor_is_git = anchor
            .as_ref()
            .and_then(|a| self.project(a))
            .map(|p| p.is_git)
            .unwrap_or(false);
        let branches_loaded = anchor
            .as_ref()
            .map(|a| self.branches.get(a).cloned())
            .unwrap_or(None);
        if anchor_is_git && branches_loaded.is_none() {
            if let Some(a) = &anchor {
                if !self.branches_loading.contains(a) {
                    actions.push(Action::LoadBranches(a.clone()));
                }
            }
        }
        // History is per-branch. The shown branch is the user's pick
        // for this repo, else the anchor copy's current branch, else
        // the freshest branch in the list.
        let anchor_branch = anchor
            .as_ref()
            .and_then(|a| self.project(a))
            .and_then(|p| p.branch.clone());
        let history_branch: Option<String> = match &self.history_sel {
            Some((b, br)) if *b == base => Some(br.clone()),
            _ => anchor_branch
                .clone()
                .or_else(|| branches_loaded.as_ref().and_then(|l| l.first().cloned())),
        };
        let commits_loaded = match (&anchor, &history_branch) {
            (Some(a), Some(br)) => self.commits.get(&(a.clone(), br.clone())).cloned(),
            _ => None,
        };
        if anchor_is_git && commits_loaded.is_none() {
            if let (Some(a), Some(br)) = (&anchor, &history_branch) {
                if !self.commits_loading.contains(&(a.clone(), br.clone())) {
                    actions.push(Action::LoadCommits(a.clone(), br.clone()));
                }
            }
        }

        // Branch items: freshest first (list order), installed copies
        // wherever their branch sits in that order, ghosts otherwise.
        enum Item {
            Installed(usize),
            Ghost(String),
        }
        let mut items: Vec<Item> = Vec::new();
        let mut used: Vec<usize> = Vec::new();
        if let Some(list) = &branches_loaded {
            for b in list {
                match members.iter().find(|&&i| {
                    self.projects[i].is_local()
                        && self.projects[i].branch.as_deref() == Some(b.as_str())
                }) {
                    Some(&i) => {
                        items.push(Item::Installed(i));
                        used.push(i);
                    }
                    None => items.push(Item::Ghost(b.clone())),
                }
            }
        }
        // Local copies whose branch is unknown/not in the list go last.
        for &i in &members {
            if self.projects[i].is_local() && !used.contains(&i) {
                items.push(Item::Installed(i));
            }
        }
        // Folder sizes: measure local copies lazily, show the total.
        for &i in &members {
            if self.projects[i].is_local() {
                let mid = self.projects[i].id.clone();
                if !self.dir_sizes.contains_key(&mid) && !self.measuring.contains(&mid) {
                    actions.push(Action::MeasureSize(mid));
                }
            }
        }
        let total_size: u64 = members
            .iter()
            .filter_map(|&i| self.dir_sizes.get(&self.projects[i].id))
            .sum();
        let gone_list: Vec<String> = anchor
            .as_ref()
            .and_then(|a| self.gone.get(a))
            .cloned()
            .unwrap_or_default();
        let has_local = members.iter().any(|&i| self.projects[i].is_local());
        // Cloud mode (repo not downloaded yet): show its GitHub
        // branches as ghost cards right here on the project page.
        let cloud_id: Option<String> = if has_local {
            None
        } else {
            members
                .iter()
                .find(|&&i| self.projects[i].repo.is_some())
                .map(|&i| self.projects[i].id.clone())
        };
        if !has_local && cloud_id.is_some() {
            if let Some(Ok(list)) = self.cloud_branches.get(&base) {
                for b in list {
                    items.push(Item::Ghost(b.clone()));
                }
            }
            if !self.cloud_branches.contains_key(&base)
                && !self.cloud_branches_loading.contains(&base)
            {
                actions.push(Action::LoadCloudBranches(base.clone()));
            }
        }
        let cloud_note: Option<String> = if has_local {
            None
        } else {
            Some(match self.cloud_branches.get(&base) {
                Some(Ok(list)) if !list.is_empty() => String::new(),
                Some(Ok(_)) => "На GitHub у этого репозитория веток не нашлось.".to_string(),
                Some(Err(e)) => {
                    format!("Не удалось получить ветки с GitHub: {}", first_line(e))
                }
                None => "Загрузка веток с GitHub…".to_string(),
            })
        };
        let cloud_can_clone_plain = match self.cloud_branches.get(&base) {
            Some(Err(_)) => !has_local,
            Some(Ok(l)) => !has_local && l.is_empty(),
            None => false,
        };
        let repo_full = members
            .iter()
            .find_map(|&i| self.projects[i].repo_full_name.clone());

        let mut back = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(C_BG))
            .show(ctx, |ui| {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    if ui.button("← Все проекты").clicked() {
                        back = true;
                    }
                    ui.add_space(10.0);
                    ui.label(RichText::new(base.as_str()).size(17.0).strong().color(C_TEXT));
                    if let Some(full) = &repo_full {
                        ui.label(RichText::new(full.as_str()).size(12.0).color(C_DIM));
                    }
                    if total_size > 0 {
                        ui.label(
                            RichText::new(format!(
                                "· на диске: {}",
                                crate::util::human_size(total_size)
                            ))
                            .size(12.0)
                            .color(C_DIM),
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(14.0);
                        if anchor_is_git {
                            if ui.button("Обновить ветки").clicked() {
                                if let Some(a) = &anchor {
                                    actions.push(Action::RefreshBranches(a.clone()));
                                }
                            }
                        } else if !has_local {
                            if ui.button("Обновить ветки").clicked() {
                                actions.push(Action::LoadCloudBranches(base.clone()));
                            }
                        }
                    });
                });
                // User note for this repository.
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    match self.cfg.notes.get(&base) {
                        Some(note) if !note.trim().is_empty() => {
                            ui.label(RichText::new(note.as_str()).size(12.0).color(C_DIM));
                            if ui
                                .button(RichText::new("✎").size(11.5))
                                .on_hover_text("Изменить заметку")
                                .clicked()
                            {
                                actions.push(Action::EditNote(base.clone()));
                            }
                        }
                        _ => {
                            if ui
                                .button(RichText::new("+ Заметка").size(11.5))
                                .on_hover_text("Коротко: что это за прототип и в каком он состоянии. Будет видна здесь же")
                                .clicked()
                            {
                                actions.push(Action::EditNote(base.clone()));
                            }
                        }
                    }
                    ui.add_space(6.0);
                    if ui
                        .button(RichText::new("README").size(11.5))
                        .on_hover_text("Посмотреть README проекта, не открывая браузер")
                        .clicked()
                    {
                        actions.push(Action::ShowReadme(
                            anchor.clone().unwrap_or_else(|| base.clone()),
                        ));
                    }
                    let has_override = self.cfg.overrides.contains_key(&base);
                    self.ensure_diag_tools();
                    if ui
                        .button(
                            RichText::new(if has_override {
                                "Локальный запуск •"
                            } else {
                                "Локальный запуск…"
                            })
                            .size(11.5),
                        )
                        .on_hover_text("Свои команда/порт/env только для этой машины: хранятся в конфиге хаба, в репозиторий не попадают и перекрывают hub.json")
                        .clicked()
                    {
                        actions.push(Action::EditOverride(base.clone()));
                    }
                });
                // Toolchain preflight for this project's stack.
                if let Some(tools) = &self.diag {
                    let kind = self
                        .projects
                        .iter()
                        .find(|p| base_of_project(p) == base)
                        .map(|p| p.kind);
                    if let Some(kind) = kind {
                        let needed = kind.needed_tools();
                        if !needed.is_empty() {
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                ui.label(RichText::new("Тулчейн:").size(11.5).color(C_DIM));
                                for name in needed {
                                    let found = tools.iter().find(|t| t.name == *name);
                                    let (text, color) = match found {
                                        Some(t) => match &t.version {
                                            Some(v) => (format!("{name} ✓ {v}"), C_DIM),
                                            None => (format!("{name} ✗ не найден"), C_RED),
                                        },
                                        None => (format!("{name} ?"), C_DIM),
                                    };
                                    ui.label(RichText::new(text).size(11.5).color(color));
                                }
                            });
                        }
                    }
                }
                // Free-form user tags for this repository.
                if self.tag_draft.0 != base {
                    self.tag_draft = (base.clone(), String::new());
                }
                let mut add_tag = false;
                let mut remove_tag: Option<String> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(14.0);
                    ui.label(RichText::new("Теги:").size(11.5).color(C_DIM));
                    if let Some(tags) = self.cfg.tags.get(&base) {
                        for tag in tags {
                            if ui
                                .button(RichText::new(format!("#{tag} ×")).size(11.5))
                                .on_hover_text("Убрать тег")
                                .clicked()
                            {
                                remove_tag = Some(tag.clone());
                            }
                        }
                    }
                    let tag_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.tag_draft.1)
                            .hint_text("новый тег")
                            .desired_width(120.0),
                    );
                    if tag_resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        add_tag = true;
                    }
                    if ui.button(RichText::new("Добавить").size(11.5)).clicked() {
                        add_tag = true;
                    }
                });
                if add_tag {
                    let raw = std::mem::take(&mut self.tag_draft.1);
                    if self.cfg.add_tag(&base, &raw) {
                        self.cfg.save();
                    }
                }
                if let Some(tag) = remove_tag {
                    if self.cfg.remove_tag(&base, &tag) {
                        self.cfg.save();
                    }
                }
                // Launch-scene membership for this repository.
                let mut scene_toggle: Option<String> = None;
                let mut scene_create = false;
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(14.0);
                    ui.label(RichText::new("Сцены:").size(11.5).color(C_DIM));
                    for (name, members) in &self.cfg.scenes {
                        let member = members.iter().any(|b| b == &base);
                        if ui
                            .selectable_label(member, RichText::new(name.as_str()).size(11.5))
                            .on_hover_text("Включить/исключить проект из сцены запуска")
                            .clicked()
                        {
                            scene_toggle = Some(name.clone());
                        }
                    }
                    let scene_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.scene_draft)
                            .hint_text("новая сцена")
                            .desired_width(110.0),
                    );
                    if scene_resp.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        scene_create = true;
                    }
                    if ui.button(RichText::new("Создать").size(11.5)).clicked() {
                        scene_create = true;
                    }
                });
                if let Some(name) = scene_toggle {
                    let list = self.cfg.scenes.entry(name).or_default();
                    if let Some(pos) = list.iter().position(|b| b == &base) {
                        list.remove(pos);
                    } else {
                        list.push(base.clone());
                    }
                    self.cfg.save();
                }
                if scene_create {
                    let name = self.scene_draft.trim().to_string();
                    if !name.is_empty() {
                        let list = self.cfg.scenes.entry(name).or_default();
                        if !list.contains(&base) {
                            list.push(base.clone());
                        }
                        self.scene_draft.clear();
                        self.cfg.save();
                    }
                }
                // Other iterations of the same idea (name family).
                let siblings = self.family_siblings(&base);
                if !siblings.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new("Другие версии:")
                                .size(11.5)
                                .color(C_DIM),
                        );
                        for sib in siblings.iter().take(10) {
                            if ui
                                .button(RichText::new(sib.as_str()).size(11.5))
                                .on_hover_text("Открыть эту версию")
                                .clicked()
                            {
                                actions.push(Action::EnterProject(sib.clone()));
                            }
                        }
                        if siblings.len() > 10 {
                            ui.label(
                                RichText::new(format!("…и ещё {}", siblings.len() - 10))
                                    .size(11.5)
                                    .color(C_DIM),
                            );
                        }
                        if ui
                            .button(RichText::new("Скрыть остальные").size(11.5))
                            .on_hover_text("Скрыть из галереи все остальные версии этого прототипа (вернуть — фильтр «Скрытые»)")
                            .clicked()
                        {
                            actions.push(Action::HideFamilySiblings(base.clone()));
                        }
                    });
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    let subtitle = if !has_local {
                        "Проект ещё не скачан: ветки показаны с GitHub. Клик выбирает ветку — скачивание только по кнопке «Скачать»."
                    } else if self.cfg.run_after_install {
                        "Ветки: свежие сверху. Пустые карточки: клик выбирает ветку, скачивание — по кнопке «Скачать» (копия после установки запустится)."
                    } else {
                        "Ветки: свежие сверху. Пустые карточки: клик выбирает ветку, скачивание — по кнопке «Скачать» (без запуска)."
                    };
                    ui.label(RichText::new(subtitle).size(12.0).color(C_DIM));
                });
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail = ui.available_width();
                        let cols =
                            (((avail - 28.0) + GAP) / (CARD_W + GAP)).floor().max(1.0) as usize;
                        for chunk in items.chunks(cols.max(1)) {
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                ui.spacing_mut().item_spacing.x = GAP;
                                for item in chunk {
                                    match item {
                                        Item::Installed(i) => {
                                            let title = self.projects[*i]
                                                .branch
                                                .clone()
                                                .or_else(|| {
                                                    Some(self.projects[*i].name.clone())
                                                });
                                            let ts = self.projects[*i].last_commit_ts;
                                            let gone = self.projects[*i]
                                                .branch
                                                .as_ref()
                                                .map(|b| gone_list.contains(b))
                                                .unwrap_or(false);
                                            self.card_ui(
                                                ui,
                                                *i,
                                                actions,
                                                title,
                                                None,
                                                1,
                                                ts,
                                                gone,
                                                self.dir_sizes
                                                    .get(&self.projects[*i].id)
                                                    .copied(),
                                                CARD_W,
                                                CARD_H,
                                            );
                                        }
                                        Item::Ghost(b) => {
                                            if let Some(a) = &anchor {
                                                ghost_branch_card(
                                                    ui,
                                                    a,
                                                    b,
                                                    false,
                                                    self.cfg.run_after_install,
                                                    self.ghost_sel
                                                        .as_ref()
                                                        .is_some_and(|(ga, gb)| {
                                                            ga == a && gb == b
                                                        }),
                                                    None,
                                                    actions,
                                                );
                                            } else if let Some(cid) = &cloud_id {
                                                let size_hint = self
                                                    .project(cid)
                                                    .and_then(|p| p.repo.as_ref())
                                                    .map(|r| r.size)
                                                    .filter(|kb| *kb > 0)
                                                    .map(|kb| {
                                                        crate::util::human_size(kb * 1024)
                                                    });
                                                ghost_branch_card(
                                                    ui,
                                                    cid,
                                                    b,
                                                    true,
                                                    self.cfg.run_after_install,
                                                    self.ghost_sel
                                                        .as_ref()
                                                        .is_some_and(|(ga, gb)| {
                                                            ga == cid && gb == b
                                                        }),
                                                    size_hint.as_deref(),
                                                    actions,
                                                );
                                            }
                                        }
                                    }
                                }
                            });
                            ui.add_space(GAP);
                        }
                        if !has_local {
                            if let Some(note) = &cloud_note {
                                if !note.is_empty() {
                                    ui.add_space(16.0);
                                    ui.horizontal(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(
                                            RichText::new(note.as_str())
                                                .size(12.5)
                                                .color(C_DIM),
                                        );
                                    });
                                }
                            }
                            if cloud_can_clone_plain {
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(14.0);
                                    if ui.button("Скачать репозиторий").clicked() {
                                        if let Some(cid) = &cloud_id {
                                            actions.push(Action::Clone(cid.clone()));
                                        }
                                    }
                                });
                            }
                        } else if branches_loaded.is_none() && anchor_is_git {
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                ui.label(RichText::new("Загрузка веток…").size(12.5).color(C_DIM));
                            });
                        }
                        if anchor_is_git {
                            // History: clicking a commit sets up a detached
                            // copy at it (like a branch variant) — rollback
                            // without touching the current folder.
                            ui.add_space(18.0);
                            ui.horizontal(|ui| {
                                ui.add_space(14.0);
                                ui.label(
                                    RichText::new("ИСТОРИЯ — клик по коммиту создаёт копию в этом состоянии")
                                        .size(11.0)
                                        .strong()
                                        .color(C_DIM),
                                );
                            });
                            ui.add_space(6.0);
                            if let Some(list) = &branches_loaded {
                                if list.len() > 1 {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(
                                            RichText::new("Ветка:").size(11.5).color(C_DIM),
                                        );
                                        for b in list {
                                            let selected =
                                                history_branch.as_deref() == Some(b.as_str());
                                            if ui.selectable_label(selected, b.as_str()).clicked()
                                            {
                                                actions.push(Action::SelectHistoryBranch(
                                                    base.clone(),
                                                    b.clone(),
                                                ));
                                            }
                                        }
                                    });
                                    ui.add_space(4.0);
                                }
                            }
                            match &commits_loaded {
                                None => {
                                    ui.horizontal(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(RichText::new("Загрузка истории…").size(12.5).color(C_DIM));
                                    });
                                }
                                Some(list) if list.is_empty() => {
                                    ui.horizontal(|ui| {
                                        ui.add_space(14.0);
                                        ui.label(RichText::new("Коммитов нет").size(12.5).color(C_DIM));
                                    });
                                }
                                Some(list) => {
                                    let now_ts = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_secs() as i64)
                                        .unwrap_or(0);
                                    for c in list {
                                        ui.horizontal(|ui| {
                                            ui.add_space(14.0);
                                            let vid = format!("{}@{}", base, c.short);
                                            let exists = self.project(&vid).is_some();
                                            let subj: String = c.subject.chars().take(88).collect();
                                            let mut meta = crate::util::age_string(c.ts, now_ts);
                                            if let Some(l) = &c.label {
                                                meta.push_str(&format!(" · {l}"));
                                            }
                                            if exists {
                                                meta.push_str(" · есть копия");
                                            }
                                            let title = format!("{}  {}", c.short, subj);
                                            if ui
                                                .button(RichText::new(title.as_str()).size(12.5))
                                                .on_hover_text(
                                                    if self.cfg.run_after_install {
                                                        "Создать копию на этом коммите и запустить её"
                                                    } else {
                                                        "Создать копию на этом коммите (без запуска)"
                                                    },
                                                )
                                                .clicked()
                                            {
                                                if let Some(a) = &anchor {
                                                    actions.push(Action::OpenCommit(
                                                        a.clone(),
                                                        c.clone(),
                                                    ));
                                                }
                                            }
                                            ui.label(RichText::new(meta).size(11.5).color(C_DIM));
                                            if let Some(full) = &repo_full {
                                                if ui
                                                    .button(
                                                        RichText::new("GitHub")
                                                            .size(11.0)
                                                            .color(C_BLUE),
                                                    )
                                                    .on_hover_text("Открыть этот коммит на GitHub")
                                                    .clicked()
                                                {
                                                    actions.push(Action::OpenUrl(format!(
                                                        "https://github.com/{full}/commit/{}",
                                                        c.sha
                                                    )));
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                        }
                        ui.add_space(8.0);
                    });
            });
        if back {
            self.open_repo = None;
        }
    }
}
