//! Discovery: local scan, GitHub sync and result merging.

use super::*;

/// Scan every configured root; the first root wins a folder name,
/// later duplicates are skipped and reported as collisions
/// (folder, winning root, skipped root) for diagnostics.
fn scan_all_roots(cfg: &Config, git: &Git) -> (Vec<Project>, Vec<(String, String, String)>) {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut kept_root: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut out = Vec::new();
    let mut collisions = Vec::new();
    for root in cfg.projects_paths() {
        if !root.is_dir() {
            continue;
        }
        for p in scan_dir(&root, git) {
            if seen.insert(p.id.clone()) {
                kept_root.insert(p.id.clone(), root.to_string_lossy().to_string());
                out.push(p);
            } else {
                collisions.push((
                    p.id.clone(),
                    kept_root.get(&p.id).cloned().unwrap_or_default(),
                    root.to_string_lossy().to_string(),
                ));
            }
        }
    }
    (out, collisions)
}

impl App {
    pub(crate) fn start_scan(&mut self) {
        let cfg = self.cfg.clone();
        self.spawn(move |tx, ctx| {
            let _ = std::fs::create_dir_all(cfg.projects_path());
            let git = Git::new(&cfg.token);
            let (projects, collisions) = scan_all_roots(&cfg, &git);
            send(&tx, &ctx, Msg::Scanned(projects));
            send(&tx, &ctx, Msg::ScanCollisions(collisions));
        });
    }

    /// Full sync: fetch repo list → clone missing → fast-forward clean repos.
    pub(crate) fn start_sync(&mut self) {
        if self.syncing {
            return;
        }
        if self.cfg.token.is_empty() {
            self.start_scan();
            return;
        }
        self.syncing = true;
        self.last_sync = Instant::now();
        self.sync_progress = None;
        let cfg = self.cfg.clone();
        self.spawn(move |tx, ctx| {
            let git = Git::new(&cfg.token);
            let dir = cfg.projects_path();
            let _ = std::fs::create_dir_all(&dir);
            // Cheap account probe first: powers the "private repos missing"
            // diagnostics in Settings (one tiny extra request per sync).
            send(
                &tx,
                &ctx,
                Msg::TokenChecked(crate::github::check_token(&cfg.token)),
            );
            // Silent self-update probe against our own repo/branch.
            send(
                &tx,
                &ctx,
                Msg::UpdateChecked(crate::github::fetch_latest_commit(
                    &cfg.token,
                    crate::self_update::SELF_REPO,
                    crate::self_update::current_branch(),
                )),
            );
            // Conditional revalidation: an unchanged repo list costs
            // one 304 instead of re-downloading every page.
            let cache = crate::github::load_repo_cache();
            let etag = cache.as_ref().and_then(|c| c.etag.clone());
            match crate::github::fetch_repos(&cfg.token, etag.as_deref()) {
                Ok(fetch) => {
                    use crate::github::ReposFetch;
                    let repos = match fetch {
                        ReposFetch::Fresh { repos, etag, rate } => {
                            crate::github::save_repo_cache(etag.clone(), &repos);
                            send(
                                &tx,
                                &ctx,
                                Msg::Repos(Ok(ReposFetch::Fresh {
                                    repos: repos.clone(),
                                    etag,
                                    rate,
                                })),
                            );
                            repos
                        }
                        ReposFetch::NotModified { rate } => {
                            send(&tx, &ctx, Msg::Repos(Ok(ReposFetch::NotModified { rate })));
                            cache.map(|c| c.repos).unwrap_or_default()
                        }
                    };
                    if cfg.auto_clone {
                        let todo: Vec<&RepoInfo> = repos
                            .iter()
                            .filter(|r| {
                                filter_match(&cfg.repo_filter, &r.name)
                                    && !dir.join(&r.name).exists()
                            })
                            .collect();
                        for repo in &todo {
                            send(&tx, &ctx, Msg::CloneStarted(repo.name.clone()));
                        }
                        // A first sync over hundreds of repos is mostly
                        // network wait — clone a few in parallel.
                        let txc = tx.clone();
                        let ctxc = ctx.clone();
                        par_for_each(&todo, 3, |repo| {
                            let dest = dir.join(&repo.name);
                            let result = clone_atomic(
                                &git,
                                &repo.clone_url,
                                &dest,
                                want_partial_clone(&cfg, repo),
                            )
                            .map(|_| attach_repo(load_local(dest.clone(), &git), repo));
                            send(
                                &txc,
                                &ctxc,
                                Msg::Cloned {
                                    key: repo.name.clone(),
                                    result,
                                },
                            );
                        });
                    }
                    let (locals, _) = scan_all_roots(&cfg, &git);
                    let patch_dir = crate::config::discarded_dir();
                    let checks: Vec<(String, PathBuf)> = locals
                        .iter()
                        .filter_map(|lp| {
                            lp.path
                                .clone()
                                .filter(|p| Git::is_repo(p))
                                .map(|p| (lp.id.clone(), p))
                        })
                        .collect();
                    // fetch + ff-check every local repo, a few at a time.
                    let txc = tx.clone();
                    let ctxc = ctx.clone();
                    let force = cfg.force_sync;
                    let auto_update = cfg.auto_update;
                    let total = checks.len();
                    let done_counter = std::sync::atomic::AtomicUsize::new(0);
                    par_for_each(&checks, 4, |(id, path)| {
                        let out = if auto_update {
                            git.sync_repo_keep(path, force, Some(&patch_dir), id)
                        } else {
                            git.fetch_state(path)
                        };
                        let n = done_counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                        send(&txc, &ctxc, Msg::SyncProgress { done: n, total });
                        send(
                            &txc,
                            &ctxc,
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
                }
                Err(e) => send(&tx, &ctx, Msg::Repos(Err(e))),
            }
            send(&tx, &ctx, Msg::SyncDone);
        });
    }

    /// If the account owns private repos but sync returned none, the token
    /// almost surely cannot see private repos — say so (once per session).
    pub(crate) fn maybe_private_hint(&mut self) {
        if self.private_hint_shown {
            return;
        }
        let info = match (&self.token_info, self.last_sync_private) {
            (Some(i), Some(f)) if i.lacks_private_access(f) => i.clone(),
            _ => return,
        };
        self.private_hint_shown = true;
        self.token_status = Some(format!(
            "{} · ⚠ синхронизация не вернула ни одного приватного репозитория. Токену нужен доступ к приватным: classic со scope «repo» или fine-grained (All repositories + Contents: Read).",
            info.summary()
        ));
        self.toast("GitHub не отдал приватные репозитории — проверьте права токена в настройках");
    }

    pub(crate) fn start_token_check(&mut self) {
        if self.draft.token.is_empty() {
            self.token_status = Some("Токен пустой.".to_string());
            return;
        }
        self.token_checking = true;
        self.token_status = Some("Проверяю токен…".to_string());
        let token = self.draft.token.clone();
        self.spawn(move |tx, ctx| {
            send(
                &tx,
                &ctx,
                Msg::TokenChecked(crate::github::check_token(&token)),
            );
        });
    }

    pub(crate) fn merge_scanned(&mut self, list: Vec<Project>) {
        let mut seen: HashSet<String> = HashSet::new();
        let mut refresh_previews: Vec<String> = Vec::new();
        for np in list {
            seen.insert(np.id.clone());
            if let Some(old) = self.projects.iter_mut().find(|p| p.id == np.id) {
                old.path = np.path;
                old.kind = np.kind;
                old.hub = np.hub;
                old.branch = np.branch;
                old.repo_full_name = np.repo_full_name;
                old.variant_of = np.variant_of;
                old.upstream_gone = np.upstream_gone;
                old.git_broken = np.git_broken;
                old.is_git = np.is_git;
                old.root_commit = np.root_commit;
                old.name = np.name;
                if old.preview_path != np.preview_path {
                    // A new/changed preview (e.g. preview.png committed to
                    // the repo) wins over the cached screenshot.
                    old.preview_path = np.preview_path;
                    refresh_previews.push(np.id.clone());
                }
            } else {
                self.projects.push(np);
            }
        }
        for id in refresh_previews {
            self.previews.remove(&id);
            self.preview_tried.remove(&id);
        }
        let running = &self.running;
        self.projects
            .retain(|p| p.path.is_none() || seen.contains(&p.id) || running.contains_key(&p.id));
        self.sort_projects();
    }

    pub(crate) fn merge_repos(&mut self, repos: Vec<RepoInfo>) {
        for repo in repos {
            let found = self.projects.iter_mut().find(|p| {
                p.repo_full_name.as_deref() == Some(repo.full_name.as_str())
                    || p.id == repo.name
                    || p.folder_name().as_deref() == Some(repo.name.as_str())
            });
            match found {
                Some(p) => {
                    p.language = repo.language.clone();
                    p.description = repo.description.clone();
                    p.repo_full_name = Some(repo.full_name.clone());
                    if let Some(ts) = repo
                        .pushed_at
                        .as_deref()
                        .and_then(crate::util::parse_github_time)
                    {
                        p.last_commit_ts = Some(p.last_commit_ts.map_or(ts, |old| old.max(ts)));
                    }
                    p.repo = Some(repo);
                }
                None => {
                    if filter_match(&self.cfg.repo_filter, &repo.name) {
                        self.projects.push(Project {
                            id: repo.name.clone(),
                            name: repo.name.clone(),
                            description: repo.description.clone(),
                            path: None,
                            repo_full_name: Some(repo.full_name.clone()),
                            kind: Kind::Unknown,
                            language: repo.language.clone(),
                            branch: repo.default_branch.clone(),
                            dirty: false,
                            behind: 0,
                            upstream_gone: false,
                            deps_stale: false,
                            git_broken: false,
                            variant_of: None,
                            is_git: false,
                            hub: Default::default(),
                            last_commit_ts: repo
                                .pushed_at
                                .as_deref()
                                .and_then(crate::util::parse_github_time),
                            root_commit: None,
                            state: State::Idle,
                            preview_path: crate::project::cached_preview(&repo.name),
                            repo: Some(repo),
                        });
                    }
                }
            }
        }
        self.sort_projects();
    }

    /// Folders dropped onto the window are copied into the projects
    /// folder (existing names are skipped, never overwritten),
    /// then a rescan picks them up.
    pub(crate) fn handle_dropped(&mut self, paths: Vec<PathBuf>) {
        let root = self.cfg.projects_path();
        let todo: Vec<(PathBuf, PathBuf)> = paths
            .into_iter()
            .filter(|p| p.is_dir() && !self.cfg.projects_paths().iter().any(|r| p.starts_with(r)))
            .filter_map(|p| {
                let name = p.file_name()?.to_string_lossy().to_string();
                if name.starts_with('.') {
                    return None;
                }
                let dest = root.join(&name);
                if dest.exists() {
                    None
                } else {
                    Some((p, dest))
                }
            })
            .collect();
        if todo.is_empty() {
            self.toast("Перетащенные папки уже есть в проектах (или это не папки)");
            return;
        }
        self.toast(format!("Копирую папок в проекты: {}…", todo.len()));
        self.spawn(move |tx, ctx| {
            let mut done = 0usize;
            for (src, dest) in &todo {
                // Copy via a .part sibling, like clones: an
                // interrupted copy never poses as a project.
                let name = dest
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let Some(tmp) = dest.parent().map(|p| p.join(format!(".{name}.part"))) else {
                    continue;
                };
                let _ = std::fs::remove_dir_all(&tmp);
                let ok = crate::util::copy_dir_recursive(src, &tmp)
                    .and_then(|_| std::fs::rename(&tmp, dest))
                    .is_ok();
                if ok {
                    done += 1;
                } else {
                    let _ = std::fs::remove_dir_all(&tmp);
                }
            }
            send(&tx, &ctx, Msg::Dropped(done));
        });
    }
}
