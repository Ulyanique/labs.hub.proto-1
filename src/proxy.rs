use crate::http::{header, read_headers, Request, Response};
use crate::util::{canonical_inside, relative_path, url_decode};
use std::fs;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

const PREVIEW_CSP: &str = "sandbox allow-scripts allow-same-origin allow-forms allow-modals allow-popups allow-downloads allow-popups-to-escape-sandbox";
const HOP_HEADERS: &[&str] = &[
    "connection",
    "transfer-encoding",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "upgrade",
];

pub fn static_response(root: &Path, raw_path: &str, base: Option<&str>) -> Response {
    let result = (|| -> Result<Response, String> {
        let decoded = url_decode(raw_path)?;
        if decoded.contains('\0') || decoded.contains('\\') {
            return Err("Некорректный путь".into());
        }
        let relative = decoded.trim_start_matches('/');
        let relative = if relative.is_empty() {
            "index.html"
        } else {
            relative
        };
        let safe = relative_path(relative)?;
        let mut file = root.join(&safe);
        if file.is_dir() {
            file = file.join("index.html");
        }
        if !file.is_file() && file.extension().is_none() {
            file = root.join("index.html");
        }
        if !file.is_file() {
            return Err("Файл не найден".into());
        }
        let file = canonical_inside(root, &file)?;
        if fs::metadata(&file).map_err(|e| e.to_string())?.len() > 64 * 1024 * 1024 {
            return Err("Файл больше 64 МБ".into());
        }
        let bytes = fs::read(&file).map_err(|e| e.to_string())?;
        let mime = mime_type(&file);
        let bytes = if let Some(base) = base {
            if mime.starts_with("text/html") {
                rewrite_html(&String::from_utf8_lossy(&bytes), base).into_bytes()
            } else if mime.starts_with("text/css") {
                rewrite_css(&String::from_utf8_lossy(&bytes), base).into_bytes()
            } else {
                bytes
            }
        } else {
            bytes
        };
        let mut response = Response::new(200, mime, bytes);
        response.cross_origin = true;
        response
            .headers
            .push(("Content-Security-Policy".into(), PREVIEW_CSP.into()));
        Ok(response)
    })();
    result.unwrap_or_else(|error| Response::text(404, &error))
}

pub fn mime_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "txt" | "md" => "text/plain; charset=utf-8",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

pub fn proxy(
    mut client: TcpStream,
    request: Request,
    port: u16,
    instance_id: &str,
) -> io::Result<()> {
    let mut upstream = match TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_secs(5),
    ) {
        Ok(stream) => stream,
        Err(error) => {
            return Response::text(
                502,
                &format!("Сервер проекта недоступен: {error}. Попробуйте перезапустить проект."),
            )
            .write(&mut client);
        }
    };
    upstream.set_read_timeout(Some(Duration::from_secs(30)))?;
    upstream.set_write_timeout(Some(Duration::from_secs(30)))?;
    let prefix = format!("/preview/{instance_id}");
    let path = request.raw_path.strip_prefix(&prefix).unwrap_or("/");
    let path = if path.is_empty() { "/" } else { path };
    let path = if request.raw_query.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{}", request.raw_query)
    };
    let upgrade =
        header(&request.headers, "upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let mut head = format!("{} {path} HTTP/1.1\r\n", request.method);
    let mut host_written = false;
    for (key, value) in &request.headers {
        let key_lower = key.to_ascii_lowercase();
        if key_lower == "host" {
            host_written = true;
            head.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
            continue;
        }
        if key_lower == "connection"
            || key_lower == "accept-encoding"
            || key_lower.starts_with("proxy-")
            || key_lower == "te"
            || key_lower == "trailer"
            || key_lower.starts_with("x-forwarded-")
            || key_lower == "x-real-ip"
        {
            continue;
        }
        if !upgrade && key_lower == "upgrade" {
            continue;
        }
        if upgrade && key.eq_ignore_ascii_case("origin") {
            head.push_str(&format!("Origin: http://127.0.0.1:{port}\r\n"));
            continue;
        }
        head.push_str(&format!("{key}: {value}\r\n"));
    }
    if !host_written {
        head.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    head.push_str("Accept-Encoding: identity\r\n");
    head.push_str(if upgrade {
        "Connection: upgrade\r\n\r\n"
    } else {
        "Connection: close\r\n\r\n"
    });
    upstream.write_all(head.as_bytes())?;
    upstream.write_all(&request.body)?;
    let (status, original) = match read_headers(&mut upstream, 128 * 1024) {
        Ok(Some(value)) => value,
        _ => {
            return Response::text(502, "Проект не вернул корректный HTTP-ответ.")
                .write(&mut client);
        }
    };
    if status == 101 && upgrade {
        upstream.set_read_timeout(None)?;
        client.set_read_timeout(None)?;
        let mut text = "HTTP/1.1 101 Switching Protocols\r\n".to_string();
        for (key, value) in &original {
            text.push_str(&format!("{key}: {value}\r\n"));
        }
        text.push_str("\r\n");
        client.write_all(text.as_bytes())?;
        let mut reader = client.try_clone()?;
        let mut writer = upstream.try_clone()?;
        let reverse = std::thread::spawn(move || {
            let _ = io::copy(&mut upstream, &mut client);
            let _ = client.shutdown(std::net::Shutdown::Both);
        });
        let _ = io::copy(&mut reader, &mut writer);
        let _ = writer.shutdown(std::net::Shutdown::Both);
        let _ = reverse.join();
        return Ok(());
    }
    upstream.set_read_timeout(None)?;
    let base = format!("{prefix}/");
    let chunked = header(&original, "transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let content_type = header(&original, "content-type")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let encoding = header(&original, "content-encoding").unwrap_or("identity");
    let rewrite = (content_type.starts_with("text/html") || content_type.starts_with("text/css"))
        && (encoding == "identity" || encoding.is_empty())
        && request.method != "HEAD"
        && status != 204
        && status != 304;
    let mut headers: Vec<(String, String)> = original
        .iter()
        .filter(|(key, _)| {
            let key = key.to_ascii_lowercase();
            !HOP_HEADERS.contains(&key.as_str())
                && !matches!(
                    key.as_str(),
                    "x-frame-options"
                        | "content-security-policy"
                        | "content-length"
                        | "location"
                        | "set-cookie"
                        | "refresh"
                )
        })
        .cloned()
        .collect();
    for (key, value) in &original {
        if key.eq_ignore_ascii_case("location") {
            headers.push((key.clone(), rewrite_root_url(value, &base)));
        }
        if key.eq_ignore_ascii_case("refresh") {
            headers.push((key.clone(), value.replace("url=/", &format!("url={base}"))));
        }
        if key.eq_ignore_ascii_case("set-cookie") {
            headers.push((key.clone(), rewrite_cookie_path(value, &base)));
        }
    }
    let mut rewritten = None;
    if rewrite {
        let mut body = Vec::new();
        Read::by_ref(&mut upstream)
            .take(32 * 1024 * 1024 + 1)
            .read_to_end(&mut body)?;
        if body.len() > 32 * 1024 * 1024 {
            return Response::text(502, "HTML/CSS-ответ проекта слишком большой.")
                .write(&mut client);
        }
        if chunked {
            body = decode_chunked(&body).map_err(io::Error::other)?;
        }
        let text = String::from_utf8_lossy(&body);
        let text = if content_type.starts_with("text/html") {
            rewrite_html(&text, &base)
        } else {
            rewrite_css(&text, &base)
        };
        headers.push(("Content-Length".into(), text.len().to_string()));
        rewritten = Some(text.into_bytes());
    } else if chunked && request.method != "HEAD" && status != 204 && status != 304 {
        headers.push(("Transfer-Encoding".into(), "chunked".into()));
    } else if let Some(length) = header(&original, "content-length") {
        if length.bytes().all(|b| b.is_ascii_digit()) {
            headers.push(("Content-Length".into(), length.to_owned()));
        }
    }
    let mut response_head = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (key, value) in &headers {
        response_head.push_str(&format!("{key}: {value}\r\n"));
    }
    response_head.push_str(&format!("Content-Security-Policy: {PREVIEW_CSP}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n"));
    client.write_all(response_head.as_bytes())?;
    if let Some(body) = rewritten {
        client.write_all(&body)?;
    } else if request.method != "HEAD" && status != 204 && status != 304 {
        io::copy(&mut upstream, &mut client)?;
    }
    client.flush()
}

pub fn rewrite_root_url(value: &str, base: &str) -> String {
    if value.starts_with('/') && !value.starts_with("//") && !value.starts_with(base) {
        format!("{}{}", base.trim_end_matches('/'), value)
    } else {
        value.to_owned()
    }
}

fn rewrite_cookie_path(cookie: &str, base: &str) -> String {
    let lower = cookie.to_ascii_lowercase();
    if let Some(start) = lower.find("path=/") {
        let at = start + 5;
        let rest = &cookie[at + 1..];
        if !rest.starts_with('/') && !cookie[at..].starts_with(base) {
            return format!("{}{}{}", &cookie[..at], base, rest);
        }
    }
    cookie.to_owned()
}

/// Rewrite root-relative HTML attributes without touching JavaScript or text.
fn rewrite_srcset(value: &str, base: &str) -> String {
    let prefix = base.trim_end_matches('/');
    value
        .split(',')
        .map(|candidate| {
            let candidate = candidate.trim();
            if !candidate.starts_with('/')
                || candidate.starts_with("//")
                || candidate.starts_with(base)
            {
                return candidate.to_owned();
            }
            match candidate.find(char::is_whitespace) {
                Some(at) => format!("{prefix}{}{}", &candidate[..at], &candidate[at..]),
                None => format!("{prefix}{candidate}"),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn rewrite_html(html: &str, base: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let insertion = lower
        .find("<head")
        .and_then(|start| lower[start..].find('>').map(|end| start + end + 1))
        .unwrap_or(0);
    let mut out = String::with_capacity(html.len() + 128);
    out.push_str(&html[..insertion]);
    out.push_str(&format!("<base href=\"{base}\">"));
    out.push_str(&html[insertion..]);
    let html = out;
    let lower = html.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut quote = 0u8;
    let mut skip_until = 0;
    for (index, character) in html.char_indices() {
        if index < skip_until {
            continue;
        }
        let byte = bytes[index];
        let mut injected = false;
        if in_tag && quote != 0 {
            if byte == quote {
                quote = 0;
            }
        } else if in_tag && matches!(byte, b'"' | b'\'') {
            quote = byte;
        } else if byte == b'<' {
            in_tag = true;
        } else if byte == b'>' {
            in_tag = false;
        } else if in_tag && byte.is_ascii_whitespace() {
            let start = index + 1;
            if lower[start..].starts_with("srcset=") {
                let mut at = start + "srcset=".len();
                while bytes.get(at).is_some_and(|b| b.is_ascii_whitespace()) {
                    at += 1;
                }
                let delimiter = bytes.get(at).copied().unwrap_or(b'>');
                let quoted = matches!(delimiter, b'"' | b'\'');
                if quoted {
                    at += 1;
                }
                let mut end = at;
                if quoted {
                    while end < bytes.len() && bytes[end] != delimiter {
                        end += 1;
                    }
                } else {
                    while end < bytes.len()
                        && !bytes[end].is_ascii_whitespace()
                        && bytes[end] != b'>'
                    {
                        end += 1;
                    }
                }
                out.push(character);
                out.push_str(&html[index + 1..at]);
                out.push_str(&rewrite_srcset(&html[at..end], base));
                skip_until = end;
                if quoted {
                    quote = delimiter;
                }
                injected = true;
            }
            for attr in ["src=", "href=", "action=", "poster=", "data="] {
                if injected || !lower[start..].starts_with(attr) {
                    continue;
                }
                let mut at = start + attr.len();
                while bytes.get(at).is_some_and(|b| b.is_ascii_whitespace()) {
                    at += 1;
                }
                let delimiter = bytes.get(at).copied().unwrap_or(b'>');
                if matches!(delimiter, b'"' | b'\'') {
                    at += 1;
                }
                if bytes.get(at) == Some(&b'/')
                    && bytes.get(at + 1) != Some(&b'/')
                    && !lower[at..].starts_with(base)
                {
                    out.push(character);
                    out.push_str(&html[index + 1..at]);
                    out.push_str(base.trim_end_matches('/'));
                    skip_until = at;
                    if matches!(delimiter, b'"' | b'\'') {
                        quote = delimiter;
                    }
                    injected = true;
                }
                break;
            }
        }
        if !injected {
            out.push(character);
        }
    }
    out
}

pub fn rewrite_css(css: &str, base: &str) -> String {
    let lower = css.to_ascii_lowercase();
    let mut out = String::new();
    let mut copied = 0;
    let mut at = 0;
    while let Some(found) = lower[at..].find("url(") {
        let start = at + found + 4;
        let mut value = start;
        while lower
            .as_bytes()
            .get(value)
            .is_some_and(|b| b.is_ascii_whitespace())
        {
            value += 1;
        }
        if matches!(lower.as_bytes().get(value), Some(b'"' | b'\'')) {
            value += 1;
        }
        if lower.as_bytes().get(value) == Some(&b'/')
            && lower.as_bytes().get(value + 1) != Some(&b'/')
            && !lower[value..].starts_with(base)
        {
            out.push_str(&css[copied..value]);
            out.push_str(base.trim_end_matches('/'));
            copied = value;
        }
        at = start;
    }
    out.push_str(&css[copied..]);
    out
}

pub fn decode_chunked(input: &[u8]) -> Result<Vec<u8>, String> {
    let mut position = 0;
    let mut result = Vec::new();
    for _ in 0..100_000 {
        let end = input
            .get(position..)
            .and_then(|bytes| bytes.windows(2).position(|w| w == b"\r\n"))
            .ok_or("Незавершённый chunked-ответ")?
            + position;
        let line =
            std::str::from_utf8(&input[position..end]).map_err(|_| "Некорректный размер блока")?;
        let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| "Некорректный размер блока")?;
        position = end + 2;
        if size == 0 {
            return Ok(result);
        }
        if size > 32 * 1024 * 1024
            || result.len() + size > 32 * 1024 * 1024
            || position
                .checked_add(size + 2)
                .is_none_or(|end| end > input.len())
        {
            return Err("Слишком большой или неполный chunked-ответ".into());
        }
        result.extend_from_slice(&input[position..position + size]);
        if &input[position + size..position + size + 2] != b"\r\n" {
            return Err("Некорректный конец блока".into());
        }
        position += size + 2;
    }
    Err("Слишком много блоков".into())
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Response",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chunked_decode() {
        assert_eq!(
            decode_chunked(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n").unwrap(),
            b"hello world"
        );
        assert!(decode_chunked(b"ff\r\nshort\r\n0\r\n\r\n").is_err());
    }
    #[test]
    fn html_root_paths() {
        let result = rewrite_html(
            r#"<html><head><script src="/src/main.js"></script><link rel="stylesheet" href="/style.css"><a href="https://x.test/a">x</a><img src="//cdn/x"></head><script>const s = 'href="/leave-alone"';</script></html>"#,
            "/preview/a/",
        );
        assert!(
            result.contains("src=\"/preview/a/src/main.js\""),
            "{result}"
        );
        assert!(result.contains("href=\"/preview/a/style.css\""), "{result}");
        assert!(result.contains("href=\"https://x.test/a\""));
        assert!(result.contains("src=\"//cdn/x\""));
        assert!(result.contains(r#"href="/leave-alone""#));
        assert_eq!(
            rewrite_root_url("/api/x", "/preview/a/"),
            "/preview/a/api/x"
        );
        assert_eq!(
            rewrite_root_url("/preview/a/api/x", "/preview/a/"),
            "/preview/a/api/x"
        );
        assert_eq!(
            rewrite_css("body{background:url('/img/a.png')}", "/preview/a/"),
            "body{background:url('/preview/a/img/a.png')}"
        );
        assert_eq!(
            rewrite_cookie_path("a=b; Path=/; HttpOnly", "/preview/a/"),
            "a=b; Path=/preview/a/; HttpOnly"
        );
    }
}

#[cfg(test)]
mod srcset_tests {
    use super::*;
    #[test]
    fn rewrites_all_srcset_candidates() {
        let html = r#"<img srcset="/a.png 1x, /b.png 2x" src="/c.png">"#;
        let out = rewrite_html(html, "/preview/id/");
        assert!(out.contains("/preview/id/a.png 1x"));
        assert!(out.contains("/preview/id/b.png 2x"));
        assert!(out.contains("src=\"/preview/id/c.png\""));
    }
}
