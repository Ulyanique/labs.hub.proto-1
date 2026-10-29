mod app;
mod detect;
mod git;
mod http;
mod json;
mod model;
mod process;
mod proxy;
mod runtime;
mod secure;
mod util;

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static STOP: AtomicBool = AtomicBool::new(false);
#[cfg(unix)]
extern "C" fn stop_signal(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}
#[cfg(windows)]
extern "system" fn console_handler(event: u32) -> i32 {
    if matches!(event, 0 | 1 | 2 | 5 | 6) {
        STOP.store(true, Ordering::SeqCst);
        1
    } else {
        0
    }
}

fn install_signal_handlers() {
    #[cfg(unix)]
    {
        extern "C" {
            fn signal(number: i32, handler: extern "C" fn(i32)) -> usize;
        }
        // SAFETY: the handler only performs an atomic store.
        unsafe {
            signal(2, stop_signal);
            signal(15, stop_signal);
        }
    }
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
        }
        unsafe {
            SetConsoleCtrlHandler(console_handler, 1);
        }
    }
}

fn lock_data(directory: &std::path::Path) -> util::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("hub.lock"))
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }
        if unsafe { flock(file.as_raw_fd(), 6) } != 0 {
            return Err(
                "Эта папка данных уже открыта другим Labs Hub. Закройте второе окно.".into(),
            );
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn LockFile(
                file: *mut std::ffi::c_void,
                offset_low: u32,
                offset_high: u32,
                length_low: u32,
                length_high: u32,
            ) -> i32;
        }
        if unsafe { LockFile(file.as_raw_handle(), 1, 0, 1, 0) } == 0 {
            return Err(
                "Эта папка данных уже открыта другим Labs Hub. Закройте второе окно.".into(),
            );
        }
    }
    Ok(file)
}

fn main() {
    if let Err(error) = run() {
        eprintln!("\nОшибка: {error}\n");
        std::process::exit(1);
    }
}

fn run() -> util::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut port = std::env::var("LABS_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(4780u16);
    let mut host = std::env::var("LABS_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let mut data = util::default_data_dir();
    let mut preview_port = None;
    let mut preview_origin = std::env::var("LABS_PREVIEW_ORIGIN").ok();
    let mut no_browser = false;
    let mut demo = false;
    let mut public_origin = std::env::var("LABS_PUBLIC_ORIGIN").ok();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--port" => {
                port = iter
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--port: укажите порт от 1024 до 65535")?;
            }
            "--host" => {
                host = iter.next().ok_or("--host: укажите адрес")?.clone();
            }
            "--data" => {
                data = PathBuf::from(iter.next().ok_or("--data: укажите папку")?);
            }
            "--preview-port" => {
                preview_port = Some(
                    iter.next()
                        .and_then(|v| v.parse::<u16>().ok())
                        .ok_or("--preview-port: укажите порт")?,
                );
            }
            "--preview-origin" => {
                preview_origin = Some(
                    iter.next()
                        .ok_or("--preview-origin: укажите адрес")?
                        .clone(),
                );
            }
            "--public-origin" => {
                public_origin = Some(iter.next().ok_or("--public-origin: укажите адрес")?.clone());
            }
            "--no-browser" => no_browser = true,
            "--demo" => demo = true,
            "--version" | "-V" => {
                println!("Labs Hub {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" | "-h" => {
                println!("Labs Hub — локальный хаб экспериментов\n\nlabs-hub [--port 4780] [--data PATH] [--no-browser]\n\n  --host ADDRESS        Адрес (по умолчанию 127.0.0.1)\n  --port PORT           Порт (по умолчанию 4780)\n  --data PATH           Папка проектов, ключей и общих зависимостей\n  --preview-port PORT   Изолированный источник превью (по умолчанию порт + 1)\n  --public-origin URL   Разрешённый адрес обратного прокси\n  --no-browser          Не открывать браузер автоматически\n  --demo                Добавить три локальных демо-проекта\n  --version             Показать версию\n\nОстановка: Ctrl+C. Файлы проектов сохраняются.");
                return Ok(());
            }
            _ => {
                return Err(format!(
                    "Неизвестный аргумент {arg}. Справка: labs-hub --help"
                ))
            }
        }
    }
    if !(1024..=65535).contains(&port) {
        return Err("Порт должен быть от 1024 до 65535".into());
    }
    if !["127.0.0.1", "0.0.0.0", "localhost"].contains(&host.as_str()) {
        return Err(
            "Для безопасности используйте --host 127.0.0.1; для контейнера — 0.0.0.0.".into(),
        );
    }
    if public_origin.is_none() && host == "0.0.0.0" {
        if let Ok(sandbox) = std::env::var("E2B_SANDBOX_ID") {
            if !sandbox.is_empty()
                && sandbox
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                public_origin = Some(format!("{port}-{sandbox}.e2b.app"));
            }
        }
    }
    let preview_port = preview_port.unwrap_or(if port < 65535 { port + 1 } else { port - 1 });
    if preview_port == port || !(1024..=65535).contains(&preview_port) {
        return Err("Порт превью должен отличаться от порта хаба".into());
    }
    let preview_listener = TcpListener::bind((host.as_str(), preview_port)).map_err(|e| format!("Не удалось открыть изолированный порт превью {preview_port}: {e}. Укажите --preview-port."))?;
    let listener = TcpListener::bind((host.as_str(), port)).map_err(|e| format!("Не удалось открыть {host}:{port}: {e}. Возможно, хаб уже запущен. Попробуйте --port {}.", port.saturating_add(1)))?;
    let executable = std::env::current_exe().unwrap_or_default();
    let mut examples = std::env::current_dir().unwrap_or_default().join("examples");
    if !examples.exists() {
        for ancestor in executable.ancestors() {
            if ancestor.join("examples").exists() {
                examples = ancestor.join("examples");
                break;
            }
            if ancestor.join("Cargo.toml").exists() {
                examples = ancestor.join("examples");
                break;
            }
        }
    }
    if preview_origin.is_none() && host == "0.0.0.0" {
        if let Ok(sandbox) = std::env::var("E2B_SANDBOX_ID") {
            if !sandbox.is_empty()
                && sandbox
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                preview_origin = Some(format!("https://{preview_port}-{sandbox}.e2b.app"));
            }
        }
    }
    let app = app::App::new(
        data,
        examples,
        port,
        preview_port,
        public_origin,
        preview_origin,
    )?;
    let _data_lock = lock_data(&app.data_dir)?;
    if demo {
        app.seed_demos()?;
    }
    install_signal_handlers();
    println!("\n  LABS HUB  /  {}\n\n  http://127.0.0.1:{port}\n  Данные: {}\n\n  Ctrl+C — остановить хаб и серверы проектов.\n", env!("CARGO_PKG_VERSION"), app.data_dir.display());
    if host == "0.0.0.0" {
        println!("  Сетевой режим: API доступно только с разрешённого Host, по сессионному ключу.");
    }
    if let Some(origin) = &app.public_origin {
        println!("  Public:  {origin}");
    }
    if let Some(origin) = &app.preview_origin {
        println!("  Preview: {origin}\n");
    }
    if !no_browser {
        let url = format!("http://127.0.0.1:{port}");
        #[cfg(windows)]
        let result = std::process::Command::new("explorer.exe").arg(&url).spawn();
        #[cfg(target_os = "macos")]
        let result = std::process::Command::new("open").arg(&url).spawn();
        #[cfg(all(unix, not(target_os = "macos")))]
        let result = std::process::Command::new("xdg-open").arg(&url).spawn();
        if result.is_err() {
            println!("  Откройте адрес выше в браузере вручную.");
        }
    }
    let ticker = app.clone();
    let ticker = std::thread::spawn(move || {
        while !ticker.shutting_down.load(Ordering::Relaxed) {
            if STOP.load(Ordering::SeqCst) {
                ticker.shutting_down.store(true, Ordering::SeqCst);
                break;
            }
            ticker.background_tick();
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    let preview_app = app.clone();
    let preview_server =
        std::thread::spawn(move || http::serve(preview_listener, preview_app, true));
    let result = http::serve(listener, app.clone(), false);
    app.shutting_down.store(true, Ordering::SeqCst);
    let _ = preview_server.join();
    app.shutdown();
    let _ = ticker.join();
    println!("  Хаб остановлен. Файлы проектов сохранены.");
    result.map_err(|e| e.to_string())
}
