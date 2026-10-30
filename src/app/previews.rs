//! Preview textures: local screenshots and lazy cloud previews.

use super::*;

impl App {
    pub(crate) fn capture_preview(&mut self, id: &str, url: String) {
        let id2 = id.to_string();
        self.spawn(move |tx, ctx| {
            std::thread::sleep(Duration::from_millis(1400));
            if let Some(browser) = preview::find_browser() {
                let out = preview::cache_path(&id2);
                if preview::capture(&browser, &url, &out).is_ok() {
                    send(&tx, &ctx, Msg::PreviewReady { id: id2, path: out });
                }
            }
        });
    }

    pub(crate) fn do_refresh_preview(&mut self, id: &str) {
        if let Some(u) = self.running.get(id).and_then(|r| r.url()) {
            self.capture_preview(id, u);
            return;
        }
        self.previews.remove(id);
        self.preview_tried.remove(id);
        let path = self.project(id).and_then(|p| p.path.clone());
        if let Some(path) = path {
            let found = resolve_preview(id, &path);
            if found.is_none() {
                self.toast("Запустите проект — превью снимется автоматически");
            }
            if let Some(p) = self.project_mut(id) {
                p.preview_path = found;
            }
        }
    }

    // -- git operations -----------------------------------------------------

    /// Fetch README-based previews for cloud cards (no clone needed).
    /// Results are cached in the previews dir; repos without a usable
    /// image get a ".none" marker so we don't re-ask GitHub for a week.
    /// Queue a README-preview fetch for one cloud project whose
    /// card is on screen. Lazy on purpose: with hundreds of cloud
    /// repos, nothing downloads for cards nobody scrolls to.
    pub(crate) fn ensure_cloud_preview(&mut self, id: &str) {
        if self.cfg.token.is_empty() || self.cloud_preview_tried.contains(id) {
            return;
        }
        let Some(p) = self.project(id) else { return };
        if p.is_local() || p.preview_path.is_some() {
            return;
        }
        let Some(repo) = p.repo.clone() else { return };
        self.cloud_preview_tried.insert(id.to_string());
        // A fresh ".none" marker means "no usable image recently".
        let marker = crate::config::previews_dir().join(format!("{}.none", slug(id)));
        let week_ago = std::time::SystemTime::now()
            .checked_sub(std::time::Duration::from_secs(7 * 86_400))
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        let fresh_marker = std::fs::metadata(&marker)
            .and_then(|m| m.modified())
            .map(|m| m > week_ago)
            .unwrap_or(false);
        if fresh_marker {
            return;
        }
        self.cloud_preview_queue.push_back((id.to_string(), repo));
        self.pump_cloud_previews();
    }

    /// Run the next queued preview batch in the background (one
    /// batch at a time; Msg::CloudPreviewBatchDone pumps further).
    pub(crate) fn pump_cloud_previews(&mut self) {
        if self.cloud_preview_busy || self.cloud_preview_queue.is_empty() {
            return;
        }
        self.cloud_preview_busy = true;
        let take = self.cloud_preview_queue.len().min(8);
        let todo: Vec<(String, crate::github::RepoInfo)> =
            self.cloud_preview_queue.drain(..take).collect();
        let token = self.cfg.token.clone();
        self.spawn(move |tx, ctx| {
            let txc = tx.clone();
            let ctxc = ctx.clone();
            par_for_each(&todo, 2, |(id, repo)| {
                let done = (|| -> Option<std::path::PathBuf> {
                    let text = crate::github::fetch_readme_text(&token, &repo.full_name).ok()?;
                    let branch = repo.default_branch.as_deref().unwrap_or("main");
                    // A failed or undecodable candidate must not kill
                    // the whole preview (READMEs lead with badges);
                    // tiny files are likely icons — keep them only as
                    // a fallback while looking for a real screenshot.
                    let mut fallback: Option<(Vec<u8>, &'static str)> = None;
                    for target in crate::project::readme_image_targets(&text)
                        .into_iter()
                        .take(6)
                    {
                        let low = target.to_lowercase();
                        let url = if low.starts_with("http://") || low.starts_with("https://") {
                            target.clone()
                        } else if low.starts_with("//") || low.starts_with("data:") {
                            continue;
                        } else {
                            format!(
                                "https://raw.githubusercontent.com/{}/{}/{}",
                                repo.full_name,
                                branch,
                                target.trim_start_matches("./")
                            )
                        };
                        let Ok(bytes) = crate::github::download_bytes(&token, &url, 6 << 20) else {
                            continue;
                        };
                        let Some(ext) = crate::util::image_kind(&bytes) else {
                            continue;
                        };
                        if bytes.len() < 6144 {
                            if fallback.is_none() {
                                fallback = Some((bytes, ext));
                            }
                            continue;
                        }
                        let path =
                            crate::config::previews_dir().join(format!("{}.{ext}", slug(id)));
                        std::fs::write(&path, &bytes).ok()?;
                        return Some(path);
                    }
                    let (bytes, ext) = fallback?;
                    let path = crate::config::previews_dir().join(format!("{}.{ext}", slug(id)));
                    std::fs::write(&path, &bytes).ok()?;
                    Some(path)
                })();
                match done {
                    Some(path) => send(
                        &txc,
                        &ctxc,
                        Msg::PreviewReady {
                            id: id.clone(),
                            path,
                        },
                    ),
                    None => {
                        let marker =
                            crate::config::previews_dir().join(format!("{}.none", slug(id)));
                        let _ = std::fs::write(&marker, b"");
                    }
                }
            });
            send(&tx, &ctx, Msg::CloudPreviewBatchDone);
        });
    }

    pub(crate) fn ensure_preview(&mut self, ctx: &egui::Context, id: &str) {
        if self.previews.contains_key(id) {
            self.preview_seen.insert(id.to_string(), self.frame_no);
            return;
        }
        if self.preview_tried.contains(id) {
            return;
        }
        self.preview_tried.insert(id.to_string());
        let path = match self.project(id).and_then(|p| p.preview_path.clone()) {
            Some(p) => p,
            None => return,
        };
        if let Some(tex) = load_texture(ctx, id, &path) {
            self.previews.insert(id.to_string(), tex);
            self.preview_seen.insert(id.to_string(), self.frame_no);
        }
    }

    // -- UI -------------------------------------------------------------------
}
