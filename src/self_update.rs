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

/// Why a self-update check produced its result — drives the status line, the
/// watchdog, and the manual "Обновить" flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateReason {
    /// No new code to run (same commit, or the current one is unknown).
    UpToDate,
    /// Newer commit, but it only changed CI/diagnostic files — keep the build.
    CiOnly,
    /// Newer code commit, but its CI build is red — keep the working build.
    CiFailed,
    /// Newer code commit, CI-green (or unknown) — safe to update.
    Available,
}

/// Result of one self-update check.
pub struct UpdateCheck {
    pub current: String,
    pub latest: String,
    /// The commit representing the current CODE build (== latest only when
    /// `reason == Available`) — the watchdog rebuilds when this != its own sha.
    pub code_head: String,
    pub ci: crate::github::CiStatus,
    pub reason: UpdateReason,
}

/// Pure self-update decision: given the running commit, the remote head,
/// whether the range actually changed code, and the CI verdict — what to do.
/// `code_head == latest` holds exactly when `reason == Available`.
/// (Harness-testable: no network.)
pub fn decide_update(
    current: &str,
    latest: &str,
    code_changed: bool,
    ci: crate::github::CiStatus,
) -> UpdateCheck {
    let base_known = !current.is_empty() && current != "unknown";
    let needs_check = base_known && !latest.is_empty() && latest != current;
    let (code_head, reason) = if !needs_check {
        (current.to_string(), UpdateReason::UpToDate)
    } else if !code_changed {
        (current.to_string(), UpdateReason::CiOnly)
    } else if ci == crate::github::CiStatus::Red {
        (current.to_string(), UpdateReason::CiFailed)
    } else {
        (latest.to_string(), UpdateReason::Available)
    };
    UpdateCheck {
        current: current.to_string(),
        latest: latest.to_string(),
        code_head,
        ci,
        reason,
    }
}

/// Check the tracked branch and decide what to do: fetch the head, and only
/// when it is a candidate (differs, code actually changed) fetch its CI verdict
/// — trusting `.ci/STATUS` only at a `ci:` head (a code head merely inherits a
/// stale ancestor's value, so it is treated as unknown → local build). The
/// manual "Обновить" button bypasses this gate (it always builds on demand).
pub fn effective_update(token: &str) -> Result<UpdateCheck, String> {
    let current = current_commit().to_string();
    let head = crate::github::fetch_head_commit(token, SELF_REPO, current_branch())?;
    let latest = head.sha.clone();
    let (code_changed, ci) = if update_available(&latest) {
        let cc = match crate::github::code_changed(token, SELF_REPO, &current, &latest) {
            Ok(cc) => cc,
            Err(_) => true, // compare failed → assume a real update (safe)
        };
        let head_is_ci = head.commit.message.to_lowercase().starts_with("ci:");
        let ci = if cc && head_is_ci {
            crate::github::fetch_ci_status(token, SELF_REPO, current_branch())
                .unwrap_or(crate::github::CiStatus::Unknown)
        } else {
            crate::github::CiStatus::Unknown
        };
        (cc, ci)
    } else {
        (false, crate::github::CiStatus::Unknown)
    };
    Ok(decide_update(&current, &latest, code_changed, ci))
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

    #[test]
    fn decide_up_to_date_and_unknown_base() {
        // Same commit → UpToDate, code head stays current.
        let u = decide_update("aaa", "aaa", true, crate::github::CiStatus::Green);
        assert_eq!(u.reason, UpdateReason::UpToDate);
        assert_eq!(u.code_head, "aaa");
        // Unknown current (fresh local clone) → never a needless rebuild.
        let u = decide_update("unknown", "bbb", true, crate::github::CiStatus::Green);
        assert_eq!(u.reason, UpdateReason::UpToDate);
        assert_eq!(u.code_head, "unknown");
        let u = decide_update("", "bbb", true, crate::github::CiStatus::Green);
        assert_eq!(u.reason, UpdateReason::UpToDate);
    }

    #[test]
    fn decide_ci_only_keeps_build() {
        let u = decide_update("aaa", "bbb", false, crate::github::CiStatus::Green);
        assert_eq!(u.reason, UpdateReason::CiOnly);
        assert_eq!(u.code_head, "aaa");
    }

    #[test]
    fn decide_red_ci_blocks_update() {
        // Code changed but CI is red → stay on the working build.
        let u = decide_update("aaa", "bbb", true, crate::github::CiStatus::Red);
        assert_eq!(u.reason, UpdateReason::CiFailed);
        assert_eq!(u.code_head, "aaa");
        assert!(u.latest != u.code_head);
    }

    #[test]
    fn decide_available_on_green_or_unknown_ci() {
        let g = decide_update("aaa", "bbb", true, crate::github::CiStatus::Green);
        assert_eq!(g.reason, UpdateReason::Available);
        assert_eq!(g.code_head, "bbb");
        // Unknown CI (e.g. head is a code commit) → still updates (local build).
        let u = decide_update("aaa", "bbb", true, crate::github::CiStatus::Unknown);
        assert_eq!(u.reason, UpdateReason::Available);
        assert_eq!(u.code_head, "bbb");
    }

    #[test]
    fn decide_code_head_equals_latest_only_when_available() {
        for (cc, ci) in [
            (true, crate::github::CiStatus::Green),
            (true, crate::github::CiStatus::Red),
            (false, crate::github::CiStatus::Unknown),
        ] {
            let u = decide_update("aaa", "bbb", cc, ci);
            assert_eq!(u.code_head == u.latest, u.reason == UpdateReason::Available);
        }
    }
}
