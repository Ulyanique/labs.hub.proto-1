use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub struct StaticHandle {
    pub stop: Arc<AtomicBool>,
}

/// Tiny built-in static file server for pure HTML/CSS/JS projects.
/// Serves index.html as an SPA fallback for unknown routes.
pub fn serve(root: PathBuf, port: u16) -> StaticHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    std::thread::spawn(move || {
        // Retry briefly: on restart the previous socket may still be closing.
        let mut server = None;
        for _ in 0..12 {
            if stop2.load(Ordering::Relaxed) {
                return;
            }
            match tiny_http::Server::http(("127.0.0.1", port)) {
                Ok(s) => {
                    server = Some(s);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
        }
        let server = match server {
            Some(s) => s,
            None => return,
        };
        loop {
            if stop2.load(Ordering::Relaxed) {
                break;
            }
            match server.recv_timeout(Duration::from_millis(200)) {
                Ok(Some(req)) => handle(&root, req),
                Ok(None) => continue,
                Err(_) => break,
            }
        }
    });
    StaticHandle { stop }
}

fn handle(root: &Path, req: tiny_http::Request) {
    let raw_url = req.url().to_string();
    let rel = raw_url.split('?').next().unwrap_or("/");
    let rel = percent_decode(rel.trim_start_matches('/'));

    // Join safely: no escaping the served root.
    let mut path = root.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            continue;
        }
        path.push(part);
    }
    if path.is_dir() {
        path.push("index.html");
    }
    if !path.is_file() {
        let idx = root.join("index.html");
        if idx.is_file() {
            path = idx;
        }
    }

    if path.is_file() {
        if let Ok(file) = File::open(&path) {
            let resp = tiny_http::Response::from_file(file);
            let resp = match tiny_http::Header::from_bytes(
                &b"Content-Type"[..],
                mime_for(&path).as_bytes(),
            ) {
                Ok(h) => resp.with_header(h),
                Err(_) => resp,
            };
            let _ = req.respond(resp);
            return;
        }
    }
    let _ = req.respond(tiny_http::Response::from_string("404 Not Found").with_status_code(404));
}

fn percent_decode(s: &str) -> String {
    fn hex(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn mime_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "txt" | "md" => "text/plain; charset=utf-8",
        "xml" => "text/xml; charset=utf-8",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}
