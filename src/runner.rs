use crate::config::shared_dir;
use crate::msg::Msg;
use crate::project::{CmdSpec, ServerPlan};
use crate::static_server::{serve, StaticHandle};
use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type LogBuf = Arc<Mutex<VecDeque<String>>>;

pub fn new_log_buf() -> LogBuf {
    Arc::new(Mutex::new(VecDeque::new()))
}

pub fn push_log(buf: &LogBuf, line: String) {
    if let Ok(mut g) = buf.lock() {
        g.push_back(line);
        while g.len() > 800 {
            g.pop_front();
        }
    }
}

// ---------------------------------------------------------------------------
// Command construction
// ---------------------------------------------------------------------------

/// On Windows these are .cmd/.bat shims that CreateProcess cannot start
/// directly — they must go through `cmd /C`.
#[cfg(windows)]
const SHIMS: [&str; 8] = [
    "npm", "pnpm", "yarn", "npx", "pnpx", "code", "composer", "bundle",
];

#[cfg(windows)]
fn shell_command(s: &str) -> Command {
    let mut c = Command::new("cmd");
    c.args(["/C", s]);
    c
}

#[cfg(not(windows))]
fn shell_command(s: &str) -> Command {
    let mut c = Command::new("sh");
    c.args(["-c", s]);
    c
}

/// Human-readable command line for the log panel — knowing WHAT was
/// launched (e.g. `cargo run` vs `cargo run -p app`) saves a lot of
/// guessing when a server dies instantly.
fn describe(spec: &CmdSpec) -> String {
    match spec {
        CmdSpec::Shell(s) => s.clone(),
        CmdSpec::Args(prog, args) => {
            if args.is_empty() {
                prog.clone()
            } else {
                format!("{prog} {}", args.join(" "))
            }
        }
    }
}

/// Human text for a spawn failure; a missing program gets pointed
/// at Settings → Диагностика instead of a raw OS error.
pub fn spawn_err(what: &str, spec: &CmdSpec, e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound {
        if let CmdSpec::Args(prog, _) = spec {
            return format!(
                "Не найдена программа «{prog}» — установите её или проверьте, что она есть в PATH (Настройки → Диагностика)"
            );
        }
    }
    format!("Не удалось запустить {what}: {e}")
}

pub fn build_command(spec: &CmdSpec) -> Command {
    let mut c = match spec {
        CmdSpec::Shell(s) => shell_command(s),
        CmdSpec::Args(prog, args) => {
            #[cfg(windows)]
            {
                if SHIMS.contains(&prog.as_str()) {
                    let mut c = Command::new("cmd");
                    c.arg("/C").arg(prog).args(args);
                    crate::util::no_window(&mut c);
                    return c;
                }
            }
            let mut c = Command::new(prog);
            c.args(args);
            c
        }
    };
    crate::util::no_window(&mut c);
    c
}

/// Environment shared by every child process.
/// Points package caches at one shared location so downloads are reused
/// by all projects (pnpm's store is configured separately at install time).
fn apply_env(c: &mut Command, port: Option<u16>) {
    let shared = shared_dir();
    c.env("NO_COLOR", "1")
        .env("FORCE_COLOR", "0")
        .env("BROWSER", "none")
        .env("PYTHONUNBUFFERED", "1")
        .env("npm_config_cache", shared.join("npm-cache"))
        // One shared pnpm store for every process (not just our own
        // install: scripts inside projects that call pnpm land in the
        // same content-addressable store → hard-linked, downloaded once).
        .env("npm_config_store_dir", shared.join("pnpm-store"))
        .env("PIP_CACHE_DIR", shared.join("pip-cache"))
        // corepack (the pnpm fallback) must not stop to ask questions.
        .env("COREPACK_ENABLE_DOWNLOAD_PROMPT", "0");
    // Shared Rust compiler cache across projects/branches when present
    // (crate downloads already share ~/.cargo globally by design).
    if crate::util::exe_exists("sccache") {
        c.env("RUSTC_WRAPPER", "sccache");
    }
    if let Some(p) = port {
        c.env("PORT", p.to_string()).env("HOST", "127.0.0.1");
    }
}

// ---------------------------------------------------------------------------
// One-shot commands (dependency installation)
// ---------------------------------------------------------------------------

pub fn run_captured(
    spec: &CmdSpec,
    cwd: &Path,
    logs: &LogBuf,
    extra_env: &[(String, String)],
) -> Result<(), String> {
    let mut cmd = build_command(spec);
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_env(&mut cmd, None);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().map_err(|e| spawn_err("команду", spec, &e))?;

    let mut handles = Vec::new();
    if let Some(out) = child.stdout.take() {
        handles.push(spawn_plain_reader(out, logs.clone()));
    }
    if let Some(err) = child.stderr.take() {
        handles.push(spawn_plain_reader(err, logs.clone()));
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    for h in handles {
        let _ = h.join();
    }
    if status.success() {
        Ok(())
    } else {
        Err(match status.code() {
            Some(code) => format!("Команда завершилась с кодом {code}"),
            None => "Команда была прервана".to_string(),
        })
    }
}

fn spawn_plain_reader<R: std::io::Read + Send + 'static>(
    pipe: R,
    logs: LogBuf,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let reader = BufReader::new(pipe);
        for line in reader.lines() {
            match line {
                Ok(l) => push_log(&logs, strip_ansi(&l)),
                Err(_) => break,
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Long-running dev servers
// ---------------------------------------------------------------------------

enum ProcHandle {
    Child { pid: u32 },
    Static(StaticHandle),
}

pub struct Running {
    pub port: u16,
    pub url: Arc<Mutex<Option<String>>>,
    pub stop_requested: Arc<AtomicBool>,
    /// When this run started (for the "exited immediately" hint).
    pub started_at: std::time::Instant,
    handle: ProcHandle,
}

impl Running {
    pub fn url(&self) -> Option<String> {
        self.url.lock().ok().and_then(|g| g.clone())
    }

    pub fn stop(&self) {
        self.stop_requested.store(true, Ordering::Relaxed);
        match &self.handle {
            ProcHandle::Child { pid } => kill_tree(*pid),
            ProcHandle::Static(h) => h.stop.store(true, Ordering::Relaxed),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Replace `{port}` placeholders (used by hub.json "env" values).
pub fn subst_port(s: &str, port: u16) -> String {
    s.replace("{port}", &port.to_string())
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_server(
    id: &str,
    plan: &ServerPlan,
    extra_env: &[(String, String)],
    cwd: &Path,
    port: u16,
    logs: LogBuf,
    tx: std::sync::mpsc::Sender<Msg>,
    ctx: egui::Context,
) -> Result<Running, String> {
    let url_slot: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let stop_requested = Arc::new(AtomicBool::new(false));

    match plan {
        ServerPlan::Static(root) => {
            let h = serve(root.clone(), port);
            let url = format!("http://127.0.0.1:{port}");
            if let Ok(mut g) = url_slot.lock() {
                *g = Some(url);
            }
            push_log(
                &logs,
                format!(
                    "[labshub] Статика: {} → http://127.0.0.1:{port}",
                    root.display()
                ),
            );
            Ok(Running {
                port,
                url: url_slot,
                stop_requested,
                started_at: std::time::Instant::now(),
                handle: ProcHandle::Static(h),
            })
        }
        ServerPlan::Cmd(spec) => {
            push_log(
                &logs,
                format!(
                    "[labshub] Команда: {}  ·  папка: {}",
                    describe(spec),
                    cwd.display()
                ),
            );
            let mut cmd = build_command(spec);
            cmd.current_dir(cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            apply_env(&mut cmd, Some(port));
            for (k, v) in extra_env {
                cmd.env(k, subst_port(v, port));
            }
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                cmd.process_group(0);
            }
            let mut child = cmd.spawn().map_err(|e| spawn_err("сервер", spec, &e))?;
            let pid = child.id();

            if let Some(out) = child.stdout.take() {
                spawn_url_reader(
                    out,
                    logs.clone(),
                    url_slot.clone(),
                    id.to_string(),
                    tx.clone(),
                    ctx.clone(),
                );
            }
            if let Some(err) = child.stderr.take() {
                spawn_url_reader(
                    err,
                    logs.clone(),
                    url_slot.clone(),
                    id.to_string(),
                    tx.clone(),
                    ctx.clone(),
                );
            }

            // Fallback URL detection: probe the assigned port in case the
            // server never prints its URL.
            {
                let slot = url_slot.clone();
                let tx2 = tx.clone();
                let ctx2 = ctx.clone();
                let sr = stop_requested.clone();
                let id2 = id.to_string();
                std::thread::spawn(move || {
                    for _ in 0..150 {
                        std::thread::sleep(Duration::from_millis(400));
                        if sr.load(Ordering::Relaxed) {
                            return;
                        }
                        if slot.lock().map(|g| g.is_some()).unwrap_or(false) {
                            return;
                        }
                        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                            set_url(
                                &slot,
                                &format!("http://127.0.0.1:{port}"),
                                &id2,
                                &tx2,
                                &ctx2,
                            );
                            return;
                        }
                    }
                });
            }

            // Exit monitor (owns the Child handle).
            {
                let tx2 = tx.clone();
                let ctx2 = ctx.clone();
                let sr = stop_requested.clone();
                let id2 = id.to_string();
                std::thread::spawn(move || {
                    let code = child.wait().ok().and_then(|s| s.code());
                    let _ = tx2.send(Msg::Exited {
                        id: id2,
                        code,
                        requested: sr.load(Ordering::Relaxed),
                    });
                    ctx2.request_repaint();
                });
            }

            push_log(
                &logs,
                format!("[labshub] Процесс запущен (pid {pid}), PORT={port}"),
            );
            Ok(Running {
                port,
                url: url_slot,
                stop_requested,
                started_at: std::time::Instant::now(),
                handle: ProcHandle::Child { pid },
            })
        }
    }
}

fn spawn_url_reader<R: std::io::Read + Send + 'static>(
    pipe: R,
    logs: LogBuf,
    url_slot: Arc<Mutex<Option<String>>>,
    id: String,
    tx: std::sync::mpsc::Sender<Msg>,
    ctx: egui::Context,
) {
    std::thread::spawn(move || {
        let reader = BufReader::new(pipe);
        for line in reader.lines() {
            let raw = match line {
                Ok(l) => l,
                Err(_) => break,
            };
            let clean = strip_ansi(&raw);
            if let Some(u) = find_local_url(&clean) {
                set_url(&url_slot, &u, &id, &tx, &ctx);
            }
            push_log(&logs, clean);
        }
    });
}

fn set_url(
    slot: &Arc<Mutex<Option<String>>>,
    url: &str,
    id: &str,
    tx: &std::sync::mpsc::Sender<Msg>,
    ctx: &egui::Context,
) {
    let first = match slot.lock() {
        Ok(mut g) => {
            if g.is_none() {
                *g = Some(url.to_string());
                true
            } else {
                false
            }
        }
        Err(_) => false,
    };
    if first {
        let _ = tx.send(Msg::UrlDetected {
            id: id.to_string(),
            url: url.to_string(),
        });
        ctx.request_repaint();
    }
}

// ---------------------------------------------------------------------------
// Process-tree termination, ports, text helpers
// ---------------------------------------------------------------------------

/// Dev servers spawn grandchildren (npm → node → …), so the whole tree dies.
#[cfg(windows)]
pub fn kill_tree(pid: u32) {
    let mut c = Command::new("taskkill");
    c.args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::util::no_window(&mut c);
    let _ = c.status();
}

#[cfg(unix)]
pub fn kill_tree(pid: u32) {
    // Negative pid = whole process group (we spawn with process_group(0)).
    let _ = Command::new("kill")
        .args(["-TERM", &format!("-{pid}")])
        .status();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{pid}")])
            .status();
    });
}

#[cfg(not(any(windows, unix)))]
pub fn kill_tree(_pid: u32) {}

pub fn free_port(base: u16, used: &HashSet<u16>) -> Option<u16> {
    for p in base..base.saturating_add(300) {
        if used.contains(&p) {
            continue;
        }
        if std::net::TcpListener::bind(("127.0.0.1", p)).is_ok() {
            return Some(p);
        }
    }
    None
}

/// Rough severity of one log line, for tinting/filtering in the
/// log panel. Substring heuristics over the lowercased line —
/// deliberately small and predictable, English + Russian.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogKind {
    Normal,
    Warn,
    Error,
}

pub fn log_line_kind(line: &str) -> LogKind {
    let l = line.to_lowercase();
    const ERR: &[&str] = &[
        "error",
        "panic",
        "failed",
        "failure",
        "exception",
        "traceback",
        "eaddrinuse",
        "address already in use",
        "fatal",
        "denied",
        "refused",
        "cannot",
        "could not",
        "npm err",
        "ошибка",
        "не удалось",
    ];
    if ERR.iter().any(|k| l.contains(k)) {
        return LogKind::Error;
    }
    const WARN: &[&str] = &["warn", "deprecated", "предупреж"];
    if WARN.iter().any(|k| l.contains(k)) {
        return LogKind::Warn;
    }
    LogKind::Normal
}

pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.next() {
                Some('[') => {
                    for nc in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&nc) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    for nc in chars.by_ref() {
                        if nc == '\u{7}' {
                            break;
                        }
                    }
                }
                _ => {}
            }
        } else if c != '\r' {
            out.push(c);
        }
    }
    out
}

/// Find the first http(s)://localhost / 127.0.0.1 URL in a log line.
pub fn find_local_url(line: &str) -> Option<String> {
    let mut rest = line;
    loop {
        let idx = rest.find("http")?;
        let tail = &rest[idx..];
        let scheme_len = if tail.starts_with("https://") {
            8
        } else if tail.starts_with("http://") {
            7
        } else {
            rest = &rest[idx + 4..];
            continue;
        };
        let after = &tail[scheme_len..];
        let end = after
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '<')
            .unwrap_or(after.len());
        let hostport = &after[..end];
        let host: &str = if hostport.starts_with("[::1]") {
            "[::1]"
        } else {
            let hend = hostport.find([':', '/']).unwrap_or(hostport.len());
            &hostport[..hend]
        };
        if host == "localhost" || host == "127.0.0.1" || host == "0.0.0.0" || host == "[::1]" {
            let url = &tail[..scheme_len + end];
            let url = url.trim_end_matches([',', ')', ']', '.']);
            let url = url
                .replacen("0.0.0.0", "127.0.0.1", 1)
                .replacen("[::1]", "127.0.0.1", 1);
            return Some(url);
        }
        rest = &rest[idx + 4..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_csi_codes_and_cr() {
        assert_eq!(
            strip_ansi("\u{1b}[1;32mLocal:\u{1b}[0m ready\r"),
            "Local: ready"
        );
        assert_eq!(strip_ansi("plain text"), "plain text");
    }

    #[test]
    fn strips_osc_sequences() {
        assert_eq!(
            strip_ansi("\u{1b}]8;;http://example.com\u{7}link\u{1b}]8;;\u{7}"),
            "link"
        );
    }

    #[test]
    fn finds_dev_server_urls() {
        // Vite / Next.js style output lines.
        assert_eq!(
            find_local_url("  ➜  Local:   http://localhost:5173/").as_deref(),
            Some("http://localhost:5173/")
        );
        assert_eq!(
            find_local_url("- Local:        http://localhost:3000").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            find_local_url("ready at https://localhost:8443/app").as_deref(),
            Some("https://localhost:8443/app")
        );
    }

    #[test]
    fn normalizes_wildcard_hosts() {
        assert_eq!(
            find_local_url("Listening on http://0.0.0.0:8080/index").as_deref(),
            Some("http://127.0.0.1:8080/index")
        );
        assert_eq!(
            find_local_url("preview http://[::1]:4173/").as_deref(),
            Some("http://127.0.0.1:4173/")
        );
    }

    #[test]
    fn trims_trailing_punctuation() {
        assert_eq!(
            find_local_url("open http://localhost:3000.").as_deref(),
            Some("http://localhost:3000")
        );
        assert_eq!(
            find_local_url("(http://127.0.0.1:5000)").as_deref(),
            Some("http://127.0.0.1:5000")
        );
    }

    #[test]
    fn skips_external_urls() {
        assert_eq!(
            find_local_url("docs: https://example.com/http-guide").as_deref(),
            None
        );
        // External first, then local: the local one wins.
        assert_eq!(
            find_local_url("https://example.com then http://localhost:9999").as_deref(),
            Some("http://localhost:9999")
        );
        assert_eq!(find_local_url("no urls here at all"), None);
        assert_eq!(find_local_url("httpserver started"), None);
    }

    #[test]
    fn free_port_skips_used() {
        let used: HashSet<u16> = [49200, 49201].into_iter().collect();
        // 49202 may theoretically be taken; accept any port > 49201 in range.
        match free_port(49200, &used) {
            Some(p) => assert!((49202..49500).contains(&p)),
            None => panic!("expected a free port near 49202"),
        }
    }

    #[test]
    fn free_port_exhausted_range() {
        // base..saturating_add(300) is empty at the very top of u16.
        assert_eq!(free_port(u16::MAX, &HashSet::new()), None);
    }

    #[test]
    fn subst_port_replaces_all_placeholders() {
        assert_eq!(
            subst_port("http://127.0.0.1:{port}/cb?p={port}", 4201),
            "http://127.0.0.1:4201/cb?p=4201"
        );
        assert_eq!(subst_port("no placeholder", 4201), "no placeholder");
        assert_eq!(subst_port("{port}", 80), "80");
    }
    #[test]
    fn spawn_err_explains_missing_program() {
        let spec = CmdSpec::Args("cargo".into(), vec!["run".into()]);
        let e = std::io::Error::from(std::io::ErrorKind::NotFound);
        let s = spawn_err("сервер", &spec, &e);
        assert!(s.contains("cargo") && s.contains("Диагностика"), "{s}");
        let e2 = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let s2 = spawn_err("сервер", &spec, &e2);
        assert!(s2.starts_with("Не удалось запустить сервер"), "{s2}");
    }

    #[test]
    fn log_line_kinds_classify() {
        assert_eq!(log_line_kind("[vite] ready in 300 ms"), LogKind::Normal);
        assert_eq!(log_line_kind("npm WARN deprecated foo@1.0"), LogKind::Warn);
        assert_eq!(
            log_line_kind("Error: listen EADDRINUSE: 5173"),
            LogKind::Error
        );
        assert_eq!(log_line_kind("thread 'main' panicked at x"), LogKind::Error);
        assert_eq!(
            log_line_kind("[labshub] Ошибка установки: сеть"),
            LogKind::Error
        );
        assert_eq!(log_line_kind("Предупреждение: порт занят"), LogKind::Warn);
        assert_eq!(log_line_kind("GET / 200 in 12ms"), LogKind::Normal);
    }
}
