use std::path::PathBuf;
use std::process::Command;

/// On Windows, a GUI app (no console of its own) would make every console
/// child (git, npm, taskkill…) flash a black window. CREATE_NO_WINDOW
/// prevents that. No-op elsewhere.
#[cfg(windows)]
pub fn no_window(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    c.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn no_window(_c: &mut Command) {}

/// Find an executable by searching PATH (also checks .exe/.cmd/.bat on Windows).
pub fn find_exe(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                let p = dir.join(format!("{name}.{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn exe_exists(name: &str) -> bool {
    find_exe(name).is_some()
}

/// "feature/login" -> "feature-login" (safe as a folder / file name).
pub fn slug(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect()
}
