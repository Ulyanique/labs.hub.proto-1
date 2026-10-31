//! Small free helpers shared across the app modules.

use super::*;

/// Repository a card belongs to: variants group under their base
/// folder, everything else under its own folder / repo name.
pub(crate) fn base_of_project(p: &Project) -> String {
    if let Some(v) = &p.variant_of {
        return v.clone();
    }
    p.folder_name().unwrap_or_else(|| p.id.clone())
}

pub(crate) fn attach_repo(mut p: Project, repo: &RepoInfo) -> Project {
    if let Some(ts) = repo
        .pushed_at
        .as_deref()
        .and_then(crate::util::parse_github_time)
    {
        p.last_commit_ts = Some(p.last_commit_ts.map_or(ts, |old| old.max(ts)));
    }
    p.repo = Some(repo.clone());
    p.repo_full_name = Some(repo.full_name.clone());
    p.language = repo.language.clone();
    p.description = repo.description.clone();
    p
}

pub(crate) fn filter_match(filter: &str, name: &str) -> bool {
    let f = filter.trim().to_lowercase();
    f.is_empty() || name.to_lowercase().contains(&f)
}

pub(crate) fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").chars().take(160).collect()
}

pub(crate) fn remove_dir(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) => {
            // node_modules on Windows often defeats remove_dir_all
            // (deep paths); `rd /s /q` handles it.
            #[cfg(windows)]
            {
                let mut c = std::process::Command::new("cmd");
                c.args(["/C", "rd", "/s", "/q"]).arg(path);
                crate::util::no_window(&mut c);
                let st = c.status();
                if let Ok(s) = st {
                    if s.success() && !path.exists() {
                        return Ok(());
                    }
                }
            }
            Err(e.to_string())
        }
    }
}

pub(crate) fn load_texture(ctx: &egui::Context, id: &str, path: &Path) -> Option<TextureHandle> {
    let img = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let img = img.thumbnail(640, 400).to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let ci = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(format!("preview-{id}"), ci, egui::TextureOptions::LINEAR))
}

pub(crate) fn send(tx: &Sender<Msg>, ctx: &egui::Context, m: Msg) {
    let _ = tx.send(m);
    ctx.request_repaint();
}

/// Clone lazily when the user opted into partial clones — or when
/// the repo is huge (>500 MiB per GitHub), where a full clone is
/// mostly waiting: blobs then fetch on demand.
pub(crate) fn want_partial_clone(cfg: &Config, repo: &RepoInfo) -> bool {
    cfg.partial_clone || repo.size > 500_000
}

/// Clone into a sibling `.name.part` folder and rename into place
/// on success: a failed or interrupted clone never leaves a
/// half-cloned directory where a real copy is expected (scans skip
/// dot-folders, so the temp dir stays invisible while cloning).
pub(crate) fn clone_atomic(git: &Git, url: &str, dest: &Path, partial: bool) -> Result<(), String> {
    let folder = dest
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".into());
    let Some(tmp) = dest.parent().map(|p| p.join(format!(".{folder}.part"))) else {
        return git.clone_repo(url, dest, partial);
    };
    let _ = std::fs::remove_dir_all(&tmp);
    match git.clone_repo(url, &tmp, partial) {
        Ok(()) => {
            // An empty leftover dir at the destination would block
            // the rename on Windows; clear it out of the way.
            if dest.is_dir()
                && std::fs::read_dir(dest)
                    .map(|mut d| d.next().is_none())
                    .unwrap_or(false)
            {
                let _ = std::fs::remove_dir(dest);
            }
            std::fs::rename(&tmp, dest).map_err(|e| {
                format!("Не удалось переместить склонированный репозиторий на место: {e}")
            })
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            Err(e)
        }
    }
}
