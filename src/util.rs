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

/// git (msys) chokes on Windows verbatim-prefixed paths ("\\?\C:\..." —
/// e.g. produced by `fs::canonicalize`) when they are passed as a
/// clone/worktree destination: "fatal: could not create work tree dir
/// '\\?\C:\...': Invalid argument". Convert such paths back to the plain
/// form before handing them to git as arguments.
pub fn git_path_string(p: &std::path::Path) -> String {
    let s = p.to_string_lossy().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn git_path_strips_verbatim_prefix() {
        assert_eq!(
            git_path_string(Path::new(r"\\?\C:\Users\me\proj")),
            r"C:\Users\me\proj"
        );
        assert_eq!(
            git_path_string(Path::new(r"\\?\UNC\server\share\p")),
            r"\\server\share\p"
        );
    }

    #[test]
    fn git_path_keeps_plain_paths() {
        assert_eq!(git_path_string(Path::new(r"C:\a\b")), r"C:\a\b");
        assert_eq!(git_path_string(Path::new("/home/u/p")), "/home/u/p");
    }

    #[test]
    fn slug_sanitizes_branch_names() {
        assert_eq!(slug("feature/login"), "feature-login");
        assert_eq!(slug("fix: bug #12"), "fix--bug--12");
        assert_eq!(slug("release-1.2_x"), "release-1.2_x");
        assert_eq!(slug(""), "");
        // Non-ASCII becomes '-' per char (documented behaviour).
        assert_eq!(slug("ветка"), "-----");
    }
}
