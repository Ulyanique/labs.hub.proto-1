#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod git;
mod github;
mod msg;
mod preview;
mod project;
mod runner;
mod static_server;
mod util;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1320.0, 860.0])
            .with_min_inner_size([760.0, 520.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Labs Hub",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
