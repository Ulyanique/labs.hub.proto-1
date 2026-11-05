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

/// Parse a GitHub API timestamp ("2026-07-28T12:34:56Z") to epoch seconds.
/// Only the exact UTC "Z" form GitHub emits is supported.
pub fn parse_github_time(s: &str) -> Option<i64> {
    let s = s.strip_suffix('Z')?;
    let (date, time) = s.split_once('T')?;
    let mut d = date.split('-');
    let (y, mo, da) = (
        d.next()?.parse::<i64>().ok()?,
        d.next()?.parse::<i64>().ok()?,
        d.next()?.parse::<i64>().ok()?,
    );
    let mut ti = time.split(':');
    let (h, mi, se) = (
        ti.next()?.parse::<i64>().ok()?,
        ti.next()?.parse::<i64>().ok()?,
        ti.next()?.parse::<i64>().ok()?,
    );
    Some(days_from_civil(y, mo, da) * 86_400 + h * 3600 + mi * 60 + se)
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Compact "how long ago" for cards: "только что", "5 мин.", "3 ч.",
/// "2 дн.", "4 нед.", "6 мес.", "1 г.".
pub fn age_string(ts: i64, now_ts: i64) -> String {
    let d = (now_ts - ts).max(0);
    if d < 90 {
        "только что".to_string()
    } else if d < 3600 {
        format!("{} мин.", d / 60)
    } else if d < 86_400 {
        format!("{} ч.", d / 3600)
    } else if d < 7 * 86_400 {
        format!("{} дн.", d / 86_400)
    } else if d < 30 * 86_400 {
        format!("{} нед.", d / (7 * 86_400))
    } else if d < 365 * 86_400 {
        format!("{} мес.", d / (30 * 86_400))
    } else {
        format!("{} г.", d / (365 * 86_400))
    }
}

/// Elapsed runtime for the servers overview: "40 с", "12 мин",
/// "1 ч 05 мин", "2 дн. 3 ч".
pub fn format_duration(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} с")
    } else if secs < 3600 {
        format!("{} мин", secs / 60)
    } else if secs < 86_400 {
        format!("{} ч {:02} мин", secs / 3600, (secs % 3600) / 60)
    } else {
        format!("{} дн. {} ч", secs / 86_400, (secs % 86_400) / 3600)
    }
}

/// Fuzzy subsequence match with a small ranking score.
/// None = query characters don't appear in order. Higher = better:
/// consecutive runs and matches at word starts score more.
pub fn fuzzy_score(query: &str, text: &str) -> Option<i64> {
    let q: Vec<char> = query.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    if q.is_empty() {
        return Some(0);
    }
    let mut score: i64 = 0;
    let mut ti = 0usize;
    let mut prev_hit = false;
    for qc in &q {
        let mut found = false;
        while ti < t.len() {
            let c = t[ti];
            ti += 1;
            if c == *qc {
                score += 1;
                if prev_hit {
                    score += 3; // consecutive run
                }
                if ti >= 2 && matches!(t[ti - 2], '.' | '-' | '_' | '/' | ' ') {
                    score += 2; // word-start bonus
                } else if ti == 1 {
                    score += 2; // match at the very start
                }
                prev_hit = true;
                found = true;
                break;
            }
            prev_hit = false;
        }
        if !found {
            return None;
        }
    }
    Some(score)
}

/// Sensible background-worker count for I/O-heavy fan-out work.
pub fn worker_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8)
}

/// Run `f` for every item, spread over up to `workers` scoped threads.
/// Order of execution is unspecified; `f` must be safe to call
/// concurrently (results are communicated by the caller).
pub fn par_for_each<T, F>(items: &[T], workers: usize, f: F)
where
    T: Sync,
    F: Fn(&T) + Sync,
{
    if items.is_empty() {
        return;
    }
    let workers = workers.clamp(1, items.len());
    if workers == 1 {
        items.iter().for_each(&f);
        return;
    }
    let chunk = items.len().div_ceil(workers);
    std::thread::scope(|s| {
        for part in items.chunks(chunk) {
            let f = &f;
            s.spawn(move || part.iter().for_each(f));
        }
    });
}

/// Total size of a directory tree in bytes (symlinks not followed).
pub fn dir_size(root: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            } else if ft.is_dir() {
                stack.push(e.path());
            } else if ft.is_file() {
                if let Ok(m) = e.metadata() {
                    total += m.len();
                }
            }
        }
    }
    total
}

/// Human-readable size: "812 МБ", "1,2 ГБ".
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
    if bytes < 1024 {
        return format!("{bytes} Б");
    }
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    let s = format!("{v:.1}").replace('.', ",");
    let s = s.strip_suffix(",0").unwrap_or(&s);
    format!("{s} {}", UNITS[unit])
}

/// Decode standard base64 (whitespace tolerated — GitHub wraps lines).
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4 + 3);
    for chunk in bytes.chunks(4) {
        let mut vals = [0u8; 4];
        let mut pad = 0;
        for (i, &c) in chunk.iter().enumerate() {
            if c == b'=' {
                pad += 1;
            } else {
                vals[i] = val(c)?;
            }
        }
        let n = ((vals[0] as u32) << 18)
            | ((vals[1] as u32) << 12)
            | ((vals[2] as u32) << 6)
            | vals[3] as u32;
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// Detect PNG/JPEG by magic bytes; returns the file extension to use.
pub fn image_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else {
        None
    }
}

/// One external tool Labs Hub shells out to, with its detected version.
#[derive(Clone, Debug)]
pub struct ToolInfo {
    pub name: &'static str,
    /// Short version ("2.43.0") when the tool was found and ran.
    pub version: Option<String>,
}

/// Correct Russian plural form for `n`: 1 → `one`, 2-4 → `few`, else `many`
/// (handles the 11-14 exception, e.g. 12 проектов, 21 проект).
pub fn plural(n: usize, one: &'static str, few: &'static str, many: &'static str) -> &'static str {
    let n10 = n % 10;
    let n100 = n % 100;
    if (11..=14).contains(&n100) {
        many
    } else if n10 == 1 {
        one
    } else if (2..=4).contains(&n10) {
        few
    } else {
        many
    }
}

/// First version-looking token of a `--version` line: "git version
/// 2.43.0.windows.1" → "2.43.0.windows.1", "v20.11.0" → "20.11.0",
/// "cargo 1.97.0 (abc 2026-01-01)" → "1.97.0".
pub fn short_version(line: &str) -> Option<String> {
    line.split_whitespace()
        .map(|w| w.trim_start_matches('v'))
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()) && w.contains('.'))
        .map(|w| w.trim_end_matches([',', ';']).to_string())
}

/// Resolve a program name against PATH (PATHEXT-aware on Windows so
/// shims like npm.cmd are found).
pub fn find_on_path(candidates: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if cfg!(windows) {
        let mut v = vec![String::new()];
        match std::env::var_os("PATHEXT") {
            Some(pe) => v.extend(pe.to_string_lossy().split(';').map(|s| s.to_lowercase())),
            None => v.extend([".exe", ".cmd", ".bat"].iter().map(|s| s.to_string())),
        }
        v
    } else {
        vec![String::new()]
    };
    for name in candidates {
        for dir in std::env::split_paths(&path) {
            for ext in &exts {
                let p = dir.join(format!("{name}{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn run_version(exe: &PathBuf, args: &[&str]) -> Option<String> {
    let mut cmd;
    #[cfg(windows)]
    {
        // CreateProcess cannot exec .cmd/.bat shims directly.
        let is_shim = exe
            .extension()
            .map(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
            .unwrap_or(false);
        cmd = if is_shim {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(exe).args(args);
            c
        } else {
            let mut c = Command::new(exe);
            c.args(args);
            c
        };
    }
    #[cfg(not(windows))]
    {
        cmd = Command::new(exe);
        cmd.args(args);
    }
    no_window(&mut cmd);
    let out = cmd.output().ok()?;
    let text = if out.stdout.is_empty() {
        String::from_utf8_lossy(&out.stderr).into_owned()
    } else {
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    text.lines().find_map(short_version)
}

fn probe(name: &'static str, candidates: &[&str]) -> ToolInfo {
    probe_cmd(name, candidates, &["--version"])
}

/// probe() with a custom version invocation (go wants a subcommand).
fn probe_cmd(name: &'static str, candidates: &[&str], args: &[&str]) -> ToolInfo {
    let version = find_on_path(candidates).and_then(|exe| run_version(&exe, args));
    ToolInfo { name, version }
}

/// Detect the external tools Labs Hub relies on (Settings →
/// Диагностика). Runs each found binary with --version; call from a
/// background thread.
pub fn detect_tools() -> Vec<ToolInfo> {
    let mut tools = vec![
        probe("git", &["git"]),
        probe("node", &["node"]),
        probe("npm", &["npm"]),
        probe("python", &["python", "py", "python3"]),
        probe("cargo", &["cargo"]),
    ];
    tools.push(probe_cmd("go", &["go"], &["version"]));
    tools.push(probe("deno", &["deno"]));
    tools.push(probe("bun", &["bun"]));
    tools.push(probe("php", &["php"]));
    tools.push(probe("ruby", &["ruby"]));
    tools.push(probe("dotnet", &["dotnet"]));
    // pwsh answers --version; built-in Windows PowerShell does not,
    // so for it mere presence on PATH is enough.
    let mut shell = probe("PowerShell", &["pwsh"]);
    if shell.version.is_none() && find_on_path(&["powershell"]).is_some() {
        shell.version = Some("встроен в Windows".to_string());
    }
    tools.push(shell);
    tools
}

/// How one README line should be rendered by the built-in viewer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MdLine {
    H1,
    H2,
    H3,
    Code,
    Bullet,
    Text,
    Blank,
}

/// Strip the inline markdown we don't render: links keep their
/// text, images keep their alt text, emphasis/code marks vanish.
fn md_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let (open, is_image) = if chars[i] == '!' && i + 1 < chars.len() && chars[i + 1] == '[' {
            (i + 1, true)
        } else if chars[i] == '[' {
            (i, false)
        } else {
            (usize::MAX, false)
        };
        if open != usize::MAX {
            let link = (open + 1..chars.len())
                .find(|&j| chars[j] == ']')
                .filter(|&close| close + 1 < chars.len() && chars[close + 1] == '(')
                .and_then(|close| {
                    (close + 2..chars.len())
                        .find(|&j| chars[j] == ')')
                        .map(|end| (close, end))
                });
            if let Some((close, end)) = link {
                let label: String = chars[open + 1..close].iter().collect();
                if is_image && !label.is_empty() {
                    out.push_str("[картинка: ");
                    out.push_str(&label);
                    out.push(']');
                } else {
                    out.push_str(&label);
                }
                i = end + 1;
                continue;
            }
        }
        match chars[i] {
            '*' => {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    i += 2;
                } else {
                    // Emphasis hugs letters; a lone "*" between
                    // spaces (or a glob like "*.rs") survives.
                    let prev_alnum = i > 0 && chars[i - 1].is_alphanumeric();
                    let next_alnum = i + 1 < chars.len() && chars[i + 1].is_alphanumeric();
                    if prev_alnum || next_alnum {
                        i += 1;
                    } else {
                        out.push('*');
                        i += 1;
                    }
                }
            }
            '`' => i += 1,
            '_' if i + 1 < chars.len() && chars[i + 1] == '_' => i += 2,
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out.trim().to_string()
}

fn strip_bullet(t: &str) -> Option<&str> {
    for pfx in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(pfx) {
            return Some(rest);
        }
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && t[digits..].starts_with(". ") {
        return Some(&t[digits + 2..]);
    }
    None
}

/// Classify markdown lines for the lightweight README viewer.
pub fn md_lines(text: &str) -> Vec<(MdLine, String)> {
    let mut out = Vec::new();
    let mut in_code = false;
    for raw in text.lines().take(4000) {
        let line = raw.trim_end();
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push((MdLine::Code, line.to_string()));
            continue;
        }
        let t = line.trim();
        if t.is_empty() || t == "---" || t == "***" {
            out.push((MdLine::Blank, String::new()));
        } else if let Some(h) = t.strip_prefix("# ") {
            out.push((MdLine::H1, md_inline(h)));
        } else if let Some(h) = t.strip_prefix("## ") {
            out.push((MdLine::H2, md_inline(h)));
        } else if t.starts_with("###") {
            out.push((MdLine::H3, md_inline(t.trim_start_matches('#'))));
        } else if let Some(b) = strip_bullet(t) {
            out.push((MdLine::Bullet, md_inline(b)));
        } else {
            out.push((MdLine::Text, md_inline(t)));
        }
    }
    out
}

/// Family key of a repository name: strips trailing version
/// segments ("proto", "lab", bare numbers, "v2"…) so iterations of
/// one idea group together: "konigsberg.lab.proto-3" →
/// "konigsberg", "portable.launcher.proto-1" → "portable.launcher".
pub fn family_key(name: &str) -> String {
    let lower = name.to_lowercase();
    let mut toks: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    let droppable = |s: &str| {
        s.chars().all(|c| c.is_ascii_digit())
            || matches!(s, "proto" | "prototype" | "lab" | "laab" | "v")
            || (s.len() > 5 && s.starts_with("proto") && s[5..].chars().all(|c| c.is_ascii_digit()))
            || (s.len() > 1 && s.starts_with('v') && s[1..].chars().all(|c| c.is_ascii_digit()))
    };
    while toks.len() > 1 && toks.last().is_some_and(|s| droppable(s)) {
        toks.pop();
    }
    if toks.is_empty() {
        lower
    } else {
        toks.join(".")
    }
}

const RU_MONTHS: [&str; 12] = [
    "янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
];

/// Absolute date for cards: "28 окт. 2026" (UTC, civil-from-days).
pub fn format_date(ts: i64) -> String {
    let days = ts.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{d} {}. {y}", RU_MONTHS[(m - 1) as usize])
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

    #[test]
    fn parses_github_timestamps() {
        // 2026-01-15T10:30:00Z computed independently.
        assert_eq!(parse_github_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_github_time("1970-01-02T00:00:00Z"), Some(86_400));
        assert_eq!(
            parse_github_time("2026-01-15T10:30:00Z"),
            Some(1_768_473_000)
        );
        assert_eq!(parse_github_time("2026-13-99"), None);
        assert_eq!(parse_github_time("garbage"), None);
        assert_eq!(parse_github_time(""), None);
    }

    #[test]
    fn age_string_buckets() {
        let now = 1_000_000_000;
        assert_eq!(age_string(now - 10, now), "только что");
        assert_eq!(age_string(now - 300, now), "5 мин.");
        assert_eq!(age_string(now - 3 * 3600, now), "3 ч.");
        assert_eq!(age_string(now - 2 * 86_400, now), "2 дн.");
        assert_eq!(age_string(now - 21 * 86_400, now), "3 нед.");
        assert_eq!(age_string(now - 90 * 86_400, now), "3 мес.");
        assert_eq!(age_string(now - 800 * 86_400, now), "2 г.");
    }

    #[test]
    fn fuzzy_matching_and_ranking() {
        assert!(fuzzy_score("3dv", "3d.view").is_some());
        assert!(fuzzy_score("lbht", "labs.hub").is_none()); // wrong order
        assert!(fuzzy_score("xyz", "labs.hub").is_none());
        assert_eq!(fuzzy_score("", "anything"), Some(0));
        // Consecutive beats scattered.
        let contiguous = fuzzy_score("lab", "labs.hub").unwrap();
        let scattered = fuzzy_score("lab", "l-a-b").unwrap();
        assert!(contiguous > scattered, "{contiguous} vs {scattered}");
        // Word-start beats middle-of-word.
        let at_start = fuzzy_score("hu", "labs.hub").unwrap();
        let in_middle = fuzzy_score("hu", "xhub").unwrap();
        assert!(at_start > in_middle, "{at_start} vs {in_middle}");
    }
    #[test]
    fn par_for_each_covers_all_items_once() {
        use std::sync::atomic::{AtomicI64, Ordering};
        let items: Vec<i64> = (0..100).collect();
        let sum = AtomicI64::new(0);
        par_for_each(&items, 4, |v| {
            sum.fetch_add(*v, Ordering::Relaxed);
        });
        assert_eq!(sum.load(Ordering::Relaxed), 4950);
        par_for_each(&items[0..0], 4, |_| panic!("no items expected"));
        assert!(worker_count() >= 1);
    }
    #[test]
    fn human_size_formats() {
        assert_eq!(human_size(0), "0 Б");
        assert_eq!(human_size(1023), "1023 Б");
        assert_eq!(human_size(1024), "1 КБ");
        assert_eq!(human_size(1536), "1,5 КБ");
        assert_eq!(human_size(850 * 1024 * 1024), "850 МБ");
        assert_eq!(human_size(1_610_612_736), "1,5 ГБ");
    }

    #[test]
    fn dir_size_sums_recursively() {
        let dir = std::env::temp_dir().join(format!("labshub-size-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/f1"), [0u8; 100]).unwrap();
        std::fs::write(dir.join("a/b/f2"), [0u8; 23]).unwrap();
        assert_eq!(dir_size(&dir), 123);
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn base64_decodes() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGVs\nbG8=\n").unwrap(), b"hello");
        assert_eq!(base64_decode("YQ==").unwrap(), b"a");
        assert_eq!(base64_decode("YWI=").unwrap(), b"ab");
        assert_eq!(base64_decode("").unwrap(), b"");
        assert!(base64_decode("####").is_none());
    }

    #[test]
    fn image_kind_by_magic() {
        assert_eq!(image_kind(&[0x89, b'P', b'N', b'G', 0]), Some("png"));
        assert_eq!(image_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        assert_eq!(image_kind(b"<html>"), None);
        assert_eq!(image_kind(&[]), None);
    }
    #[test]
    fn short_version_picks_version_token() {
        assert_eq!(
            short_version("git version 2.43.0.windows.1").as_deref(),
            Some("2.43.0.windows.1")
        );
        assert_eq!(short_version("v20.11.0").as_deref(), Some("20.11.0"));
        assert_eq!(
            short_version("cargo 1.97.0 (1a2b3c 2026-01-01)").as_deref(),
            Some("1.97.0")
        );
        assert_eq!(short_version("Python 3.12.1").as_deref(), Some("3.12.1"));
        assert_eq!(short_version("10.2.3").as_deref(), Some("10.2.3"));
        assert_eq!(short_version("PowerShell 7.4.0").as_deref(), Some("7.4.0"));
        assert_eq!(short_version("no version here"), None);
    }

    #[test]
    fn plural_forms() {
        assert_eq!(plural(1, "проект", "проекта", "проектов"), "проект");
        assert_eq!(plural(2, "проект", "проекта", "проектов"), "проекта");
        assert_eq!(plural(4, "проект", "проекта", "проектов"), "проекта");
        assert_eq!(plural(5, "проект", "проекта", "проектов"), "проектов");
        assert_eq!(plural(11, "проект", "проекта", "проектов"), "проектов");
        assert_eq!(plural(14, "проект", "проекта", "проектов"), "проектов");
        assert_eq!(plural(21, "проект", "проекта", "проектов"), "проект");
        assert_eq!(plural(0, "проект", "проекта", "проектов"), "проектов");
    }

    #[test]
    fn detect_tools_finds_git() {
        let tools = detect_tools();
        let git = tools.iter().find(|t| t.name == "git").expect("git entry");
        assert!(git.version.is_some(), "git is on PATH in the test env");
        assert!(find_on_path(&["definitely-not-a-real-tool-xyz"]).is_none());
    }
    #[test]
    fn duration_formats() {
        assert_eq!(format_duration(40), "40 с");
        assert_eq!(format_duration(12 * 60 + 5), "12 мин");
        assert_eq!(format_duration(3600 + 5 * 60), "1 ч 05 мин");
        assert_eq!(format_duration(2 * 86_400 + 3 * 3600), "2 дн. 3 ч");
    }
    #[test]
    fn md_lines_classify_and_strip() {
        let v = md_lines("# Title\n\nSome **bold** and `code` and [link](http://x).\n- item *one*\n```\nlet x = 1;\n```\n![shot](img.png)\n");
        assert_eq!(v[0], (MdLine::H1, "Title".to_string()));
        assert_eq!(v[1].0, MdLine::Blank);
        assert_eq!(
            v[2],
            (MdLine::Text, "Some bold and code and link.".to_string())
        );
        assert_eq!(v[3], (MdLine::Bullet, "item one".to_string()));
        assert_eq!(v[4], (MdLine::Code, "let x = 1;".to_string()));
        assert_eq!(v[5], (MdLine::Text, "[картинка: shot]".to_string()));
    }
    #[test]
    fn family_key_strips_versions() {
        assert_eq!(family_key("konigsberg.lab.proto-3"), "konigsberg");
        assert_eq!(family_key("konigsberg.laab.proto-1"), "konigsberg");
        assert_eq!(family_key("portable.launcher.proto-1"), "portable.launcher");
        assert_eq!(family_key("3d.view.proto-1"), "3d.view");
        assert_eq!(family_key("labs.hub.proto-1"), "labs.hub");
        assert_eq!(family_key("car.lab.proto-2"), "car");
        assert_eq!(family_key("LibCDR"), "libcdr");
        assert_eq!(family_key("my-thing-v2"), "my.thing");
        assert_eq!(family_key("proto"), "proto");
    }
    #[test]
    fn format_date_renders_civil_date() {
        assert_eq!(format_date(0), "1 янв. 1970");
        let ts = parse_github_time("2026-10-28T12:00:00Z").expect("ts");
        assert_eq!(format_date(ts), "28 окт. 2026");
        let ts = parse_github_time("2024-02-29T23:59:59Z").expect("ts");
        assert_eq!(format_date(ts), "29 фев. 2024");
    }
}

/// Recursively copy a directory tree (drag-and-drop project
/// import). Symlinks are skipped so the copy can't escape the
/// source tree. Returns the number of files copied.
pub fn copy_dir_recursive(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<u64> {
    let mut count = 0u64;
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let ft = entry.file_type()?;
        if ft.is_dir() {
            count += copy_dir_recursive(&from, &to)?;
        } else if ft.is_file() {
            std::fs::copy(&from, &to)?;
            count += 1;
        }
    }
    Ok(count)
}

/// Subdirectories of `root` whose names are not in `live` — used
/// to find orphaned per-repo cargo target dirs whose repository
/// left the collection. Sorted for deterministic output.
pub fn orphaned_subdirs(
    root: &std::path::Path,
    live: &std::collections::HashSet<String>,
) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root) {
        for entry in rd.flatten() {
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if !is_dir {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !live.contains(&name) {
                out.push(entry.path());
            }
        }
    }
    out.sort();
    out
}

/// Directories never descended into by the file searches below.
const SEARCH_SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    ".venv",
    "dist",
    "build",
    ".next",
    ".svelte-kit",
    "__pycache__",
];

/// One full-text search hit inside a project copy.
#[derive(Clone, Debug, PartialEq)]
pub struct FileHit {
    /// Path relative to the project root.
    pub file: String,
    pub line: u32,
    pub text: String,
}

/// Case-insensitive substring search across the text files of the
/// given roots ((id, dir) pairs). Skips heavy/generated directories
/// and binary or oversized (>512 KiB) files. Hits are grouped by
/// root order, at most `per_root` per root and `total_cap` overall.
pub fn search_in_files(
    roots: &[(String, std::path::PathBuf)],
    query: &str,
    per_root: usize,
    total_cap: usize,
) -> Vec<(String, FileHit)> {
    let q = query.to_lowercase();
    if q.trim().is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(String, FileHit)> = Vec::new();
    for (id, root) in roots {
        if out.len() >= total_cap {
            break;
        }
        let mut mine = 0usize;
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            if mine >= per_root || out.len() >= total_cap {
                break;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                if mine >= per_root || out.len() >= total_cap {
                    break;
                }
                let path = entry.path();
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_dir() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !SEARCH_SKIP_DIRS.contains(&name.as_str()) {
                        stack.push(path);
                    }
                } else if ft.is_file() {
                    let Ok(meta) = entry.metadata() else { continue };
                    if meta.len() > 512 * 1024 {
                        continue;
                    }
                    let Ok(bytes) = std::fs::read(&path) else {
                        continue;
                    };
                    if bytes.iter().take(8192).any(|b| *b == 0) {
                        continue;
                    }
                    let text = String::from_utf8_lossy(&bytes);
                    for (i, line) in text.lines().enumerate() {
                        if line.to_lowercase().contains(&q) {
                            let shown: String = line.trim().chars().take(200).collect();
                            out.push((
                                id.clone(),
                                FileHit {
                                    file: path
                                        .strip_prefix(root)
                                        .unwrap_or(&path)
                                        .to_string_lossy()
                                        .to_string(),
                                    line: (i + 1) as u32,
                                    text: shown,
                                },
                            ));
                            mine += 1;
                            if mine >= per_root || out.len() >= total_cap {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// Terminal emulators to try on Unix, best first: $TERMINAL wins.
#[allow(dead_code)]
pub fn terminal_candidates(env_terminal: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(t) = env_terminal {
        let t = t.trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
    }
    for t in [
        "xterm",
        "gnome-terminal",
        "konsole",
        "xfce4-terminal",
        "alacritty",
        "kitty",
    ] {
        if !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    }
    out
}

/// Open a terminal at `path` (fire-and-forget). Windows: Windows
/// Terminal when present, else a fresh cmd window; macOS:
/// Terminal.app; other Unix: the first available emulator.
#[allow(unreachable_code)]
pub fn open_terminal_at(path: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::process::Command;
        if Command::new("wt").arg("-d").arg(path).spawn().is_ok() {
            return Ok(());
        }
        Command::new("cmd")
            .args(["/C", "start", "cmd", "/K"])
            .current_dir(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .args(["-a", "Terminal"])
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::process::Command;
        let env_term = std::env::var("TERMINAL").ok();
        for term in terminal_candidates(env_term.as_deref()) {
            if Command::new(&term).current_dir(path).spawn().is_ok() {
                return Ok(());
            }
        }
        return Err("не найден терминал (xterm/gnome-terminal/…)".to_string());
    }
    Err("неподдерживаемая платформа".to_string())
}

/// Case-insensitive substring search over relative file paths of
/// the given roots (same skip list as the content search). Hits
/// are grouped by root order, at most `per_root` per root and
/// `total_cap` overall. Returns (root id, relative path) pairs.
pub fn search_filenames(
    roots: &[(String, std::path::PathBuf)],
    query: &str,
    per_root: usize,
    total_cap: usize,
) -> Vec<(String, String)> {
    let q = query.to_lowercase();
    if q.trim().is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for (id, root) in roots {
        if out.len() >= total_cap {
            break;
        }
        let mut mine = 0usize;
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            if mine >= per_root || out.len() >= total_cap {
                break;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                if mine >= per_root || out.len() >= total_cap {
                    break;
                }
                let path = entry.path();
                let Ok(ft) = entry.file_type() else { continue };
                if ft.is_dir() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !SEARCH_SKIP_DIRS.contains(&name.as_str()) {
                        stack.push(path);
                    }
                } else if ft.is_file() {
                    let rel = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .to_string();
                    // Match against a forward-slash form so a "/" query
                    // works on every OS (Windows paths use backslashes).
                    let rel_slash = rel.replace('\\', "/");
                    if rel_slash.to_lowercase().contains(&q) {
                        out.push((id.clone(), rel));
                        mine += 1;
                    }
                }
            }
        }
    }
    out
}

/// YYYYMMDD (UTC) for a unix timestamp — daily backup file names.
pub fn date_stamp(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}{m:02}{d:02}")
}

/// Howard Hinnant's civil-from-days (public-domain algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Given daily-snapshot file names, which to delete so only the
/// newest `keep` stay (names sort by date by construction).
pub fn prune_daily(mut names: Vec<String>, keep: usize) -> Vec<String> {
    names.sort();
    let excess = names.len().saturating_sub(keep);
    names.into_iter().take(excess).collect()
}

/// Cheap fingerprint of the entry names directly inside the given
/// roots (folder-watch change detection; contents are irrelevant).
/// Fixed FNV-1a: the value must be stable across calls/processes.
pub fn roots_signature(roots: &[std::path::PathBuf]) -> u64 {
    let mut names: Vec<String> = Vec::new();
    for root in roots {
        if let Ok(rd) = std::fs::read_dir(root) {
            for e in rd.flatten() {
                names.push(e.file_name().to_string_lossy().to_string());
            }
        }
    }
    names.sort();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for name in &names {
        for b in name.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// GitHub repository name rules (subset): 1-100 chars of
/// [A-Za-z0-9._-], not "." or "..", no leading dot.
pub fn valid_repo_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name != "."
        && name != ".."
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// One persisted journal event kind (activity log).
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum JournalKind {
    RunStarted,
    RunExited,
    RunFailed,
    Installed,
    InstallFailed,
    Cloned,
    CloneFailed,
    Updated,
    UpdateApplied,
}

/// One persisted journal event (one JSON object per line in
/// ~/.labshub/journal.jsonl).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct JournalEvent {
    pub ts: i64,
    pub kind: JournalKind,
    /// Project id (folder name); "" for hub-global events.
    pub project: String,
    pub msg: String,
}

/// Process-wide guard serializing journal appends against the in-place
/// rotation, which runs on a background thread (see `journal()` in the app).
/// Without it, a rotate that reads the file and then rewrites it could
/// truncate a line another thread just appended — a silent loss of a recent
/// event. Both critical sections are tiny and non-nested, so this can never
/// deadlock.
static JOURNAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn journal_guard() -> std::sync::MutexGuard<'static, ()> {
    JOURNAL_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Append one event to the journal file (best-effort; the journal
/// must never break the operation it describes).
pub fn journal_append(path: &std::path::Path, ev: &JournalEvent) {
    let _guard = journal_guard();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(line) = serde_json::to_string(ev) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{line}");
        }
    }
}

/// Trim the journal file to its last `keep` lines (best-effort). Atomic
/// (temp + rename) so a crash mid-write can't leave a torn journal, and
/// serialized against appends via `JOURNAL_LOCK`.
pub fn journal_rotate_in_place(path: &std::path::Path, keep: usize) {
    let _guard = journal_guard();
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= keep {
        return;
    }
    let kept = lines[lines.len() - keep..].join("\n") + "\n";
    let _ = crate::config::write_atomic(path, &kept);
}

/// Load journal events (oldest first); unparseable lines are
/// skipped so one torn write can't lose the whole history.
pub fn journal_load(path: &std::path::Path) -> Vec<JournalEvent> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

// ---------------------------------------------------------------------------
// Operational hub log + remote diagnostics
// ---------------------------------------------------------------------------

/// Serializes hub-log writes (appended from the UI thread and background
/// spawns alike) so a rotate can't interleave with an append.
static HUB_LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

const HUB_LOG_ROTATE_LINES: usize = 2000;

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn hub_log_rotate_if_needed(path: &std::path::Path) {
    // Size-check is a cheap metadata read; only read the contents to trim.
    let big = std::fs::metadata(path)
        .map(|m| m.len() > 1_000_000)
        .unwrap_or(false);
    if !big {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= HUB_LOG_ROTATE_LINES {
        return;
    }
    let kept = lines[lines.len() - HUB_LOG_ROTATE_LINES..].join("\n") + "\n";
    let _ = crate::config::write_atomic(path, &kept);
}

/// Core append (caller holds HUB_LOG_LOCK): timestamp + write + rotate.
fn hub_log_line_locked(path: &std::path::Path, text: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        let _ = writeln!(f, "[{}] {text}", now_secs());
    }
    hub_log_rotate_if_needed(path);
}

/// Append one line to the hub's operational log (~/.labshub/labshub.log).
/// Best-effort: logging must never break the operation it describes.
pub fn hub_log(msg: &str) {
    let _g = HUB_LOG_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    hub_log_line_locked(&crate::config::hub_log_path(), msg);
}

/// Append a multi-line block (e.g. a captured subprocess tail) as one log entry.
pub fn hub_log_block(text: &str) {
    let _g = HUB_LOG_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    hub_log_line_locked(&crate::config::hub_log_path(), text);
}

fn git_out(root: Option<&std::path::Path>, args: &[&str]) -> String {
    let mut c = std::process::Command::new("git");
    if let Some(r) = root {
        c.current_dir(r);
    }
    c.args(args);
    no_window(&mut c);
    c.output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Assemble a self-contained diagnostics report (identity, the hub log tail
/// and the recent journal). This is what the app pushes to the branch for
/// remote debugging when it can't otherwise be reached.
pub fn build_diagnostics_report(reason: &str, git_root: Option<&std::path::Path>) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Labs Hub diagnostics — {reason}\n"));
    out.push_str(&format!("version: {}\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!(
        "os: {} ({})\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    out.push_str(&format!(
        "git toplevel: {}\n",
        git_out(git_root, &["rev-parse", "--show-toplevel"])
    ));
    out.push_str(&format!(
        "git branch: {}\n",
        git_out(git_root, &["rev-parse", "--abbrev-ref", "HEAD"])
    ));
    out.push_str(&format!(
        "git head: {}\n",
        git_out(git_root, &["rev-parse", "--short", "HEAD"])
    ));

    out.push_str("\n--- hub log (tail 400) ---\n");
    match std::fs::read_to_string(crate::config::hub_log_path()) {
        Ok(t) => {
            let lines: Vec<&str> = t.lines().collect();
            let start = lines.len().saturating_sub(400);
            out.push_str(&lines[start..].join("\n"));
            out.push('\n');
        }
        Err(_) => out.push_str("(no hub log yet)\n"),
    }

    out.push_str("\n--- journal (tail 120) ---\n");
    let j = journal_load(&crate::config::journal_path());
    let start = j.len().saturating_sub(120);
    for ev in j.iter().skip(start) {
        out.push_str(&format!(
            "[{}] {:?} [{}] {}\n",
            ev.ts, ev.kind, ev.project, ev.msg
        ));
    }
    out
}

/// Write the diagnostics report into `<repo>/.ci/diagnostics.log` and push it
/// to the dedicated `labshub-diagnostics` branch with `[skip ci]`.
/// `repo_root` is used when known (self-update knows its source); otherwise
/// the current working tree is used. Best-effort; returns an error string
/// describing what failed. The current branch is never advanced (the commit
/// is made on a throwaway branch), so this can never re-trigger self-update.
pub fn push_diagnostics(repo_root: Option<&std::path::Path>, reason: &str) -> Result<(), String> {
    let root: PathBuf = match repo_root {
        Some(p) => p.to_path_buf(),
        None => {
            let t = git_out(None, &["rev-parse", "--show-toplevel"]);
            if t.is_empty() {
                return Err("not inside a git repository".into());
            }
            PathBuf::from(t)
        }
    };
    let report = build_diagnostics_report(reason, Some(&root));
    let ci = root.join(".ci");
    std::fs::create_dir_all(&ci).map_err(|e| e.to_string())?;
    std::fs::write(ci.join("diagnostics.log"), &report).map_err(|e| e.to_string())?;

    // The report goes to a DEDICATED side branch, never to the branch
    // self-update watches: a report on the watched branch would look like a
    // "new commit" and re-trigger self-update on every rebuild (loop). The
    // commit is made on a throwaway branch so the current branch is never
    // advanced — safe even on a dirty working tree (uncommitted work is kept).
    const SIDE: &str = "labshub-diagnostics";
    const TMP: &str = "labshub-diag-tmp";
    let run = |args: &[&str]| -> Result<(), String> {
        let mut c = std::process::Command::new("git");
        c.current_dir(&root).args(args);
        no_window(&mut c);
        let o = c.output().map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(())
        } else {
            Err(format!(
                "git {} failed: {}",
                args.join(" "),
                String::from_utf8_lossy(&o.stderr).trim()
            ))
        }
    };
    // Where to return to: the branch name, or the bare sha if detached.
    let cur_ref = git_out(Some(&root), &["rev-parse", "--abbrev-ref", "HEAD"]);
    let cur = if cur_ref == "HEAD" || cur_ref.is_empty() {
        git_out(Some(&root), &["rev-parse", "HEAD"])
    } else {
        cur_ref
    };
    if cur.is_empty() {
        return Err("cannot determine the current git position".into());
    }
    run(&["checkout", "-B", TMP, &cur])?;
    let pushed = (|| -> Result<(), String> {
        run(&["add", "-f", ".ci/diagnostics.log"])?;
        run(&["commit", "-m", &format!("diagnostics: {reason} [skip ci]")])?;
        // Latest report wins on the side branch (force: each report is a
        // snapshot based on the current code head, not a linear history).
        run(&["push", "origin", &format!("+{TMP}:{SIDE}")])
    })();
    // Always return to the original position (no -f: keep uncommitted work)
    // and drop the throwaway branch, no matter what happened above.
    let restore = run(&["checkout", &cur]);
    let _ = run(&["branch", "-D", TMP]);
    match (pushed, restore) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), _) => Err(e),
        (Ok(()), Err(e)) => Err(e),
    }
}

#[cfg(test)]
mod copy_tests {
    use super::*;

    #[test]
    fn copy_dir_recursive_copies_tree() {
        let base = std::env::temp_dir().join(format!("labshub-copy-{}", std::process::id()));
        let src = base.join("src");
        let dst = base.join("dst");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("a.txt"), "a").unwrap();
        std::fs::write(src.join("sub/b.txt"), "b").unwrap();
        let n = copy_dir_recursive(&src, &dst).unwrap();
        assert_eq!(n, 2);
        assert_eq!(std::fs::read_to_string(dst.join("sub/b.txt")).unwrap(), "b");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn orphaned_subdirs_finds_only_unknown_names() {
        let base = std::env::temp_dir().join(format!("labshub-orphan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["keep-a", "gone-b", "keep-c"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        std::fs::write(base.join("a-file"), "x").unwrap();
        let live: std::collections::HashSet<String> = ["keep-a".to_string(), "keep-c".to_string()]
            .into_iter()
            .collect();
        let orphans = orphaned_subdirs(&base, &live);
        assert_eq!(orphans, vec![base.join("gone-b")]);
        // Missing root -> empty, no panic.
        assert!(orphaned_subdirs(&base.join("nope"), &live).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn search_in_files_finds_and_skips() {
        let base = std::env::temp_dir().join(format!("labshub-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let a = base.join("a");
        let b = base.join("b");
        std::fs::create_dir_all(a.join("src")).unwrap();
        std::fs::create_dir_all(a.join("node_modules")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("src/main.rs"), "fn main() {}\n// Hello World\n").unwrap();
        std::fs::write(a.join("node_modules/x.js"), "hello\n").unwrap();
        std::fs::write(a.join("bin.dat"), b"he\0llo").unwrap();
        std::fs::write(b.join("readme.md"), "say hello\n").unwrap();
        let roots = vec![("a".to_string(), a.clone()), ("b".to_string(), b.clone())];
        let hits = search_in_files(&roots, "hello", 5, 200);
        let files: Vec<(String, String)> = hits
            .iter()
            .map(|(id, h)| (id.clone(), h.file.replace('\\', "/")))
            .collect();
        assert_eq!(
            files,
            [
                ("a".to_string(), "src/main.rs".to_string()),
                ("b".to_string(), "readme.md".to_string())
            ]
        );
        assert_eq!(hits[0].1.line, 2);
        // Caps and empty query behave.
        assert!(search_in_files(&roots, "hello", 0, 200).is_empty());
        assert!(search_in_files(&roots, "  ", 5, 200).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn terminal_candidates_prefers_env() {
        let c = terminal_candidates(Some("wezterm"));
        assert_eq!(c[0], "wezterm");
        assert!(c.contains(&"xterm".to_string()));
        let c2 = terminal_candidates(Some("xterm"));
        assert_eq!(c2.iter().filter(|t| *t == "xterm").count(), 1);
        assert_eq!(terminal_candidates(None)[0], "xterm");
        assert_eq!(terminal_candidates(Some("  "))[0], "xterm");
    }

    #[test]
    fn search_filenames_matches_paths_and_skips() {
        let base = std::env::temp_dir().join(format!("labshub-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let a = base.join("a");
        std::fs::create_dir_all(a.join("src")).unwrap();
        std::fs::create_dir_all(a.join("node_modules")).unwrap();
        std::fs::write(a.join("src/auth.rs"), "x").unwrap();
        std::fs::write(a.join("src/main.rs"), "x").unwrap();
        std::fs::write(a.join("node_modules/auth.js"), "x").unwrap();
        let roots = vec![("a".to_string(), a.clone())];
        let hits = search_filenames(&roots, "auth", 10, 100);
        let files: Vec<(String, String)> = hits
            .iter()
            .map(|(id, f)| (id.clone(), f.replace('\\', "/")))
            .collect();
        assert_eq!(files, [("a".to_string(), "src/auth.rs".to_string())]);
        // Path substrings match too; caps and blank queries behave.
        assert_eq!(search_filenames(&roots, "src/ma", 10, 100).len(), 1);
        assert!(search_filenames(&roots, "auth", 0, 100).is_empty());
        assert!(search_filenames(&roots, " ", 10, 100).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn date_stamp_known_days() {
        assert_eq!(date_stamp(0), "19700101");
        assert_eq!(date_stamp(951_782_400), "20000229");
        assert_eq!(date_stamp(1_761_955_200), "20251101");
        // Negative (pre-epoch) still formats sanely.
        assert_eq!(date_stamp(-86_400), "19691231");
    }

    #[test]
    fn prune_daily_keeps_newest() {
        let names: Vec<String> = (1..=10)
            .map(|d| format!("config-202501{d:02}.json"))
            .collect();
        let del = prune_daily(names.clone(), 7);
        assert_eq!(del.len(), 3);
        assert_eq!(del[0], "config-20250101.json");
        assert!(prune_daily(names[..3].to_vec(), 7).is_empty());
    }

    #[test]
    fn roots_signature_changes_with_names() {
        let base = std::env::temp_dir().join(format!("labshub-sig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("a")).unwrap();
        let s1 = roots_signature(std::slice::from_ref(&base));
        std::fs::create_dir_all(base.join("b")).unwrap();
        let s2 = roots_signature(std::slice::from_ref(&base));
        assert_ne!(s1, s2);
        // Deterministic across calls (no random hasher state).
        assert_eq!(s2, roots_signature(std::slice::from_ref(&base)));
        assert_eq!(
            roots_signature(&[]),
            roots_signature(&[base.join("missing")])
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn repo_name_rules() {
        assert!(valid_repo_name("my-proto_2.0"));
        assert!(valid_repo_name("a"));
        assert!(!valid_repo_name(""));
        assert!(!valid_repo_name("."));
        assert!(!valid_repo_name(".."));
        assert!(!valid_repo_name(".hidden"));
        assert!(!valid_repo_name("has space"));
        assert!(!valid_repo_name("с-русским"));
        assert!(!valid_repo_name(&"x".repeat(101)));
    }

    #[test]
    fn journal_append_load_rotate() {
        let base = std::env::temp_dir().join(format!("labshub-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let path = base.join("journal.jsonl");
        let ev = |ts: i64, msg: &str| JournalEvent {
            ts,
            kind: JournalKind::RunStarted,
            project: "p".into(),
            msg: msg.into(),
        };
        journal_append(&path, &ev(1, "one"));
        journal_append(&path, &ev(2, "two"));
        journal_append(&path, &ev(3, "three"));
        let loaded = journal_load(&path);
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded[0].msg, "one");
        // Rotate keeps the newest `keep` good lines.
        journal_rotate_in_place(&path, 2);
        let loaded = journal_load(&path);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].msg, "two");
        assert_eq!(loaded[1].msg, "three");
        // A torn line doesn't lose the good events around it.
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap();
            writeln!(f, "{{torn").unwrap();
        }
        journal_append(&path, &ev(4, "four"));
        let loaded = journal_load(&path);
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded[0].msg, "two");
        assert_eq!(loaded[2].msg, "four");
        let _ = std::fs::remove_dir_all(&base);
    }

    // Exercises the JOURNAL_LOCK: appenders and a rotator hammer the same
    // file from several threads. The invariant is not "no loss" (that is
    // probabilistic) but well-formedness — with the lock every line in the
    // file must be a complete event and the file must stay bounded. Without
    // the lock, a rotate's truncate+rewrite interleaved with an append can
    // leave a torn line, which the assertion below catches.
    #[test]
    fn journal_concurrent_append_and_rotate_stays_well_formed() {
        let base =
            std::env::temp_dir().join(format!("labshub-journal-conc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let path = base.join("journal.jsonl");

        let mut appenders = Vec::new();
        for t in 0..4 {
            let p = path.clone();
            appenders.push(std::thread::spawn(move || {
                for i in 0..40 {
                    let ev = JournalEvent {
                        ts: i as i64,
                        kind: JournalKind::RunStarted,
                        project: format!("t{t}"),
                        msg: format!("e{i}"),
                    };
                    journal_append(&p, &ev);
                }
            }));
        }
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop2 = stop.clone();
        let rp = path.clone();
        let rotator = std::thread::spawn(move || {
            while !stop2.load(std::sync::atomic::Ordering::Relaxed) {
                journal_rotate_in_place(&rp, 60);
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        });

        for h in appenders {
            h.join().unwrap();
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        rotator.join().unwrap();

        // Bound the file, then require every line to be a complete event.
        journal_rotate_in_place(&path, 60);
        let raw = std::fs::read_to_string(&path).unwrap_or_default();
        let nonempty: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
        assert!(!nonempty.is_empty(), "journal empty after 160 appends");
        assert!(
            nonempty.len() <= 60,
            "rotate over-trimmed: {} lines > 60",
            nonempty.len()
        );
        for l in &nonempty {
            assert!(
                serde_json::from_str::<JournalEvent>(l).is_ok(),
                "torn/corrupt journal line: {l:?}"
            );
        }
        let loaded = journal_load(&path);
        assert_eq!(loaded.len(), nonempty.len());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn hub_log_appends_and_report_is_structured() {
        let base = std::env::temp_dir().join(format!("labshub-hublog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let path = base.join("labshub.log");
        hub_log_line_locked(&path, "first line");
        hub_log_line_locked(&path, "second line");
        let t = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(t.contains("first line"));
        assert!(t.contains("second line"));
        assert_eq!(t.lines().count(), 2); // one "[ts] …" line per call

        // The report is structural: it reads the real ~/.labshub (harmless)
        // and git (empty outside a repo), so we only assert the shape.
        let rep = build_diagnostics_report("self-test", None);
        assert!(rep.contains("Labs Hub diagnostics — self-test"));
        assert!(rep.contains("version:"));
        assert!(rep.contains("--- hub log (tail 400) ---"));
        assert!(rep.contains("--- journal (tail 120) ---"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
