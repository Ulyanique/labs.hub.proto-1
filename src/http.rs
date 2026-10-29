use crate::app::App;
use crate::detect::preview_file;
use crate::json::{object, Json};
use crate::proxy;
use crate::util::{query_values, url_decode, valid_id};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub type Headers = Vec<(String, String)>;

const INDEX: &str = include_str!("../ui/index.html");
const APP_JS: &str = include_str!("../ui/app.js");
const STYLE: &str = include_str!("../ui/style.css");
const ICONS: &str = include_str!("../ui/icons.js");
const FAVICON: &str = include_str!("../ui/assets/favicon.svg");

pub struct Request {
    pub method: String,
    pub raw_path: String,
    pub path: String,
    pub raw_query: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}
impl Request {
    fn read(stream: &mut TcpStream) -> io::Result<Option<Self>> {
        let mut first = Vec::with_capacity(128);
        let length = read_line(stream, &mut first, 8192)?;
        if length == 0 {
            return Ok(None);
        }
        let first = String::from_utf8_lossy(&first).into_owned();
        let parts: Vec<&str> = first.split_whitespace().collect();
        if parts.len() != 3 || !parts[2].starts_with("HTTP/1.") {
            return Ok(None);
        }
        let (raw_path, query) = parts[1].split_once('?').unwrap_or((parts[1], ""));
        let path = url_decode(raw_path).map_err(io::Error::other)?;
        let headers = read_fields(stream, 128 * 1024)?;
        if header(&headers, "transfer-encoding").is_some() {
            return Err(io::Error::other("Chunked requests are not supported"));
        }
        let length = header(&headers, "content-length")
            .unwrap_or("0")
            .parse::<usize>()
            .map_err(io::Error::other)?;
        let limit = if path.starts_with("/preview/") {
            64 * 1024 * 1024
        } else {
            1024 * 1024
        };
        if length > limit {
            return Err(io::Error::other("Request body is too large"));
        }
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body)?;
        Ok(Some(Self {
            method: parts[0].to_owned(),
            raw_path: raw_path.to_owned(),
            path,
            raw_query: query.to_owned(),
            query: query_values(query),
            headers,
            body,
        }))
    }
    fn json(&self) -> Result<Json, String> {
        if self.body.is_empty() {
            return Ok(Json::Null);
        }
        let text = std::str::from_utf8(&self.body).map_err(|_| "Тело запроса должно быть UTF-8")?;
        Json::parse(text)
    }
}

pub fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}
fn read_line(stream: &mut impl Read, line: &mut Vec<u8>, limit: usize) -> io::Result<usize> {
    let mut byte = [0u8; 1];
    let mut count = 0;
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Ok(count),
            Ok(_) => {
                count += 1;
                if count > limit || line.len() >= limit {
                    return Err(io::Error::other("HTTP line too long"));
                }
                if byte[0] == b'\n' {
                    if line.last() == Some(&b'\r') {
                        line.pop();
                    }
                    return Ok(count);
                }
                line.push(byte[0]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}
fn read_fields(stream: &mut impl Read, limit: usize) -> io::Result<Vec<(String, String)>> {
    let mut headers = Vec::new();
    let mut total = 0;
    loop {
        let mut line = Vec::new();
        total += read_line(stream, &mut line, 16_384)?;
        if total > limit || headers.len() >= 100 {
            return Err(io::Error::other("HTTP headers too large"));
        }
        if line.is_empty() {
            return Ok(headers);
        }
        let line = String::from_utf8_lossy(&line);
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| io::Error::other("Invalid HTTP header"))?;
        if key.is_empty()
            || key.bytes().any(|b| b <= 32 || b == 127)
            || value.bytes().any(|b| b < 32 && b != b'\t' || b == 127)
        {
            return Err(io::Error::other("Invalid HTTP header"));
        }
        headers.push((key.to_owned(), value.trim().to_owned()));
    }
}
pub fn read_headers(stream: &mut impl Read, limit: usize) -> io::Result<Option<(u16, Headers)>> {
    let mut line = Vec::new();
    if read_line(stream, &mut line, 8192)? == 0 {
        return Ok(None);
    }
    let line = String::from_utf8_lossy(&line);
    let mut parts = line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    let status = parts
        .next()
        .unwrap_or_default()
        .parse::<u16>()
        .map_err(io::Error::other)?;
    if !version.starts_with("HTTP/1.") {
        return Err(io::Error::other("Invalid HTTP response"));
    }
    Ok(Some((status, read_fields(stream, limit)?)))
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub cross_origin: bool,
}
impl Response {
    pub fn new(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".into(), content_type.into())],
            body,
            cross_origin: false,
        }
    }
    pub fn text(status: u16, text: &str) -> Self {
        Self::new(
            status,
            "text/plain; charset=utf-8",
            text.as_bytes().to_vec(),
        )
    }
    pub fn json(status: u16, value: Json) -> Self {
        Self::new(
            status,
            "application/json; charset=utf-8",
            value.to_string().into_bytes(),
        )
    }
    pub fn write(&self, stream: &mut impl Write) -> io::Result<()> {
        let reason = match self.status {
            200 => "OK",
            201 => "Created",
            302 => "Found",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            413 => "Payload Too Large",
            500 => "Internal Server Error",
            502 => "Bad Gateway",
            503 => "Service Unavailable",
            _ => "Response",
        };
        let mut head = format!("HTTP/1.1 {} {reason}\r\nServer: LabsHub\r\nContent-Length: {}\r\nConnection: close\r\n", self.status, self.body.len());
        for (key, value) in &self.headers {
            head.push_str(&format!("{key}: {value}\r\n"));
        }
        head.push_str("X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\n\r\n");
        stream.write_all(head.as_bytes())?;
        stream.write_all(&self.body)?;
        stream.flush()
    }
}

fn host_name(host: &str) -> String {
    let host = host.to_ascii_lowercase();
    if host.starts_with('[') {
        host.split(']')
            .next()
            .unwrap_or_default()
            .trim_start_matches('[')
            .to_owned()
    } else {
        host.split(':').next().unwrap_or_default().to_owned()
    }
}
fn same_origin(request: &Request) -> bool {
    let Some(origin) = header(&request.headers, "origin") else {
        return true;
    };
    let Some(host) = header(&request.headers, "host") else {
        return false;
    };
    let value = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
        .unwrap_or_default();
    host_name(value) == host_name(host)
}

pub fn serve(listener: TcpListener, app: Arc<App>, preview_only: bool) -> io::Result<()> {
    listener.set_nonblocking(true)?;
    let connections = Arc::new(AtomicUsize::new(0));
    while !app.shutting_down.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((mut stream, _)) => {
                if connections.load(Ordering::Relaxed) >= 128 {
                    let _ = Response::text(503, "Слишком много соединений. Попробуйте позже.")
                        .write(&mut stream);
                    continue;
                }
                connections.fetch_add(1, Ordering::Relaxed);
                let app = app.clone();
                let count = connections.clone();
                if let Err(error) = std::thread::Builder::new()
                    .name("http-request".into())
                    .spawn(move || {
                        let _ = handle(stream, app, preview_only);
                        count.fetch_sub(1, Ordering::Relaxed);
                    })
                {
                    connections.fetch_sub(1, Ordering::Relaxed);
                    eprintln!("HTTP thread: {error}");
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(40))
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn handle(mut stream: TcpStream, app: Arc<App>, preview_only: bool) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    stream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let request = match Request::read(&mut stream) {
        Ok(Some(request)) => request,
        Ok(None) => return Ok(()),
        Err(_) => return Response::text(400, "Некорректный HTTP-запрос.").write(&mut stream),
    };
    let host = header(&request.headers, "host").unwrap_or_default();
    let host_ok = host_name(host) == "localhost"
        || host_name(host) == "127.0.0.1"
        || host_name(host) == "::1"
        || (if preview_only {
            &app.preview_origin
        } else {
            &app.public_origin
        })
        .as_ref()
        .is_some_and(|origin| host_name(origin) == host_name(host));
    if !host_ok {
        return Response::text(403, "Этот адрес не разрешён для хаба.").write(&mut stream);
    }
    if preview_only && !request.path.starts_with("/preview/") {
        return Response::text(404, "Здесь доступны только превью проектов.").write(&mut stream);
    }
    if request.path.starts_with("/preview/") {
        let rest = &request.path["/preview/".len()..];
        let (id, raw_rest) = rest.split_once('/').unwrap_or((rest, ""));
        let id = id.to_owned();
        if !valid_id(&id) {
            return Response::text(404, "Проект не найден.").write(&mut stream);
        }
        let instance = match app.config.lock().unwrap().instance(&id) {
            Ok(instance) => instance,
            Err(error) => return Response::text(404, &error).write(&mut stream),
        };
        let root = match app.instance_path(&instance) {
            Ok(path) => path,
            Err(error) => return Response::text(404, &error).write(&mut stream),
        };
        if raw_rest == "__labs_preview__" && !preview_only {
            return match preview_file(&root) {
                Some(path) => {
                    let mut response = proxy::static_response(
                        &root,
                        &path.strip_prefix(&root).unwrap_or(&path).to_string_lossy(),
                        None,
                    );
                    response.cross_origin = false;
                    response
                        .headers
                        .retain(|(k, _)| k != "Content-Security-Policy");
                    response.write(&mut stream)
                }
                None => Response::text(404, "Нет изображения превью.").write(&mut stream),
            };
        }
        if !preview_only {
            let location = preview_location(&app, host, &request.raw_path);
            let mut response = Response::text(302, "");
            response.headers.push(("Location".into(), location));
            return response.write(&mut stream);
        }
        if !rest.ends_with('/') && !rest.contains('/') {
            let query = if request.raw_query.is_empty() {
                String::new()
            } else {
                format!("?{}", request.raw_query)
            };
            let mut response = Response::text(302, "");
            response
                .headers
                .push(("Location".into(), format!("/preview/{id}/{query}")));
            return response.write(&mut stream);
        }
        let runtime = app.runtime(&id);
        if runtime.status != crate::runtime::Status::Running {
            return Response::new(503, "text/html; charset=utf-8", b"<!doctype html><meta charset=utf-8><meta http-equiv=refresh content=2><style>body{font:14px system-ui;background:#f7f7f5;color:#777;display:grid;place-content:center;height:90vh}</style><body><p>Preparing preview...</p>".to_vec()).write(&mut stream);
        }
        app.touch(&id);
        if let Some(port) = runtime.port {
            stream.set_write_timeout(None)?;
            return proxy::proxy(stream, request, port, &id);
        }
        let prefix = format!("/preview/{id}");
        let raw = request.raw_path.strip_prefix(&prefix).unwrap_or("/");
        let mut response = proxy::static_response(&root, raw, Some(&format!("/preview/{id}/")));
        if request.method == "HEAD" {
            response.body.clear();
        }
        return response.write(&mut stream);
    }
    if request.path == "/api/health" && request.method == "GET" {
        return Response::json(
            200,
            object([
                ("ok", true.into()),
                ("version", env!("CARGO_PKG_VERSION").into()),
                ("build", crate::build::id().into()),
            ]),
        )
        .write(&mut stream);
    }
    if request.path.starts_with("/api/") {
        let supplied = header(&request.headers, "x-labs-session").unwrap_or_default();
        if supplied.len() != app.session.len()
            || supplied
                .bytes()
                .zip(app.session.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                != 0
        {
            return Response::json(
                401,
                object([("error", "Сессия хаба устарела. Обновите страницу.".into())]),
            )
            .write(&mut stream);
        }
        if !same_origin(&request) {
            return Response::json(
                403,
                object([("error", "Запрос с другого сайта запрещён.".into())]),
            )
            .write(&mut stream);
        }
        let response = match route(&app, &request) {
            Ok(value) => Response::json(200, value),
            Err(error) => Response::json(
                400,
                object([("error", crate::util::redact(&error, &app.token()).into())]),
            ),
        };
        return response.write(&mut stream);
    }
    let mut response = match (request.method.as_str(), request.path.as_str()) {
        ("GET" | "HEAD", "/") => {
            let preview_origin = app
                .preview_origin
                .clone()
                .unwrap_or_else(|| format!("http://{}:{}", host_name(host), app.preview_port));
            let bootstrap = object([
                ("session", app.session.clone().into()),
                ("previewPort", app.preview_port.into()),
                ("previewOrigin", app.preview_origin.clone().into()),
            ]);
            let build = crate::build::id();
            let html = INDEX
                .replace("/*__BOOTSTRAP__*/null", &bootstrap.to_string())
                .replace("__BUILD__", build);
            let mut response = Response::new(200, "text/html; charset=utf-8", html.into_bytes());
            response.headers.push(("Content-Security-Policy".into(), format!("default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-src 'self' {preview_origin} http://127.0.0.1:{} http://localhost:{}; connect-src 'self'; object-src 'none'; base-uri 'none'", app.preview_port, app.preview_port)));
            response
                .headers
                .push(("Cache-Control".into(), "no-store".into()));
            response.headers.push(("X-Labs-Build".into(), build.into()));
            response
        }
        ("GET" | "HEAD", "/assets/app.js") => {
            asset("text/javascript; charset=utf-8", APP_JS.as_bytes().to_vec())
        }
        ("GET" | "HEAD", "/assets/icons.js") => {
            asset("text/javascript; charset=utf-8", ICONS.as_bytes().to_vec())
        }
        ("GET" | "HEAD", "/assets/style.css") => {
            asset("text/css; charset=utf-8", STYLE.as_bytes().to_vec())
        }
        ("GET" | "HEAD", "/favicon.svg") => asset("image/svg+xml", FAVICON.as_bytes().to_vec()),
        _ => Response::text(404, "Страница не найдена."),
    };
    if request.method == "HEAD" {
        response.body.clear();
    }
    response.write(&mut stream)
}

/// Вшитые файлы интерфейса не кэшируются: после пересборки браузер всегда
/// получает новую версию, даже если URL не изменился.
fn asset(content_type: &str, body: Vec<u8>) -> Response {
    let mut response = Response::new(200, content_type, body);
    response
        .headers
        .push(("Cache-Control".into(), "no-store, must-revalidate".into()));
    response
        .headers
        .push(("X-Labs-Build".into(), crate::build::id().into()));
    response
}

fn preview_location(app: &App, host: &str, path: &str) -> String {
    app.preview_origin
        .clone()
        .unwrap_or_else(|| format!("http://{}:{}", host_name(host), app.preview_port))
        + path
}

fn route(app: &Arc<App>, request: &Request) -> Result<Json, String> {
    let body = request.json()?;
    let segments: Vec<&str> = request.path.trim_matches('/').split('/').collect();
    let method = request.method.as_str();
    match (method, segments.as_slice()) {
        ("GET", ["api", "state"]) => Ok(app.state()),
        ("POST", ["api", "settings"]) => app.save_settings(&body),
        ("GET", ["api", "repositories"]) => app.repositories(),
        ("GET", ["api", "github", "status"]) => app.github_status(),
        ("GET", ["api", "github", "branches"]) => {
            let repo = request
                .query
                .iter()
                .find(|(key, _)| key == "repo")
                .map(|(_, value)| value.as_str())
                .ok_or("Укажите репозиторий")?;
            app.github_branches(repo)
        }
        ("POST", ["api", "projects"]) => app.add_project(&body),
        ("POST", ["api", "projects", "local"]) => app.add_local(&body, false),
        ("POST", ["api", "sync"]) => app.sync_async(None),
        ("POST", ["api", "visible"]) => app.set_visible(&body),
        ("DELETE", ["api", "projects", id]) => app.remove_project(id),
        ("POST", ["api", "projects", id, "sync"]) => app.sync_async(Some((*id).to_owned())),
        ("GET", ["api", "projects", id, "branches"]) => app.branch_info(
            id,
            request
                .query
                .iter()
                .find(|(k, _)| k == "branch")
                .map(|(_, v)| v.as_str()),
        ),
        ("POST", ["api", "projects", id, "instances"]) => app.create_instance(id, &body),
        ("POST", ["api", "projects", id, "checkout"]) => app.checkout(id, &body),
        ("POST", ["api", "projects", id, "settings"]) => {
            let mut config = app.config.lock().unwrap();
            let project = config
                .projects
                .iter_mut()
                .find(|p| p.id == *id)
                .ok_or("Проект не найден")?;
            project.auto_sync = body.bool("autoSync", project.auto_sync);
            config.save()?;
            Ok(object([("ok", true.into())]))
        }
        ("GET", ["api", "instances", id]) => app.instance_details(id),
        ("DELETE", ["api", "instances", id]) => app.remove_instance(id),
        ("POST", ["api", "instances", id, "start"]) => {
            app.start(id, false)?;
            Ok(object([("ok", true.into())]))
        }
        ("POST", ["api", "instances", id, "stop"]) => {
            app.stop(id, "manual", false)?;
            Ok(object([("ok", true.into())]))
        }
        ("POST", ["api", "instances", id, "restart"]) => {
            let runtime = app.runtime(id);
            if runtime.is_static {
                app.stop(id, "manual", false)?;
                app.start(id, false)?;
            } else if runtime.status.active() {
                app.stop(id, "restart", true)?;
            } else {
                app.start(id, false)?;
            }
            Ok(object([("ok", true.into())]))
        }
        ("POST", ["api", "instances", id, "touch"]) => {
            app.touch(id);
            Ok(object([("ok", true.into())]))
        }
        ("POST", ["api", "instances", id, "reveal"]) => app.reveal(id),
        ("POST", ["api", "instances", id, "settings"]) => {
            let mut config = app.config.lock().unwrap();
            let instance = config
                .instances
                .iter_mut()
                .find(|i| i.id == *id)
                .ok_or("Версия не найдена")?;
            instance.auto_update = body.bool("autoUpdate", instance.auto_update);
            config.save()?;
            Ok(object([("ok", true.into())]))
        }
        _ => Err("API-метод не найден".into()),
    }
}
