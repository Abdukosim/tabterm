#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod askpass;
mod audit;
mod backup;
mod config;
mod connlog;
mod dialogs;
mod fonts;
mod icons;
mod iconset;
mod keybind;
mod keys;
mod keystore;
mod lang;
mod manager;
mod menu;
mod offer;
mod options;
mod panes;
mod plugin;
mod proxy;
mod putty;
mod script;
mod serial;
mod sessionlog;
mod settings;
mod sftp;
mod sftp_view;
mod ssh;
mod sshconfig;
mod tabcolor;
mod terminal;
mod theme;
mod totp;
mod transfer;
mod transfers;
mod tray;
mod update;
mod vault;
mod view;

fn main() -> eframe::Result {
    if std::env::args().nth(1).as_deref() == Some(proxy::HELPER_FLAG) {
        let args: Vec<String> = std::env::args().skip(2).collect();
        std::process::exit(proxy::run_helper(&args));
    }
    if std::env::var_os(offer::ASKPASS_ENV).is_some() {
        let prompt = std::env::args()
            .nth(1)
            .unwrap_or_else(|| "Password:".into());
        // A saved password answers its own prompt without a window.
        if let Some(password) = offer::fetch(&prompt) {
            use std::io::Write;
            let written = writeln!(std::io::stdout(), "{}", password.as_str());
            std::process::exit(i32::from(written.is_err()));
        }
        std::process::exit(askpass::run(prompt));
    }
    // OpenGL needs much less memory than the DirectX 12 / Vulkan path. If it cannot
    // start (a remote desktop, an old driver), the program starts itself again
    // with the other renderer. TABTERM_RENDERER=glow or wgpu chooses by hand.
    let forced = std::env::var("TABTERM_RENDERER").ok();
    let renderer = match forced.as_deref() {
        Some("wgpu") => eframe::Renderer::Wgpu,
        _ => eframe::Renderer::Glow,
    };
    // Less memory: no Vulkan loader on Windows (DX12 is enough), and the small
    // graphics chip where there are two.
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        if std::env::var_os("WGPU_POWER_PREF").is_none() {
            setup.power_preference = eframe::wgpu::PowerPreference::LowPower;
        }
        if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
            setup.instance_descriptor.backends =
                eframe::wgpu::Backends::DX12 | eframe::wgpu::Backends::GL;
        }
    }
    let options = eframe::NativeOptions {
        wgpu_options,
        renderer,
        viewport: {
            let mut viewport = eframe::egui::ViewportBuilder::default()
                .with_transparent(true)
                .with_title("tabterm")
                .with_app_id("tabterm")
                .with_inner_size([1100.0, 700.0])
                .with_min_inner_size([640.0, 400.0]);
            if let Some((rgba, size)) = tray::icon_rgba() {
                viewport = viewport.with_icon(eframe::egui::IconData {
                    rgba,
                    width: size,
                    height: size,
                });
            }
            viewport
        },
        ..Default::default()
    };
    let result = eframe::run_native(
        "tabterm",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    );
    if result.is_err()
        && forced.is_none()
        && let Ok(exe) = std::env::current_exe()
    {
        eprintln!("OpenGL did not start; trying the other renderer");
        let status = std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .env("TABTERM_RENDERER", "wgpu")
            .status();
        if status.is_ok_and(|s| s.success()) {
            return Ok(());
        }
    }
    result
}
