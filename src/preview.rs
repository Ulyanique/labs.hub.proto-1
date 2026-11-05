use crate::config::previews_dir;
use crate::util::{find_exe, slug};
use std::path::{Path, PathBuf};

pub fn cache_path(id: &str) -> PathBuf {
    previews_dir().join(format!("{}.png", slug(id)))
}

/// Locate a Chromium-based browser for headless screenshots.
/// On Windows, Edge is always present, so previews work out of the box.
#[cfg(windows)]
pub fn find_browser() -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(v) = std::env::var_os(var) {
            roots.push(PathBuf::from(v));
        }
    }
    let rels = [
        "Microsoft\\Edge\\Application\\msedge.exe",
        "Google\\Chrome\\Application\\chrome.exe",
        "Chromium\\Application\\chrome.exe",
        "BraveSoftware\\Brave-Browser\\Application\\brave.exe",
    ];
    for r in &roots {
        for rel in rels {
            let p = r.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(p) = find_exe("msedge") {
        return Some(p);
    }
    find_exe("chrome")
}

#[cfg(not(windows))]
pub fn find_browser() -> Option<PathBuf> {
    for name in [
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
        "microsoft-edge",
        "brave",
    ] {
        if let Some(p) = find_exe(name) {
            return Some(p);
        }
    }
    let mac_chrome = PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome");
    if mac_chrome.is_file() {
        return Some(mac_chrome);
    }
    let mac_edge = PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge");
    if mac_edge.is_file() {
        return Some(mac_edge);
    }
    None
}

/// Render `url` in a headless browser and save a PNG screenshot to `out`.
pub fn capture(browser: &Path, url: &str, out: &Path) -> Result<(), String> {
    let profile = std::env::temp_dir().join(format!("labshub-shot-{}", std::process::id()));
    let mut cmd = std::process::Command::new(browser);
    crate::util::no_window(&mut cmd);
    let status = cmd
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-sandbox")
        .arg("--no-first-run")
        .arg("--disable-extensions")
        .arg("--hide-scrollbars")
        .arg("--force-device-scale-factor=1")
        .arg("--window-size=1280,800")
        // Let SPAs finish fetching/rendering before the shot.
        .arg("--virtual-time-budget=6000")
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--screenshot={}", out.display()))
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&profile);
    if status.success() && out.is_file() {
        Ok(())
    } else {
        Err("Не удалось сделать скриншот".to_string())
    }
}
