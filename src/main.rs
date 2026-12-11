#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod config;
mod keys;
mod putty;
mod ssh;
mod terminal;
mod view;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("tabterm")
            .with_app_id("tabterm")
            .with_inner_size([1100.0, 700.0])
            .with_min_inner_size([640.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "tabterm",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
