#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod askpass;
mod config;
mod dialogs;
mod fonts;
mod keys;
mod manager;
mod putty;
mod settings;
mod sftp;
mod sftp_view;
mod ssh;
mod terminal;
mod theme;
mod transfer;
mod vault;
mod view;

fn main() -> eframe::Result {
    if std::env::var_os(transfer::ASKPASS_ENV).is_some() {
        let prompt = std::env::args()
            .nth(1)
            .unwrap_or_else(|| "Password:".into());
        std::process::exit(askpass::run(prompt));
    }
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
