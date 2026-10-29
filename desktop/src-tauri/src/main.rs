#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Mutex;
use std::time::Duration;
use tauri::{Manager, RunEvent};
use tauri_plugin_shell::process::{CommandChild, CommandEvent};
use tauri_plugin_shell::ShellExt;

struct HubChild(Mutex<Option<CommandChild>>);

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .manage(HubChild(Mutex::new(None)))
        .setup(|app| {
            let sidecar = app.shell().sidecar("labs-hub")?.args([
                "--no-browser",
                "--port",
                "4780",
                "--preview-port",
                "4781",
            ]);
            let (mut rx, child) = sidecar.spawn()?;
            *app.state::<HubChild>().0.lock().unwrap() = Some(child);
            tauri::async_runtime::spawn(async move {
                while let Some(event) = rx.recv().await {
                    if let CommandEvent::Stderr(line) = event {
                        eprintln!("[labs-hub] {}", String::from_utf8_lossy(&line));
                    }
                }
            });

            if let Some(window) = app.get_webview_window("main") {
                std::thread::spawn(move || {
                    for _ in 0..150 {
                        if std::net::TcpStream::connect("127.0.0.1:4780").is_ok() {
                            let _ = window.show();
                            let _ = window.set_focus();
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    let _ = window.show();
                });
            }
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
