#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod git;
mod github;
mod logic;
mod msg;
mod preview;
mod project;
mod runner;
mod self_update;
mod static_server;
mod tray;
mod util;

fn main() -> eframe::Result<()> {
    // Minimal CLI (normally the app is fully mouse-driven; these flags exist
    // for CI/smoke checks only):
    //   --version                   print version and exit
    //   --screenshot <path>         render, save a PNG of the window and exit
    //   --frames <N>                frames to render before the shot (90)
    //   --size <WxH>                window size for the shot (1320x860)
    let mut shot: Option<std::path::PathBuf> = None;
    let mut shot_frames: u32 = 90;
    let mut size = [1320.0f32, 860.0f32];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--version" => {
                println!("Labs Hub {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--screenshot" => shot = args.next().map(std::path::PathBuf::from),
            "--frames" => {
                if let Some(v) = args.next() {
                    shot_frames = v.parse().unwrap_or(90);
                }
            }
            "--size" => {
                if let Some(v) = args.next() {
                    let mut it = v.split('x');
                    if let (Some(w), Some(h)) = (it.next(), it.next()) {
                        size = [w.parse().unwrap_or(size[0]), h.parse().unwrap_or(size[1])];
                    }
                }
            }
            _ => {}
        }
    }

    // Restore the window size/position from the previous session
    // (CI screenshot mode keeps its deterministic CLI size instead).
    let startup_cfg = if shot.is_none() {
        Some(config::Config::load())
    } else {
        None
    };
    let saved_geom = startup_cfg.as_ref().and_then(|c| c.window);
    let mut viewport = egui::ViewportBuilder::default().with_min_inner_size([620.0, 440.0]);
    viewport = match saved_geom {
        Some(g) => {
            let v = viewport
                .with_inner_size([g.w.clamp(760.0, 7680.0), g.h.clamp(520.0, 4320.0)])
                .with_maximized(g.maximized);
            // Skip a position that looks off-screen (unplugged monitor).
            if (-100.0..8000.0).contains(&g.x) && (-100.0..8000.0).contains(&g.y) {
                v.with_position([g.x, g.y])
            } else {
                v
            }
        }
        None => viewport.with_inner_size(size),
    };
    // If the window was closed to the tray last run, restore straight into
    // the tray (create the window hidden — no flash) so a self-update
    // restart keeps the app out of the way exactly where the user left it.
    if startup_cfg.as_ref().map(|c| c.in_tray).unwrap_or(false) {
        viewport = viewport.with_visible(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Labs Hub",
        options,
        Box::new(move |cc| {
            let mut a = app::App::new(cc);
            if let Some(p) = shot {
                a.arm_screenshot(p, shot_frames);
            }
            Ok(Box::new(a))
        }),
    )
}
