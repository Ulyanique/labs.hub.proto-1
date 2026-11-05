//! System tray icon + OS notifications (best-effort platform glue).
//!
//! Everything tray-related is isolated in this module: if the
//! platform has no tray (headless, some Linux setups), creation
//! simply fails and the app runs without it.

use std::sync::mpsc::{channel, Receiver};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// What the user asked for via the tray icon/menu.
pub(crate) enum TrayCmd {
    Show,
    StopAll,
    /// Push the diagnostics report (hub log + journal) to the branch.
    SendLog,
    Quit,
}

pub(crate) struct Tray {
    tray: TrayIcon,
    pub(crate) rx: Receiver<TrayCmd>,
}

impl Tray {
    /// Create the tray icon; menu/click events wake the UI via ctx.
    /// None when the platform has no tray — the app just runs without.
    pub(crate) fn new(ctx: egui::Context) -> Option<Self> {
        let (tx, rx) = channel::<TrayCmd>();
        let menu = Menu::new();
        let show_item = MenuItem::new("Показать Labs Hub", true, None);
        let stop_item = MenuItem::new("Остановить все серверы", true, None);
        let sendlog_item = MenuItem::new("Отправить диагностику", true, None);
        let quit_item = MenuItem::new("Выйти", true, None);
        let (show_id, stop_id, sendlog_id, quit_id) = (
            show_item.id().clone(),
            stop_item.id().clone(),
            sendlog_item.id().clone(),
            quit_item.id().clone(),
        );
        menu.append(&show_item).ok()?;
        menu.append(&stop_item).ok()?;
        menu.append(&sendlog_item).ok()?;
        menu.append(&quit_item).ok()?;
        let tx_menu = tx.clone();
        let ctx_menu = ctx.clone();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let cmd = if e.id == show_id {
                TrayCmd::Show
            } else if e.id == stop_id {
                TrayCmd::StopAll
            } else if e.id == sendlog_id {
                TrayCmd::SendLog
            } else if e.id == quit_id {
                TrayCmd::Quit
            } else {
                return;
            };
            if tx_menu.send(cmd).is_ok() {
                ctx_menu.request_repaint();
            }
        }));
        let tx_click = tx;
        let ctx_click = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e| {
            if matches!(
                e,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) && tx_click.send(TrayCmd::Show).is_ok()
            {
                ctx_click.request_repaint();
            }
        }));
        // Liveness heartbeat: while the window is minimized in the tray,
        // wake the render loop every couple of seconds so it never fully
        // stalls — queued tray commands and background messages keep getting
        // processed (one cheap repaint request per 2 s).
        let ctx_heart = ctx.clone();
        std::thread::Builder::new()
            .name("labshub-tray-heartbeat".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                ctx_heart.request_repaint();
            })
            .ok();
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Labs Hub")
            .with_icon(make_icon())
            .build()
            .ok()?;
        Some(Self { tray, rx })
    }

    /// Update the tooltip with the running-server count.
    pub(crate) fn set_count(&self, n: usize) {
        let text = if n == 0 {
            "Labs Hub".to_string()
        } else {
            format!("Labs Hub — запущено серверов: {n}")
        };
        let _ = self.tray.set_tooltip(Some(text));
    }
}

/// Tiny generated icon: blue square with a dark border (strict
/// dark-minimal, like the rest of the UI).
fn make_icon() -> tray_icon::Icon {
    let (w, h) = (32u32, 32u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let border = x < 2 || y < 2 || x >= w - 2 || y >= h - 2;
            let (r, g, b) = if border { (13, 13, 15) } else { (88, 166, 255) };
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = 255;
        }
    }
    tray_icon::Icon::from_rgba(rgba, w, h).expect("static 32x32 icon")
}

/// Fire-and-forget OS notification (own thread: showing a toast
/// must never stall the UI; failures are silently dropped).
pub(crate) fn os_notify(title: &str, body: &str) {
    let title = title.to_string();
    let body = body.to_string();
    std::thread::spawn(move || {
        let _ = notify_rust::Notification::new()
            .summary(&title)
            .body(&body)
            .appname("Labs Hub")
            .show();
    });
}
