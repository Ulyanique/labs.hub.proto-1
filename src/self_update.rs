//! Self-update from the app's own GitHub repository.
//!
//! The binary knows the commit/branch it was built from (see build.rs).
//! It compares that with the branch head on GitHub; on demand it pulls
//! the sources into the hub's own project clone, rebuilds with
//! `cargo build --release` into a side target dir (the running exe may
//! live in target/release), then a tiny detached script waits for this
//! process to exit, replaces the exe and relaunches it.
use std::path::{Path, PathBuf};

/// The repository this app updates itself from.
pub const SELF_REPO: &str = "Ulyanique/labs.hub.proto-1";

/// Commit this binary was built from ("unknown" for source-tarball builds).
pub fn current_commit() -> &'static str {
    option_env!("LABSHUB_COMMIT").unwrap_or("unknown")
}

/// Branch this binary was built from — the branch update checks track.
/// None for detached/unknown builds (checks then use the default branch).
pub fn current_branch() -> Option<&'static str> {
    match option_env!("LABSHUB_BRANCH") {
        Some(b) if !b.is_empty() && b != "unknown" && b != "HEAD" => Some(b),
        _ => None,
    }
}

/// First 7 chars of a commit sha for display.
pub fn short(sha: &str) -> &str {
    if sha.chars().count() > 7 {
        &sha[..sha
            .char_indices()
            .nth(7)
            .map(|(i, _)| i)
            .unwrap_or(sha.len())]
    } else {
        sha
    }
}

/// True when a remote head differs from this build (and both are known).
pub fn update_available(latest_sha: &str) -> bool {
    let cur = current_commit();
    cur != "unknown" && !cur.is_empty() && !latest_sha.is_empty() && latest_sha != cur
}

/// Fetch the latest commit of the tracked branch and decide what to report:
/// the real latest when CODE changed since this build, or this build's own
/// commit when only CI/diag files changed — so `update_available` reports
/// "no update" and we don't rebuild needlessly on every CI report. The manual
/// "Обновить" button bypasses this gate (it always builds on demand).
pub fn effective_update(token: &str) -> Result<String, String> {
    let sha = crate::github::fetch_latest_commit(token, SELF_REPO, current_branch())?;
    if !update_available(&sha) {
        return Ok(sha);
    }
    match crate::github::code_changed(token, SELF_REPO, current_commit(), &sha) {
        Ok(true) => Ok(sha),
        Ok(false) => Ok(current_commit().to_string()),
        Err(_) => Ok(sha), // compare failed → assume a real update (safe)
    }
}

/// Walk up from `start` (usually the running exe path) looking for a
/// folder containing `.git` — i.e. the checkout this binary was
/// probably built in (`<repo>/target/release/LabsHub.exe`).
pub fn find_repo_root_upwards(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .take(9)
        .find(|a| a.join(".git").exists())
        .map(|a| a.to_path_buf())
}

/// Unix seconds since the epoch (0 if the system clock is broken).
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// True when the UI loop has not ticked for at least `threshold` seconds.
/// `last_tick == 0` means "no frame has run yet" and is never treated as
/// stuck, so a freshly started app is never healed prematurely.
pub fn ui_stuck(last_tick: u64, now: u64, threshold: u64) -> bool {
    last_tick > 0 && now.saturating_sub(last_tick) >= threshold
}

/// PowerShell updater: wait for the old process, swap exe, relaunch.
/// (`test` keeps both script builders compiled everywhere: they are
/// pure string functions and their tests run on any platform.)
#[cfg(any(windows, test))]
pub fn windows_update_script(wait_pid: u32, src: &Path, dst: &Path) -> String {
    let src = src.to_string_lossy().replace('"', "");
    let dst = dst.to_string_lossy().replace('"', "");
    format!(
        "Wait-Process -Id {wait_pid} -ErrorAction SilentlyContinue\n\
         Start-Sleep -Milliseconds 300\n\
         Copy-Item -LiteralPath \"{src}\" -Destination \"{dst}\" -Force\n\
         Start-Process -FilePath \"{dst}\"\n"
    )
}

/// POSIX updater: same dance with kill -0 + cp.
#[cfg(any(not(windows), test))]
pub fn unix_update_script(wait_pid: u32, src: &Path, dst: &Path) -> String {
    let src = src.to_string_lossy();
    let dst = dst.to_string_lossy();
    format!(
        "#!/bin/sh\n\
         while kill -0 {wait_pid} 2>/dev/null; do sleep 1; done\n\
         cp -f '{src}' '{dst}'\n\
         chmod +x '{dst}'\n\
         nohup '{dst}' >/dev/null 2>&1 &\n"
    )
}

/// Write the updater script to the temp dir and launch it detached.
/// The caller should exit the app right after this returns Ok.
pub fn launch_updater(built_exe: &Path) -> Result<(), String> {
    let dst = std::env::current_exe().map_err(|e| format!("Не найден текущий exe: {e}"))?;
    let pid = std::process::id();
    let tmp = std::env::temp_dir();

    #[cfg(windows)]
    {
        let script_path: PathBuf = tmp.join("labshub-update.ps1");
        let script = windows_update_script(pid, built_exe, &dst);
        std::fs::write(&script_path, script).map_err(|e| e.to_string())?;
        let mut cmd = std::process::Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script_path);
        crate::util::no_window(&mut cmd);
        cmd.spawn()
            .map_err(|e| format!("Не удалось запустить обновлятор: {e}"))?;
    }
    #[cfg(not(windows))]
    {
        let script_path: PathBuf = tmp.join("labshub-update.sh");
        let script = unix_update_script(pid, built_exe, &dst);
        std::fs::write(&script_path, script).map_err(|e| e.to_string())?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755));
        std::process::Command::new("sh")
            .arg(&script_path)
            .spawn()
            .map_err(|e| format!("Не удалось запустить обновлятор: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_sha_truncates() {
        assert_eq!(short("0123456789abcdef"), "0123456");
        assert_eq!(short("abc"), "abc");
        assert_eq!(short(""), "");
    }

    #[test]
    fn windows_script_waits_copies_and_starts() {
        let s = windows_update_script(
            4242,
            Path::new("C:/new/LabsHub.exe"),
            Path::new("C:/app/LabsHub.exe"),
        );
        assert!(s.contains("Wait-Process -Id 4242"));
        assert!(s.contains("Copy-Item"));
        assert!(s.contains("C:/new/LabsHub.exe"));
        assert!(s.contains("Start-Process"));
        assert!(s.contains("C:/app/LabsHub.exe"));
    }

    #[test]
    fn unix_script_waits_copies_and_starts() {
        let s = unix_update_script(
            777,
            Path::new("/tmp/new/LabsHub"),
            Path::new("/opt/LabsHub"),
        );
        assert!(s.contains("kill -0 777"));
        assert!(s.contains("cp -f '/tmp/new/LabsHub' '/opt/LabsHub'"));
        assert!(s.contains("nohup '/opt/LabsHub'"));
    }
    #[test]
    fn finds_repo_root_upwards() {
        let root = std::env::temp_dir().join(format!("labshub-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("target/release")).unwrap();
        let exe = root.join("target/release/LabsHub.exe");
        std::fs::write(&exe, b"x").unwrap();
        assert_eq!(
            find_repo_root_upwards(&exe).as_deref(),
            Some(root.as_path())
        );
        let plain = root.join("target/plain.txt");
        std::fs::write(&plain, b"x").unwrap();
        // The file itself is an ancestor too and finds no .git; from a
        // path outside the repo we get None.
        let elsewhere = std::env::temp_dir().join("no-repo-here-xyz/file.bin");
        assert_eq!(find_repo_root_upwards(&elsewhere), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ui_stuck_threshold_and_zero_guard() {
        // last_tick == 0 → never stuck (no frame has run yet).
        assert!(!ui_stuck(0, 10_000, 1));
        // Within the threshold → not stuck.
        assert!(!ui_stuck(100, 200, 120));
        // At/over the threshold → stuck.
        assert!(ui_stuck(100, 220, 120));
        assert!(ui_stuck(100, 1_000, 120));
        // Clock skew (now < last) → saturating, not stuck.
        assert!(!ui_stuck(500, 100, 120));
    }

    #[test]
    fn now_secs_is_reasonable_and_monotonic() {
        let a = now_secs();
        assert!(a > 1_580_000_000);
        assert!(now_secs() >= a);
    }
}
