//! Git operations: clone/pull, branches, variants, deletion.

use super::*;

impl App {
    pub(crate) fn do_clone(&mut self, id: &str, then_run: bool) {
        let repo = match self.project(id).and_then(|p| p.repo.clone()) {
            Some(r) => r,
            None => return,
        };
        if then_run {
            self.run_after_clone.insert(id.to_string());
        }
        self.set_state(id, State::Busy("Клонирование"));
        let cfg = self.cfg.clone();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&cfg.token);
            let dir = cfg.projects_path();
            let _ = std::fs::create_dir_all(&dir);
            let dest = dir.join(&repo.name);
            let result = if dest.exists() {
                Ok(load_local(dest, &git))
            } else {
                clone_atomic(
                    &git,
                    &repo.clone_url,
                    &dest,
                    want_partial_clone(&cfg, &repo),
                )
                .map(|_| load_local(dest, &git))
            };
            let result = result.map(|p| attach_repo(p, &repo));
            send(
                &tx,
                &ctx,
                Msg::Cloned {
                    key: repo.name.clone(),
                    result,
                },
            );
        });
    }

    // -- running projects ---------------------------------------------------

    pub(crate) fn do_pull(&mut self, id: &str) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if !Git::is_repo(&path) {
            self.toast("Это не git-репозиторий");
            return;
        }
        self.set_state(id, State::Busy("Обновление"));
        let token = self.cfg.token.clone();
        let force = self.cfg.force_sync;
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let out = git.sync_repo_keep(
                &path,
                force,
                Some(&crate::config::discarded_dir()),
                path.file_name()
                    .map(|s| s.to_string_lossy())
                    .as_deref()
                    .unwrap_or("repo"),
            );
            let msg = if out.discarded {
                "Сброшено к состоянию GitHub (локальные изменения удалены)"
            } else if !out.upstream {
                "Не обновлено: копия не привязана к GitHub (ветка удалена на удалённом или нет origin) — локальные изменения сохранены"
            } else if out.dirty {
                "Обновление пропущено: есть локальные изменения (настройках «Сбрасывать при обновлении» — сбросить к GitHub)"
            } else if out.updated {
                "Обновлено до последней версии"
            } else {
                "Уже актуально"
            };
            send(&tx, &ctx, Msg::Toast(msg.to_string()));
            send(
                &tx,
                &ctx,
                Msg::Checked {
                    id: id2,
                    updated: out.updated,
                    dirty: out.dirty,
                    branch: out.branch,
                    behind: out.behind,
                    discarded: out.discarded,
                    saved_patch: out.saved_patch,
                    deps_changed: out.deps_changed,
                    new_commits: out.new_commits,
                    new_count: out.new_count,
                },
            );
        });
    }

    pub(crate) fn load_branches(&mut self, id: &str) {
        if self.branches_loading.contains(id) {
            return;
        }
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if !Git::is_repo(&path) {
            return;
        }
        self.branches_loading.insert(id.to_string());
        let token = self.cfg.token.clone();
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let _ = git.fetch(&path);
            let branches = git.branches(&path);
            let gone = git.gone_branches(&path);
            send(
                &tx,
                &ctx,
                Msg::Branches {
                    id: id2,
                    branches,
                    gone,
                },
            );
        });
    }

    /// Clone every visible repository that has no local copy yet
    /// (current search + filter), three downloads at a time.
    pub(crate) fn bulk_clone_visible(&mut self) {
        let groups = self.repo_groups();
        let mut items: Vec<(String, crate::github::RepoInfo)> = Vec::new();
        for base in &self.visible_bases {
            let g = match groups.iter().find(|g| &g.0 == base) {
                Some(g) => g,
                None => continue,
            };
            if g.2 > 0 {
                continue;
            }
            let p = &self.projects[g.1];
            if matches!(p.state, State::Busy(_)) {
                continue;
            }
            if let Some(repo) = &p.repo {
                items.push((p.id.clone(), repo.clone()));
            }
        }
        if items.is_empty() {
            self.toast("Все видимые проекты уже скачаны");
            return;
        }
        for (id, _) in &items {
            self.set_state(id, State::Busy("Клонирование"));
        }
        let total = items.len();
        let cfg = self.cfg.clone();
        self.spawn(move |tx, ctx| {
            use std::sync::atomic::{AtomicUsize, Ordering};
            let done = AtomicUsize::new(0);
            let tx = &tx;
            let ctx = &ctx;
            crate::util::par_for_each(&items, 3, |(_, repo)| {
                let git = Git::new(&cfg.token);
                let dir = cfg.projects_path();
                let _ = std::fs::create_dir_all(&dir);
                let dest = dir.join(&repo.name);
                let result = if dest.exists() {
                    Ok(load_local(dest, &git))
                } else {
                    clone_atomic(&git, &repo.clone_url, &dest, want_partial_clone(&cfg, repo))
                        .map(|_| load_local(dest, &git))
                };
                if result.is_ok() {
                    done.fetch_add(1, Ordering::Relaxed);
                }
                let result = result.map(|p| attach_repo(p, repo));
                send(
                    tx,
                    ctx,
                    Msg::Cloned {
                        key: repo.name.clone(),
                        result,
                    },
                );
            });
            send(
                tx,
                ctx,
                Msg::Toast(format!(
                    "Массовое скачивание завершено: {} из {total}",
                    done.load(Ordering::Relaxed)
                )),
            );
        });
        self.toast(format!("Скачиваю видимые проекты: {total}"));
    }

    /// git-pull the main copy of every visible repository (current
    /// search + filter), four at a time. Dirty trees are skipped by
    /// the usual FF-only sync rules.
    pub(crate) fn bulk_pull_visible(&mut self) {
        let mut items: Vec<(String, PathBuf)> = Vec::new();
        for base in &self.visible_bases {
            let anchor = match self.branch_anchor(base) {
                Some(a) => a,
                None => continue,
            };
            let p = match self.project(&anchor) {
                Some(p) => p,
                None => continue,
            };
            if !p.is_git || matches!(p.state, State::Busy(_)) || self.running.contains_key(&p.id) {
                continue;
            }
            if let Some(path) = &p.path {
                if Git::is_repo(path) {
                    items.push((p.id.clone(), path.clone()));
                }
            }
        }
        if items.is_empty() {
            self.toast("Нет видимых локальных git-проектов для обновления");
            return;
        }
        let total = items.len();
        self.spawn_pulls(items);
        self.toast(format!("Обновляю видимые проекты: {total}"));
    }

    /// Shared pooled git-pull worker: marks items Busy, syncs four at
    /// a time, reports each via Msg::Checked and one summary toast.
    pub(crate) fn spawn_pulls(&mut self, items: Vec<(String, PathBuf)>) {
        for (id, _) in &items {
            self.set_state(id, State::Busy("Обновление"));
        }
        let total = items.len();
        let token = self.cfg.token.clone();
        let force = self.cfg.force_sync;
        self.spawn(move |tx, ctx| {
            use std::sync::atomic::{AtomicUsize, Ordering};
            let updated = AtomicUsize::new(0);
            let tx = &tx;
            let ctx = &ctx;
            crate::util::par_for_each(&items, 4, |(id, path)| {
                let git = Git::new(&token);
                let out = git.sync_repo_keep(
                    path,
                    force,
                    Some(&crate::config::discarded_dir()),
                    path.file_name()
                        .map(|s| s.to_string_lossy())
                        .as_deref()
                        .unwrap_or("repo"),
                );
                if out.updated {
                    updated.fetch_add(1, Ordering::Relaxed);
                }
                send(
                    tx,
                    ctx,
                    Msg::Checked {
                        id: id.clone(),
                        updated: out.updated,
                        dirty: out.dirty,
                        branch: out.branch,
                        behind: out.behind,
                        discarded: out.discarded,
                        saved_patch: out.saved_patch,
                        deps_changed: out.deps_changed,
                        new_commits: out.new_commits,
                        new_count: out.new_count,
                    },
                );
            });
            send(
                tx,
                ctx,
                Msg::Toast(format!(
                    "Массовое обновление завершено: обновлено {} из {total}",
                    updated.load(Ordering::Relaxed)
                )),
            );
        });
    }

    /// Pull every clean local copy that is behind its upstream (the
    /// top-bar "↓ Обновления: K" counter click). Dirty stragglers are
    /// only counted — they need a human, not a mass action.
    pub(crate) fn pull_all_behind(&mut self) {
        let mut items: Vec<(String, PathBuf)> = Vec::new();
        let mut dirty_behind = 0usize;
        for p in &self.projects {
            if !p.is_git || p.behind == 0 || matches!(p.state, State::Busy(_)) {
                continue;
            }
            if p.dirty && !self.cfg.force_sync {
                dirty_behind += 1;
                continue;
            }
            if self.running.contains_key(&p.id) {
                continue;
            }
            if let Some(path) = &p.path {
                if Git::is_repo(path) {
                    items.push((p.id.clone(), path.clone()));
                }
            }
        }
        if items.is_empty() {
            self.toast(if dirty_behind > 0 {
                "Все отстающие копии — с локальными изменениями: обновите вручную из карточек"
            } else {
                "Все проекты актуальны"
            });
            return;
        }
        let total = items.len();
        self.spawn_pulls(items);
        self.toast(format!(
            "Обновляю отстающие копии: {total}{}",
            if dirty_behind > 0 {
                format!(" (пропущено с локальными изменениями: {dirty_behind})")
            } else {
                String::new()
            }
        ));
    }

    /// Pull every behind local copy of one repo group (gallery badge
    /// click). Dirty copies ride along: sync_repo never touches their
    /// files, it only re-reports the behind count.
    pub(crate) fn pull_group_behind(&mut self, base: &str) {
        let items: Vec<(String, PathBuf)> = self
            .projects
            .iter()
            .filter(|p| {
                base_of_project(p) == base
                    && p.is_git
                    && p.behind > 0
                    && !matches!(p.state, State::Busy(_))
                    && !self.running.contains_key(&p.id)
            })
            .filter_map(|p| p.path.clone().map(|path| (p.id.clone(), path)))
            .collect();
        if items.is_empty() {
            self.toast("Нет копий для обновления (запущены или уже актуальны)");
            return;
        }
        let total = items.len();
        self.spawn_pulls(items);
        self.toast(format!("Обновляю копии «{base}»: {total}"));
    }

    /// Delete every local copy of the Disk-selected repositories:
    /// variants first (worktree removal still finds its parent),
    /// one sequential worker, one summary toast.
    pub(crate) fn do_delete_selected(&mut self) {
        if self.bulk_delete.is_some() {
            return;
        }
        let targets: Vec<(String, PathBuf)> = self
            .projects
            .iter()
            .filter(|p| p.is_local() && self.disk_selected.contains(&base_of_project(p)))
            .filter_map(|p| p.path.clone().map(|path| (p.id.clone(), path)))
            .collect();
        if targets.is_empty() {
            return;
        }
        let mut items: Vec<(String, PathBuf, Option<PathBuf>)> = Vec::new();
        for (id, path) in targets {
            self.do_stop(&id);
            self.set_state(&id, State::Busy("Удаление"));
            let parent: Option<PathBuf> = if Git::is_worktree(&path) {
                let folder = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let base = folder.split('@').next().unwrap_or("").to_string();
                let cand = self.cfg.projects_path().join(base);
                if cand.is_dir() && cand != path {
                    Some(cand)
                } else {
                    None
                }
            } else {
                None
            };
            items.push((id, path, parent));
        }
        items.sort_by_key(|(id, _, _)| !id.contains('@'));
        self.bulk_delete = Some((items.len(), items.len()));
        self.disk_selected.clear();
        let token = self.cfg.token.clone();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            for (id, path, parent) in items {
                let mut done = false;
                if let Some(par) = &parent {
                    done = git.worktree_remove(par, &path).is_ok();
                }
                let result = if done { Ok(()) } else { remove_dir(&path) };
                if let Some(par) = &parent {
                    git.worktree_prune(par);
                }
                send(&tx, &ctx, Msg::Deleted { id, result });
            }
        });
    }

    /// Branch selection from the card menu. Never mutates this folder's
    /// working tree (no in-place checkout — local changes stay untouched):
    /// the branch is opened as a sibling variant card that can run side
    /// by side with this one and be deleted when no longer needed.
    pub(crate) fn do_open_branch(&mut self, id: &str, branch: &str) {
        let base_of = |p: &Project| p.variant_of.clone().or_else(|| p.folder_name());
        // Already the branch of this folder: just run/show this card.
        let (cur, base) = match self.project(id) {
            Some(p) => (p.branch.as_deref() == Some(branch), base_of(p)),
            None => return,
        };
        if cur {
            self.card_clicked(id);
            return;
        }
        // A sibling card (the main copy or another variant) may already
        // have this branch checked out: run/show that one instead of
        // creating a redundant copy.
        let sibling = base.and_then(|base| {
            self.projects
                .iter()
                .find(|q| {
                    q.id != id
                        && q.branch.as_deref() == Some(branch)
                        && base_of(q).as_deref() == Some(base.as_str())
                })
                .map(|q| q.id.clone())
        });
        if let Some(sid) = sibling {
            self.card_clicked(&sid);
            return;
        }
        // Otherwise create the variant (it starts when ready only
        // if "run after install" is enabled in Settings).
        self.do_variant(id, branch);
    }

    /// Fetch the branch list of a not-yet-cloned repo from GitHub so
    /// its project page can show branch cards before any download.
    pub(crate) fn load_cloud_branches(&mut self, base: &str) {
        if self.cloud_branches_loading.contains(base) {
            return;
        }
        let repo = match self
            .projects
            .iter()
            .find(|p| base_of_project(p) == base)
            .and_then(|p| p.repo.clone())
        {
            Some(r) => r,
            None => return,
        };
        self.cloud_branches_loading.insert(base.to_string());
        self.cloud_branches.remove(base);
        let token = self.cfg.token.clone();
        let base2 = base.to_string();
        self.spawn(move |tx, ctx| {
            let result = crate::github::fetch_branches(
                &token,
                &repo.full_name,
                repo.default_branch.as_deref(),
            );
            send(
                &tx,
                &ctx,
                Msg::CloudBranches {
                    base: base2,
                    result,
                },
            );
        });
    }

    /// A branch pick on a cloud project page: clone the repository,
    /// then prepare the chosen branch as its own copy. No auto-run
    /// (unless the setting says so — handled at VariantCreated).
    pub(crate) fn do_clone_branch(&mut self, id: &str, branch: &str) {
        let repo = match self.project(id).and_then(|p| p.repo.clone()) {
            Some(r) => r,
            None => return,
        };
        if repo.default_branch.as_deref() != Some(branch) {
            self.branch_after_clone
                .insert(repo.name.clone(), branch.to_string());
        }
        self.do_clone(id, false);
    }

    pub(crate) fn load_commits(&mut self, id: &str, branch: &str) {
        let key = (id.to_string(), branch.to_string());
        if self.commits_loading.contains(&key) || self.commits.contains_key(&key) {
            return;
        }
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if !Git::is_repo(&path) {
            return;
        }
        self.commits_loading.insert(key);
        let token = self.cfg.token.clone();
        let id2 = id.to_string();
        let branch2 = branch.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let commits = git.recent_commits(&path, &branch2, 30);
            send(
                &tx,
                &ctx,
                Msg::Commits {
                    id: id2,
                    branch: branch2,
                    commits,
                },
            );
        });
    }

    /// "Roll back" to a commit — as a detached copy next to the
    /// existing ones (base@<short>). Like branch variants, the
    /// current folder is never modified.
    pub(crate) fn do_commit_variant(&mut self, id: &str, c: &crate::git::CommitInfo) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        let folder = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let base = folder.split('@').next().unwrap_or("project").to_string();
        let dest = self
            .cfg
            .projects_path()
            .join(format!("{}@{}", base, c.short));
        if dest.exists() {
            let vid = format!("{}@{}", base, c.short);
            if self.project(&vid).is_some() {
                self.card_clicked(&vid);
            } else {
                self.toast("Такая копия уже существует");
            }
            return;
        }
        self.set_state(id, State::Busy("Вариант"));
        let token = self.cfg.token.clone();
        let source = id.to_string();
        let sha = c.sha.clone();
        let short = c.short.clone();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let _ = git.fetch(&path);
            let made =
                git.worktree_add_detached(&path, &dest, &sha)
                    .or_else(|_| -> Result<(), String> {
                        // Fallback: local clone pinned at the commit.
                        let src = path.to_string_lossy().to_string();
                        clone_atomic(&git, &src, &dest, false)?;
                        if let Some(url) = git.remote_url(&path) {
                            let _ = git.set_remote(&dest, &url);
                        }
                        git.checkout_detached(&dest, &sha)
                    });
            let result = made.map(|_| {
                let mut p = load_local(dest.clone(), &git);
                p.branch = Some(format!("@{short}"));
                p
            });
            send(&tx, &ctx, Msg::VariantCreated { source, result });
        });
    }

    pub(crate) fn do_variant(&mut self, id: &str, branch: &str) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        let folder = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let base = folder.split('@').next().unwrap_or("project").to_string();
        let dest = self
            .cfg
            .projects_path()
            .join(format!("{}@{}", base, slug(branch)));
        if dest.exists() {
            self.toast("Такой вариант уже существует");
            return;
        }
        self.set_state(id, State::Busy("Вариант"));
        let token = self.cfg.token.clone();
        let source = id.to_string();
        let br = branch.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let _ = git.fetch(&path);
            let made = git
                .worktree_add(&path, &dest, &br)
                .or_else(|_| -> Result<(), String> {
                    // Fallback: local clone (works even if the branch is
                    // already checked out in the main copy).
                    let src = path.to_string_lossy().to_string();
                    clone_atomic(&git, &src, &dest, false)?;
                    if let Some(url) = git.remote_url(&path) {
                        let _ = git.set_remote(&dest, &url);
                    }
                    let _ = git.switch(&dest, &br);
                    Ok(())
                });
            let result = made.map(|_| load_local(dest.clone(), &git));
            send(&tx, &ctx, Msg::VariantCreated { source, result });
        });
    }

    pub(crate) fn do_delete(&mut self, id: &str) {
        self.do_stop(id);
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        self.set_state(id, State::Busy("Удаление"));
        let parent: Option<PathBuf> = if Git::is_worktree(&path) {
            let folder = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let base = folder.split('@').next().unwrap_or("").to_string();
            let cand = self.cfg.projects_path().join(base);
            if cand.is_dir() && cand != path {
                Some(cand)
            } else {
                None
            }
        } else {
            None
        };
        let token = self.cfg.token.clone();
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&token);
            let mut done = false;
            if let Some(par) = &parent {
                done = git.worktree_remove(par, &path).is_ok();
            }
            let result = if done { Ok(()) } else { remove_dir(&path) };
            if let Some(par) = &parent {
                git.worktree_prune(par);
            }
            send(&tx, &ctx, Msg::Deleted { id: id2, result });
        });
    }

    // -- misc actions -------------------------------------------------------

    pub(crate) fn open_editor(&mut self, id: &str) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if find_exe("code").is_none() {
            let _ = open::that(&path);
            self.toast("VS Code не найден — открыта папка");
            return;
        }
        let spec = CmdSpec::Args("code".into(), vec![path.to_string_lossy().to_string()]);
        let _ = build_command(&spec).spawn();
    }

    pub(crate) fn open_terminal(&mut self, id: &str) {
        let path = match self.project(id).and_then(|p| p.path.clone()) {
            Some(p) => p,
            None => return,
        };
        if let Err(e) = crate::util::open_terminal_at(&path) {
            self.toast(format!("Не удалось открыть терминал: {e}"));
        }
    }

    /// Create a repository from a GitHub template and clone it
    /// into the projects folder; its page opens when the clone
    /// lands (Msg::TemplateCreated).
    pub(crate) fn do_create_from_template(&mut self) {
        if self.cfg.token.is_empty() {
            self.toast("Нужен GitHub-токен в настройках");
            return;
        }
        let Some(template) = self.template_pick.clone() else {
            return;
        };
        let name = self.template_name.trim().to_string();
        let owner = self.template_owner.trim().to_string();
        let private = self.template_private;
        let token = self.cfg.token.clone();
        self.template_busy = true;
        self.toast(format!("Создаю «{name}» из шаблона {template}…"));
        self.spawn(move |tx, ctx| {
            let result =
                crate::github::generate_from_template(&token, &template, &name, &owner, private);
            send(&tx, &ctx, Msg::TemplateCreated { name, result });
        });
    }

    /// Archive a repository on GitHub (read-only), then hide it
    /// locally on success (Msg::ArchivedOnGitHub).
    pub(crate) fn do_archive_on_github(&mut self, base: &str, full_name: &str) {
        if self.cfg.token.is_empty() {
            self.toast("Нужен GitHub-токен в настройках");
            return;
        }
        let token = self.cfg.token.clone();
        let base = base.to_string();
        let full = full_name.to_string();
        self.toast(format!("Архивирую {full} на GitHub…"));
        self.spawn(move |tx, ctx| {
            let result = crate::github::archive_repo(&token, &full);
            send(&tx, &ctx, Msg::ArchivedOnGitHub { base, result });
        });
    }
}
