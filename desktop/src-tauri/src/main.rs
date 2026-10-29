#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Manager, RunEvent};
use tauri_plugin_shell::process::{CommandChild, CommandEvent};
use tauri_plugin_shell::ShellExt;

struct HubChild(Mutex<Option<CommandChild>>);

fn fatal(app: &tauri::AppHandle, message: &str) -> ! {
    if let Some(child) = app.state::<HubChild>().0.lock().unwrap().take() {
        let _ = child.kill();
    }
    show_error(message);
    app.exit(1);
    std::process::exit(1)
}

#[cfg(windows)]
fn show_error(message: &str) {
    use std::os::windows::ffi::OsStrExt;
    let text: Vec<u16> = std::ffi::OsStr::new(message)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let title: Vec<u16> = std::ffi::OsStr::new("Labs Hub")
        .encode_wide()
        .chain(Some(0))
        .collect();
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            owner: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    // SAFETY: both strings are NUL-terminated and live for the whole call.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10);
    }
}

#[cfg(not(windows))]
fn show_error(message: &str) {
    eprintln!("[labs-hub] {message}");
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .manage(HubChild(Mutex::new(None)))
        .setup(|app| {
            // Never attach the window to an older hub that already owns the
            // port. The user asked for this build, not for whatever answers.
            for port in [4780_u16, 4781_u16] {
                let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
                if std::net::TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok() {
                    fatal(
                        app.handle(),
                        &format!(
                            "Порт {port} уже занят. Закройте старый Labs Hub и запустите приложение снова."
                        ),
                    );
                }
            }

            let sidecar = match app.shell().sidecar("labs-hub") {
                Ok(command) => command,
                Err(error) => fatal(app.handle(), &format!("Не найден sidecar labs-hub: {error}")),
            };
            let (mut rx, child) = match sidecar
                .args(["--no-browser", "--port", "4780", "--preview-port", "4781"])
                .spawn()
            {
                Ok(child) => child,
                Err(error) => fatal(app.handle(), &format!("Не удалось запустить labs-hub: {error}")),
            };
            *app.state::<HubChild>().0.lock().unwrap() = Some(child);

            let ready = Arc::new(AtomicBool::new(false));
            let ready_flag = ready.clone();
            let window = app.get_webview_window("main");
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut stdout = String::new();
                while let Some(event) = rx.recv().await {
                    match event {
                        CommandEvent::Stdout(line) => {
                            stdout.push_str(&String::from_utf8_lossy(&line));
                            // The hub prints this banner only after both TCP
                            // listeners and the data-directory lock are owned.
                            if !ready_flag.load(Ordering::SeqCst) && stdout.contains("LABS HUB") {
                                ready_flag.store(true, Ordering::SeqCst);
                                if let Some(window) = &window {
                                    let url = tauri::Url::parse("http://127.0.0.1:4780")
                                        .expect("valid hub URL");
                                    if let Err(error) = window.navigate(url) {
                                        fatal(&handle, &format!("Не удалось открыть интерфейс хаба: {error}"));
                                    }
                                    let _ = window.show();
                                    let _ = window.set_focus();
                                }
                            }
                        }
                        CommandEvent::Stderr(line) => {
                            eprintln!("[labs-hub] {}", String::from_utf8_lossy(&line));
                        }
                        CommandEvent::Error(error) => {
                            fatal(&handle, &format!("Ошибка sidecar labs-hub: {error}"));
                        }
                        CommandEvent::Terminated(_) => {
                            if !ready_flag.load(Ordering::SeqCst) {
                                fatal(
                                    &handle,
                                    "Labs Hub завершился до запуска. Проверьте, что порты 4780/4781 свободны и папка данных не открыта другим хабом.",
                                );
                            }
                        }
                        _ => {}
                    }
                }
            });

            let handle = app.handle().clone();
            std::thread::spawn(move || {
                for _ in 0..150 {
                    if ready.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                fatal(
                    &handle,
                    "Labs Hub не запустился за 15 секунд. Закройте старый хаб и попробуйте снова.",
                );
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build Labs Hub desktop")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                if let Some(child) = app.state::<HubChild>().0.lock().unwrap().take() {
                    let _ = child.kill();
                }
            }
        });
}
