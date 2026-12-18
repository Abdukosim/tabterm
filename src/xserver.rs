//! The X server on this computer, for sessions that forward X11.
//!
//! Linux has one already (the desktop's, or Xwayland), so nothing is started
//! there. On Windows tabterm looks for VcXsrv: first one shipped beside
//! `tabterm.exe` in the `xserver` folder, then an installed one. It is started
//! only when asked: the X server button at the top right, Options > X11 (at
//! start, or with an X11 session). A server that already listens on the
//! display, whoever started it (X410, Xming, an earlier VcXsrv), is used as it is.

use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// How the windows of remote programs are shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Each remote window is a window of its own on the Windows desktop.
    #[default]
    Multiwindow,
    /// All of them inside one container window.
    Windowed,
    /// One container window that fills the screen.
    Fullscreen,
    /// Like windowed, but without the container's background.
    Rootless,
}

impl Mode {
    pub const ALL: [Self; 4] = [
        Self::Multiwindow,
        Self::Windowed,
        Self::Fullscreen,
        Self::Rootless,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Multiwindow => "Multiwindow: each program in its own window",
            Self::Windowed => "Windowed: all programs in one window",
            Self::Fullscreen => "Fullscreen: one window over the whole screen",
            Self::Rootless => "Rootless: one see-through window",
        }
    }

    fn flag(self) -> Option<&'static str> {
        match self {
            Self::Multiwindow => Some("-multiwindow"),
            Self::Windowed => None,
            Self::Fullscreen => Some("-fullscreen"),
            Self::Rootless => Some("-rootless"),
        }
    }
}

/// The settings of the X server (Options will show them on an X11 page).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct XSettings {
    /// Start the X server when tabterm starts.
    pub autostart: bool,
    /// Start it when a session that forwards X11 opens and none is running.
    pub start_with_session: bool,
    /// Path of `vcxsrv.exe` (or another X server); empty: look for one.
    pub server_path: String,
    /// The display number: the server listens on TCP port 6000 + this.
    pub display: u8,
    pub mode: Mode,
    /// Share the clipboard between remote programs and Windows.
    pub clipboard: bool,
    /// OpenGL through the graphics card (`-wgl`); off: software only.
    pub opengl: bool,
    /// Dots per inch given to remote programs; 0: what Windows says.
    pub dpi: u16,
    /// Let other computers draw on this screen without a check (`-ac`).
    /// Off, only programs coming through tabterm's own SSH sessions can.
    pub remote_access: bool,
    /// More arguments for the server, separated by spaces.
    pub extra_args: String,
}

impl Default for XSettings {
    fn default() -> Self {
        Self {
            autostart: false,
            start_with_session: false,
            server_path: String::new(),
            display: 0,
            mode: Mode::Multiwindow,
            clipboard: true,
            opengl: true,
            dpi: 0,
            remote_access: false,
            extra_args: String::new(),
        }
    }
}

/// The value of `DISPLAY` that `ssh` connects remote programs to. An IPv4
/// address, not `localhost`, which Windows may turn into `::1` where the
/// server does not listen.
pub fn display_var(settings: &XSettings) -> String {
    format!("127.0.0.1:{}.0", settings.display)
}

/// The command line of the server, without the program.
pub fn args(settings: &XSettings) -> Vec<String> {
    let mut args = vec![format!(":{}", settings.display)];
    args.extend(settings.mode.flag().map(str::to_string));
    args.push(
        if settings.clipboard {
            "-clipboard"
        } else {
            "-noclipboard"
        }
        .into(),
    );
    args.push(if settings.opengl { "-wgl" } else { "-nowgl" }.into());
    if settings.dpi > 0 {
        args.extend(["-dpi".into(), settings.dpi.to_string()]);
    }
    if settings.remote_access {
        args.push("-ac".into());
    }
    args.extend(settings.extra_args.split_whitespace().map(str::to_string));
    args
}

/// Whether an X server listens on the display already.
pub fn listening(display: u8) -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], 6000 + u16::from(display)));
    TcpStream::connect_timeout(&address, Duration::from_millis(250)).is_ok()
}

/// Whether an X server is there, as the watcher last saw it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Running {
    Stopped,
    /// The one tabterm started.
    Ours,
    /// One started by someone else (X410, Xming, VcXsrv by hand).
    Other,
}

static STATE: AtomicU8 = AtomicU8::new(0);
static WATCHED: AtomicU8 = AtomicU8::new(0);

fn set_state(state: Running) {
    STATE.store(state as u8, Ordering::Relaxed);
}

/// What the watcher saw last (Windows only; elsewhere always `Stopped`).
pub fn state() -> Running {
    match STATE.load(Ordering::Relaxed) {
        1 => Running::Ours,
        2 => Running::Other,
        _ => Running::Stopped,
    }
}

fn look() -> Running {
    if ours_running() {
        Running::Ours
    } else if listening(WATCHED.load(Ordering::Relaxed)) {
        Running::Other
    } else {
        Running::Stopped
    }
}

/// Looks every two seconds whether an X server runs, in the background, so
/// that the window never waits for it, and repaints when that changes.
pub fn watch(display: u8, ctx: egui::Context) {
    WATCHED.store(display, Ordering::Relaxed);
    if !cfg!(windows) {
        return;
    }
    std::thread::spawn(move || {
        loop {
            let now = look();
            if now != state() {
                set_state(now);
                ctx.request_repaint();
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

/// The display the watcher looks at, when the settings change.
pub fn set_watched(display: u8) {
    WATCHED.store(display, Ordering::Relaxed);
}

/// Places where VcXsrv (or Xming, which takes the same arguments) is found.
fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        out.push(dir.join("xserver").join("vcxsrv.exe"));
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Some(dir) = std::env::var_os(var) {
            let dir = PathBuf::from(dir);
            out.push(dir.join("VcXsrv").join("vcxsrv.exe"));
            out.push(dir.join("Xming").join("Xming.exe"));
        }
    }
    if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
        out.push(
            PathBuf::from(dir)
                .join("Programs")
                .join("VcXsrv")
                .join("vcxsrv.exe"),
        );
    }
    out
}

/// The X server program to start, if there is one.
pub fn find(settings: &XSettings) -> Option<PathBuf> {
    let chosen = settings.server_path.trim();
    if !chosen.is_empty() {
        return Some(PathBuf::from(chosen)).filter(|p| p.is_file());
    }
    candidates().into_iter().find(|p| p.is_file())
}

/// The server tabterm started, so that it is stopped when tabterm ends.
struct Started {
    child: Child,
    display: u8,
}

static STARTED: Mutex<Option<Started>> = Mutex::new(None);

fn started() -> MutexGuard<'static, Option<Started>> {
    STARTED.lock().unwrap_or_else(|e| e.into_inner())
}

/// What `ensure` found or did, for the connection log.
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    /// Not Windows: the desktop's own X server is used.
    System,
    /// Some X server listens on the display already.
    Running,
    /// tabterm started this program.
    Started(PathBuf),
}

/// Whether tabterm's own server is running (it may have been closed by hand).
pub fn ours_running() -> bool {
    let mut guard = started();
    match guard.as_mut() {
        Some(s) => match s.child.try_wait() {
            Ok(None) => true,
            _ => {
                *guard = None;
                false
            }
        },
        None => false,
    }
}

/// Starts the X server unless one is there already.
pub fn ensure(settings: &XSettings) -> Result<Status> {
    if !cfg!(windows) {
        return Ok(Status::System);
    }
    if listening(settings.display) {
        return Ok(Status::Running);
    }
    if ours_running() {
        // Started a moment ago and not listening yet.
        return Ok(Status::Running);
    }
    let Some(program) = find(settings) else {
        if settings.server_path.trim().is_empty() {
            bail!(
                "no X server was found. Install VcXsrv (https://github.com/marchaesen/vcxsrv) \
                 or set its path under Options > X11"
            );
        }
        bail!(
            "the X server {} does not exist",
            settings.server_path.trim()
        );
    };
    let mut command = std::process::Command::new(&program);
    command.args(args(settings));
    if let Some(dir) = program.parent() {
        // VcXsrv finds its fonts and keyboard files beside itself.
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window; the server shows its own tray icon.
        command.creation_flags(0x0800_0000);
    }
    let child = command
        .spawn()
        .map_err(|e| anyhow::anyhow!("cannot start {}: {e}", program.display()))?;
    *started() = Some(Started {
        child,
        display: settings.display,
    });
    set_state(Running::Ours);
    crate::audit::log("x server started", &program.display().to_string());
    Ok(Status::Started(program))
}

/// Stops the server tabterm started; a server started by someone else stays.
pub fn stop() {
    if let Some(mut s) = started().take() {
        let _ = s.child.kill();
        let _ = s.child.wait();
        set_state(if listening(s.display) {
            Running::Other
        } else {
            Running::Stopped
        });
        crate::audit::log("x server stopped", &format!(":{}", s.display));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_arguments() {
        let s = XSettings::default();
        assert_eq!(args(&s), [":0", "-multiwindow", "-clipboard", "-wgl"]);
        assert_eq!(display_var(&s), "127.0.0.1:0.0");
    }

    #[test]
    fn chosen_arguments() {
        let s = XSettings {
            display: 2,
            mode: Mode::Windowed,
            clipboard: false,
            opengl: false,
            dpi: 120,
            remote_access: true,
            extra_args: " -nodecoration  -logverbose 3 ".into(),
            ..Default::default()
        };
        assert_eq!(
            args(&s),
            [
                ":2",
                "-noclipboard",
                "-nowgl",
                "-dpi",
                "120",
                "-ac",
                "-nodecoration",
                "-logverbose",
                "3"
            ]
        );
        assert_eq!(display_var(&s), "127.0.0.1:2.0");
    }

    #[test]
    fn old_settings_files_load() {
        let s: XSettings = serde_json::from_str(r#"{"mode":"fullscreen"}"#).unwrap();
        assert_eq!(s.mode, Mode::Fullscreen);
        assert!(s.clipboard && !s.remote_access);
    }

    #[cfg(not(windows))]
    #[test]
    fn nothing_is_started_outside_windows() {
        assert_eq!(ensure(&XSettings::default()).unwrap(), Status::System);
    }

    #[test]
    fn a_missing_chosen_server_is_not_found() {
        let s = XSettings {
            server_path: "/no/such/vcxsrv.exe".into(),
            ..Default::default()
        };
        assert!(find(&s).is_none());
    }
}
