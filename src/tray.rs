//! The icon in the notification area of Windows (the "tray").
//!
//! The window is shown and hidden with the Windows calls themselves, because a
//! hidden window may not run the interface code that could do it.

/// The picture of the program as RGBA pixels and its width (it is square).
pub fn icon_rgba() -> Option<(Vec<u8>, u32)> {
    let image = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?;
    let image = image.into_rgba8();
    let size = image.width();
    Some((image.into_raw(), size))
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindowVisible, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    static LOCK: AtomicBool = AtomicBool::new(false);
    static QUIT: AtomicBool = AtomicBool::new(false);

    /// Keeps the icon alive; it is removed when this is dropped.
    pub struct Tray {
        _icon: TrayIcon,
    }

    fn window() -> windows_sys::Win32::Foundation::HWND {
        WINDOW.load(Ordering::Relaxed) as windows_sys::Win32::Foundation::HWND
    }

    pub fn show_window() {
        let hwnd = window();
        if hwnd.is_null() {
            return;
        }
        // SAFETY: the handle is the window of this program.
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }

    pub fn hide_window() {
        let hwnd = window();
        if !hwnd.is_null() {
            // SAFETY: the handle is the window of this program.
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    fn toggle_window() {
        let hwnd = window();
        if hwnd.is_null() {
            return;
        }
        // SAFETY: the handle is the window of this program.
        let shown = unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 };
        if shown {
            hide_window();
        } else {
            show_window();
        }
    }

    /// Puts the icon into the tray. `window` is the handle of the main window.
    pub fn start(
        ctx: &eframe::egui::Context,
        window: isize,
        rgba: Vec<u8>,
        size: u32,
    ) -> Option<Tray> {
        WINDOW.store(window, Ordering::Relaxed);
        let icon = Icon::from_rgba(rgba, size, size).ok()?;
        let menu = Menu::new();
        let show = MenuItem::with_id("show", "Show tabterm", true, None);
        let lock = MenuItem::with_id("lock", "Lock", true, None);
        let quit = MenuItem::with_id("quit", "Quit", true, None);
        menu.append_items(&[&show, &lock, &PredefinedMenuItem::separator(), &quit])
            .ok()?;
        let repaint = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_window();
            }
        }));
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            match event.id.0.as_str() {
                "show" => show_window(),
                "lock" => LOCK.store(true, Ordering::Relaxed),
                "quit" => {
                    // The program asks about running tabs, so it must be seen.
                    show_window();
                    QUIT.store(true, Ordering::Relaxed);
                }
                _ => {}
            }
            repaint.request_repaint();
        })));
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("tabterm")
            .with_icon(icon)
            .build()
            .ok()?;
        Some(Tray { _icon: icon })
    }

    pub fn take_lock() -> bool {
        LOCK.swap(false, Ordering::Relaxed)
    }

    pub fn take_quit() -> bool {
        QUIT.swap(false, Ordering::Relaxed)
    }
}

#[cfg(windows)]
pub use imp::*;

/// Where there is no tray: nothing is shown and nothing is asked.
#[cfg(not(windows))]
#[allow(dead_code)]
mod imp {
    pub struct Tray;

    pub fn start(_: &eframe::egui::Context, _: isize, _: Vec<u8>, _: u32) -> Option<Tray> {
        None
    }
    pub fn show_window() {}
    pub fn hide_window() {}
    pub fn take_lock() -> bool {
        false
    }
    pub fn take_quit() -> bool {
        false
    }
}

#[cfg(not(windows))]
pub use imp::*;
