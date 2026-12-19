//! The two pane file window in the style of WinSCP: this computer on the
//! left, the server on the right, with menus, function keys and drag and drop.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use eframe::egui::{self, Key, Modifiers, Sense};
use egui_extras::{Column, TableBuilder};

use crate::config::Session;
use crate::offer::Offer;
use crate::sftp::{self, Entry};
use crate::transfer::{Conflict, Connection, Reply, Request};
use crate::transfers::{Row, Saved, State, Store, Transfer};
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum Side {
    Local,
    Remote,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Self::Local => Self::Remote,
            Self::Remote => Self::Local,
        }
    }
}

struct Item {
    name: String,
    is_dir: bool,
    size: u64,
    /// Seconds since 1970.
    modified: i64,
    /// Unix permission bits, only known for the server.
    mode: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortBy {
    Name,
    Size,
    Changed,
    Rights,
}

struct Pane {
    /// Editable path field.
    path: String,
    /// The folder that is actually shown.
    shown: String,
    items: Vec<Item>,
    selected: BTreeSet<String>,
    /// Start of a Shift range.
    anchor: Option<String>,
    /// The row that the arrow keys move.
    cursor: Option<String>,
    sort: (SortBy, bool),
    scroll: bool,
}

impl Default for Pane {
    fn default() -> Self {
        Self {
            path: String::new(),
            shown: String::new(),
            items: Vec::new(),
            selected: BTreeSet::new(),
            anchor: None,
            cursor: None,
            sort: (SortBy::Name, false),
            scroll: false,
        }
    }
}

impl Pane {
    fn set(&mut self, path: String, items: Vec<Item>) {
        // A refresh keeps the selection, another folder drops it.
        if path == self.shown {
            let names: BTreeSet<&str> = items.iter().map(|i| i.name.as_str()).collect();
            self.selected.retain(|n| names.contains(n.as_str()));
        } else {
            self.selected.clear();
            self.anchor = None;
            self.cursor = None;
        }
        self.path.clone_from(&path);
        self.shown = path;
        self.items = items;
    }

    /// Indices of the rows in display order. Folders always come first.
    fn order(&self, hidden: bool) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.items.len())
            .filter(|&i| hidden || !self.items[i].name.starts_with('.'))
            .collect();
        let (by, descending) = self.sort;
        order.sort_by(|&a, &b| {
            let (a, b) = (&self.items[a], &self.items[b]);
            let key = match by {
                SortBy::Name => std::cmp::Ordering::Equal,
                SortBy::Size => a.size.cmp(&b.size),
                SortBy::Changed => a.modified.cmp(&b.modified),
                SortBy::Rights => a.mode.cmp(&b.mode),
            };
            let key = key.then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            b.is_dir
                .cmp(&a.is_dir)
                .then(if descending { key.reverse() } else { key })
        });
        order
    }

    fn chosen(&self) -> impl Iterator<Item = &Item> {
        self.items
            .iter()
            .filter(|i| self.selected.contains(&i.name))
    }

    fn select(&mut self, order: &[usize], row: usize, modifiers: Modifiers) {
        let name = self.items[order[row]].name.clone();
        let anchor = self
            .anchor
            .as_ref()
            .and_then(|a| order.iter().position(|&i| &self.items[i].name == a));
        match anchor {
            Some(a) if modifiers.shift => {
                self.selected = order[a.min(row)..=a.max(row)]
                    .iter()
                    .map(|&i| self.items[i].name.clone())
                    .collect();
            }
            _ if modifiers.command => {
                if !self.selected.remove(&name) {
                    self.selected.insert(name.clone());
                }
                self.anchor = Some(name.clone());
            }
            _ => {
                self.selected = [name.clone()].into();
                self.anchor = Some(name.clone());
            }
        }
        self.cursor = Some(name);
    }

    fn step(&mut self, order: &[usize], down: bool, modifiers: Modifiers) {
        if order.is_empty() {
            return;
        }
        let at = self
            .cursor
            .as_ref()
            .and_then(|c| order.iter().position(|&i| &self.items[i].name == c));
        let row = match at {
            Some(row) if down => (row + 1).min(order.len() - 1),
            Some(row) => row.saturating_sub(1),
            None => 0,
        };
        let shift = Modifiers {
            shift: modifiers.shift,
            ..Default::default()
        };
        self.select(order, row, shift);
        self.scroll = true;
    }

    fn summary(&self) -> String {
        let selected: Vec<&Item> = self.chosen().collect();
        if selected.is_empty() {
            return format!("{} item(s)", self.items.len());
        }
        let bytes = selected.iter().filter(|i| !i.is_dir).map(|i| i.size).sum();
        format!(
            "{} of {} selected, {}",
            selected.len(),
            self.items.len(),
            size_text(bytes)
        )
    }
}

enum Command {
    /// To the other side.
    Copy,
    /// To the other side, going on with a copy that was cut off.
    CopyResume,
    Rename,
    NewFolder,
    Delete,
    Properties,
    Refresh,
    Parent,
    Home,
    Open(String),
    /// Show the file in the built-in viewer (read-only) or editor.
    View,
    Edit,
    EditBuiltin,
    /// Serve the files through sudo, or stop doing so.
    Sudo,
    /// Ask for a program, then open the files with it.
    OpenWith,
    Go(String),
    SelectAll,
    Invert,
    Clear,
    Sort(SortBy),
}

/// Something only the application can do.
pub enum ViewEvent {
    /// Connect again.
    Reconnect,
    /// Open a shell to the same server.
    Terminal,
    /// Connect again with the files served by `sudo` (`Some` password), or
    /// without it (`None`); then send `retry`.
    Sudo {
        password: Option<Zeroizing<String>>,
        retry: Option<Request>,
    },
}

enum Prompt {
    NewFolder(Side, String),
    Rename {
        side: Side,
        from: String,
        name: String,
    },
    Delete(Side, Vec<String>),
    /// Files that are there already: asked one by one (or all at once).
    Overwrite {
        conflicts: Vec<Conflict>,
        request: Request,
        upload: bool,
        /// Decided so far: names to skip, and how many are decided.
        skip: Vec<String>,
        /// Files to go on with from what is there already.
        resume: Vec<String>,
        decided: usize,
        /// The same answer for the rest.
        all: bool,
    },
    Properties {
        paths: Vec<String>,
        mode: u32,
        octal: String,
    },
    /// The password of sudo, and the request that was refused.
    Sudo {
        password: Zeroizing<String>,
        retry: Option<Request>,
    },
}

/// A text file open in the built-in viewer or editor.
struct Editor {
    side: Side,
    path: String,
    text: String,
    /// What is stored (to see unsaved changes).
    saved: String,
    /// The file used Windows line ends; they are put back when saving.
    crlf: bool,
    editable: bool,
    saving: bool,
    error: String,
    confirm_close: bool,
}

/// What was dragged from a pane.
struct Dragged(Side);

/// A file of the server that is open in another program; saving it there
/// uploads it again.
struct Watch {
    remote: String,
    local: PathBuf,
    name: String,
    stamp: (std::time::SystemTime, u64),
    /// When the file was seen to change; it is sent a moment later, when the
    /// program has finished writing.
    changed: Option<std::time::Instant>,
}

/// The files of a download that is going to open in a program.
struct EditWait {
    program: String,
    files: Vec<(String, PathBuf)>,
}

fn file_stamp(path: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Starts a program with some files, without waiting for it.
fn launch(program: &str, files: &[PathBuf]) -> Result<(), String> {
    let program = program.trim().trim_matches('"');
    std::process::Command::new(program)
        .args(files)
        .stdin(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot start {program}: {e}"))
}

/// The most that is sent back in one go.
const EXTERNAL_LIMIT: u64 = 100 * 1024 * 1024;

pub struct SftpView {
    connection: Option<Connection>,
    local_dir: PathBuf,
    local: Pane,
    remote_dir: String,
    remote: Pane,
    active: Side,
    hidden: bool,
    /// Requests that have not been answered yet.
    pending: usize,
    progress: Option<(String, u64, u64)>,
    rate: Rate,
    /// The program for editing files, from the options, and its file types.
    external: String,
    external_types: Vec<String>,
    /// The files are served by a root process (through sudo).
    sudo: bool,
    /// The session never offers sudo by itself (it stays in the Remote menu).
    never_ask_sudo: bool,
    /// The last request, to send again after sudo.
    last_request: Option<Request>,
    /// `user@host:port`, for the audit log.
    audit_host: String,
    /// An event for the application, from a prompt.
    event: Option<ViewEvent>,
    edit_wait: Option<EditWait>,
    watches: Vec<Watch>,
    watch_checked: std::time::Instant,
    /// Where the files of the other programs are (made when needed).
    edit_root: Option<PathBuf>,
    edit_count: u32,
    /// The upload or download going on (or the last one, until it is put away).
    transfer: Option<Transfer>,
    /// Files of this server that were cut off, to resume.
    saved: Vec<Saved>,
    /// Where the files that were cut off are kept (of all servers).
    resume_file: Option<PathBuf>,
    /// The next "already there" answer resumes cut-off copies by itself.
    resume_first: bool,
    /// The name of the server as shown: the session's name or its host.
    server: String,
    /// The small log is shown.
    show_history: bool,
    /// What happened, newest last, for the small log.
    history: Vec<String>,
    message: String,
    failed: bool,
    prompt: Option<Prompt>,
    editor: Option<Editor>,
    /// A file has been requested: (path, to edit).
    reading: Option<(String, bool)>,
}

/// The time of day, "14:05:09".
fn chrono_now() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

/// Blue for this computer, amber for the server.
fn side_color(side: Side) -> egui::Color32 {
    match side {
        Side::Local => crate::menu::ACCENT,
        Side::Remote => egui::Color32::from_rgb(0xe0, 0x9a, 0x2c),
    }
}

/// A disk of this computer.
struct Drive {
    root: String,
    name: String,
    free: u64,
    total: u64,
}

fn drives() -> Vec<Drive> {
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
        return Vec::new();
    };
    let mut found: Vec<Drive> = disks
        .iter()
        .filter_map(|d| {
            let root = d.mount_point().to_string_lossy().to_string();
            let fs = d.file_system().to_string_lossy().to_lowercase();
            let hidden = [
                "tmpfs", "overlay", "proc", "sysfs", "devtmpfs", "squashfs", "cgroup",
            ]
            .iter()
            .any(|f| fs.contains(f))
                || ["/proc", "/sys", "/dev", "/run", "/snap", "/boot"]
                    .iter()
                    .any(|p| root.starts_with(p));
            (d.total_space() > 0 && !hidden).then(|| Drive {
                // Only Windows names its disks (`D: Data`); elsewhere the name is a device.
                name: if cfg!(windows) {
                    d.name().to_string_lossy().to_string()
                } else {
                    String::new()
                },
                root,
                free: d.available_space(),
                total: d.total_space(),
            })
        })
        .collect();
    found.sort_by(|a, b| a.root.cmp(&b.root));
    found.dedup_by(|a, b| a.root == b.root);
    found
}

/// The disk the path is on, as a button; its menu lists the disks with
/// their free room, then a few usual folders.
fn drive_picker(ui: &mut egui::Ui, path: &str, out: &mut Vec<(Side, Command)>) {
    let disks = drives();
    let here = disks
        .iter()
        .filter(|d| std::path::Path::new(path).starts_with(&d.root))
        .max_by_key(|d| d.root.len());
    let label = match here {
        #[cfg(windows)]
        Some(d) => format!("{} {}", d.root.trim_end_matches('\\'), d.name),
        #[cfg(not(windows))]
        Some(d) => d.root.clone(),
        None => crate::lang::tr("Disks"),
    };
    let label = crate::menu::ellipsize(
        ui,
        &label,
        &egui::TextStyle::Button.resolve(ui.style()),
        120.0,
    );
    ui.menu_button(format!("{label} ▼"), |ui| {
        crate::menu::section(ui, "This computer");
        for d in &disks {
            let used = 1.0 - d.free as f32 / d.total.max(1) as f32;
            let text = if d.name.is_empty() {
                d.root.clone()
            } else {
                format!("{} {}", d.root.trim_end_matches('\\'), d.name)
            };
            let response =
                crate::menu::Item::new("", format!("{text}   {} free", size_text(d.free)))
                    .dot(crate::menu::ACCENT)
                    .show(ui);
            let bar = egui::Rect::from_min_size(
                response.rect.left_bottom() + egui::vec2(26.0, -4.0),
                egui::vec2((response.rect.width() - 36.0).max(10.0), 3.0),
            );
            ui.painter()
                .rect_filled(bar, 2.0, ui.visuals().widgets.inactive.bg_fill);
            let color = if used > 0.9 {
                egui::Color32::from_rgb(0xe5, 0x48, 0x4d)
            } else {
                egui::Color32::from_rgb(0x2f, 0xb8, 0x7a)
            };
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    bar.min,
                    egui::vec2(bar.width() * used.clamp(0.0, 1.0), 3.0),
                ),
                2.0,
                color,
            );
            if response.clicked() {
                out.push((Side::Local, Command::Go(d.root.clone())));
                ui.close();
            }
        }
        if let Some(dirs) = directories::UserDirs::new() {
            crate::menu::separator(ui);
            crate::menu::section(ui, "Quick");
            let folders = [
                ("Home Folder", Some(dirs.home_dir().to_path_buf())),
                ("Desktop", dirs.desktop_dir().map(|p| p.to_path_buf())),
                ("Downloads", dirs.download_dir().map(|p| p.to_path_buf())),
                ("Documents", dirs.document_dir().map(|p| p.to_path_buf())),
            ];
            for (name, dir) in folders {
                let Some(dir) = dir else { continue };
                if crate::menu::Item::new("Open", crate::lang::tr(name))
                    .show(ui)
                    .clicked()
                {
                    out.push((Side::Local, Command::Go(dir.to_string_lossy().to_string())));
                    ui.close();
                }
            }
        }
    });
}

pub fn size_text(size: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{size} B")
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

/// "1:05" or "1:02:03".
fn duration_text(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Speed and time left of a transfer, measured from the progress reports.
struct Rate {
    started: std::time::Instant,
    name: String,
    last_done: u64,
    /// Bytes of the files that are finished.
    moved: u64,
    window_start: std::time::Instant,
    window_bytes: u64,
    /// Bytes per second, smoothed.
    speed: f64,
}

impl Default for Rate {
    fn default() -> Self {
        let now = std::time::Instant::now();
        Self {
            started: now,
            name: String::new(),
            last_done: 0,
            moved: 0,
            window_start: now,
            window_bytes: 0,
            speed: 0.0,
        }
    }
}

impl Rate {
    fn report(&mut self, name: &str, done: u64) {
        let delta = if name == self.name {
            done.saturating_sub(self.last_done)
        } else {
            self.moved += self.last_done;
            done
        };
        name.clone_into(&mut self.name);
        self.last_done = done;
        self.window_bytes += delta;
        let elapsed = self.window_start.elapsed().as_secs_f64();
        if elapsed >= 0.5 {
            let now = self.window_bytes as f64 / elapsed;
            self.speed = if self.speed == 0.0 {
                now
            } else {
                self.speed * 0.6 + now * 0.4
            };
            self.window_start = std::time::Instant::now();
            self.window_bytes = 0;
        }
    }

    /// "12.3 MB/s, 1:05 left" for a file with `left` bytes to go.
    fn text(&self, left: u64) -> String {
        if self.speed < 1.0 {
            return String::new();
        }
        format!(
            "{}/s, {} left",
            size_text(self.speed as u64),
            duration_text((left as f64 / self.speed).ceil() as u64)
        )
    }

    fn total(&self) -> u64 {
        self.moved + self.last_done
    }
}

fn date_text(seconds: i64) -> String {
    if seconds == 0 {
        return String::new();
    }
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn rights_text(mode: u32) -> String {
    (0..9)
        .map(|i| {
            if mode & (0o400 >> i) != 0 {
                ['r', 'w', 'x'][i % 3]
            } else {
                '-'
            }
        })
        .collect()
}

/// A name typed by the user, which must stay inside the folder.
fn plain_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !(cfg!(windows) && name.contains('\\'))
}

/// The server refused for lack of rights.
fn denied(message: &str) -> bool {
    message.contains("SFTP status 3") || message.to_lowercase().contains("permission denied")
}

/// The size of the files in a local folder, when it is quick to find.
fn local_size(dir: &std::path::Path) -> Option<u64> {
    let mut total = 0;
    let mut seen = 0;
    let mut todo = vec![dir.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            seen += 1;
            if seen > 20_000 {
                return None;
            }
            let kind = entry.file_type().ok()?;
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                todo.push(entry.path());
            } else {
                total += entry.metadata().map_or(0, |m| m.len());
            }
        }
    }
    Some(total)
}

fn home() -> PathBuf {
    directories::UserDirs::new()
        .map(|d| d.home_dir().to_path_buf())
        .unwrap_or_else(|| ".".into())
}

fn item(ui: &mut egui::Ui, text: &str, shortcut: &str, enabled: bool) -> bool {
    // The icon of the entry has the name of the entry, but for these.
    let key = match text {
        "Use sudo…" | "Stop using sudo" => "Use sudo",
        "Open with…" => "Open with",
        "Sort by Name" | "Sort by Size" | "Sort by Date" => "Sort",
        other => other,
    };
    crate::iconset::button_keys(ui, key, text, shortcut, enabled).clicked()
}

impl Drop for SftpView {
    fn drop(&mut self) {
        self.clean_edits();
    }
}

impl SftpView {
    pub fn open(session: &Session, offer: Option<Offer>, ctx: &egui::Context) -> Self {
        let local_dir = directories::UserDirs::new()
            .and_then(|d| d.download_dir().map(|p| p.to_path_buf()))
            .filter(|p| p.is_dir())
            .unwrap_or_else(home);
        let mut view = Self {
            connection: None,
            local_dir: local_dir.clone(),
            local: Pane::default(),
            remote_dir: String::new(),
            remote: Pane::default(),
            active: Side::Local,
            hidden: true,
            pending: 0,
            progress: None,
            rate: Rate::default(),
            external: String::new(),
            external_types: Vec::new(),
            sudo: false,
            never_ask_sudo: session.sftp_mode == "plain",
            last_request: None,
            audit_host: format!("{}@{}:{}", session.user, session.host, session.port),
            event: None,
            edit_wait: None,
            watches: Vec::new(),
            watch_checked: std::time::Instant::now(),
            edit_root: None,
            edit_count: 0,
            transfer: None,
            saved: Vec::new(),
            resume_file: None,
            resume_first: false,
            server: if session.name.is_empty() {
                session.host.clone()
            } else {
                session.name.clone()
            },
            show_history: false,
            history: Vec::new(),
            message: "Connecting…".into(),
            failed: false,
            prompt: None,
            editor: None,
            reading: None,
        };
        view.read_local(local_dir);
        if session.sftp_mode == "sudo" {
            view.prompt = Some(Prompt::Sudo {
                password: Zeroizing::default(),
                retry: None,
            });
        }
        match Connection::open(session, offer, ctx.clone(), None, Vec::new()) {
            Ok(connection) => {
                view.connection = Some(connection);
                view.pending = 1;
            }
            Err(e) => view.fail(format!("{e:#}")),
        }
        view
    }

    pub fn is_alive(&self) -> bool {
        self.connection.is_some()
    }

    pub fn is_connected(&self) -> bool {
        !self.remote_dir.is_empty()
    }

    pub fn phase(&self) -> crate::app::Phase {
        use crate::app::Phase;
        if self.connection.is_none() {
            if self.failed {
                Phase::Aborted
            } else {
                Phase::Disconnected
            }
        } else if self.is_connected() {
            Phase::Connected
        } else {
            Phase::Connecting
        }
    }

    pub fn is_transferring(&self) -> bool {
        self.connection.is_some()
            && (self.progress.is_some() || self.transfer.as_ref().is_some_and(Transfer::is_running))
    }

    /// How far the upload or download going on has come (0 to 1).
    pub fn progress(&self) -> Option<f32> {
        self.transfer
            .as_ref()
            .filter(|t| t.is_running())
            .map(Transfer::fraction)
    }

    /// For the status bar of the window: up or down, how far, the speed and
    /// the time left.
    pub fn transfer_status(&self) -> Option<(bool, f32, String)> {
        let t = self.transfer.as_ref().filter(|t| t.is_running())?;
        let mut text = format!("{:.0}%", t.fraction() * 100.0);
        if t.paused {
            text += &format!(" · {}", crate::lang::tr("Paused"));
        } else if t.speed >= 1.0 {
            text += &format!(" · {}/s", size_text(t.speed as u64));
            if let Some(eta) = t.eta() {
                text += &format!(" · {} {}", duration_text(eta), crate::lang::tr("left"));
            }
        }
        Some((t.upload, t.fraction(), text))
    }

    /// Where the files that were cut off are kept; read once.
    pub fn set_resume_file(&mut self, path: PathBuf) {
        if self.resume_file.as_ref() != Some(&path) {
            self.saved = Store::load(&path).of(&self.audit_host);
            self.resume_file = Some(path);
        }
    }

    /// Changes the list of files to resume, on disk too.
    fn change_saved(&mut self, change: impl FnOnce(&mut Store)) {
        let Some(path) = &self.resume_file else {
            return;
        };
        let mut store = Store::load(path);
        change(&mut store);
        store.save(path);
        self.saved = store.of(&self.audit_host);
    }

    fn save_row(&mut self, upload: bool, row: &Row) {
        let saved = Saved {
            host: self.audit_host.clone(),
            upload,
            local: row.local.clone(),
            remote: row.remote.clone(),
            folder: row.folder,
            size: row.size.unwrap_or(0),
            done: row.done,
            when: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        };
        self.change_saved(|store| store.add(saved));
    }

    /// The request that moves these files again (all must go the same way and
    /// to the same folder; the others are left for later).
    fn again(items: &[(bool, PathBuf, String)]) -> Option<Request> {
        let (upload, local, remote) = items.first()?;
        if *upload {
            let to = sftp::parent(remote);
            let files = items
                .iter()
                .filter(|(u, _, r)| *u && sftp::parent(r) == to)
                .map(|(_, l, _)| l.clone())
                .collect();
            Some(Request::Upload {
                files,
                to,
                overwrite: true,
                skip: Vec::new(),
                resume: Vec::new(),
            })
        } else {
            let to = local.parent()?.to_path_buf();
            let items = items
                .iter()
                .filter(|(u, l, _)| !*u && l.parent() == Some(to.as_path()))
                .filter_map(|(_, l, r)| {
                    Some((r.clone(), l.file_name()?.to_string_lossy().into_owned()))
                })
                .collect();
            Some(Request::Download {
                items,
                to,
                overwrite: true,
                skip: Vec::new(),
                resume: Vec::new(),
            })
        }
    }

    /// The lines of the Transfers panel for a request.
    fn rows_of(&self, request: &Request) -> Option<(bool, Vec<Row>)> {
        match request {
            Request::Upload {
                files, to, skip, ..
            } => {
                let rows = files
                    .iter()
                    .filter_map(|file| {
                        let name = file.file_name()?.to_string_lossy().into_owned();
                        if skip.contains(&name) {
                            return None;
                        }
                        let folder = file.is_dir();
                        let size = if folder {
                            local_size(file)
                        } else {
                            std::fs::metadata(file).ok().map(|m| m.len())
                        };
                        Some(Row::new(
                            &name,
                            file.clone(),
                            sftp::join(to, &name),
                            folder,
                            size,
                        ))
                    })
                    .collect();
                Some((true, rows))
            }
            Request::Download {
                items, to, skip, ..
            } => {
                let rows = items
                    .iter()
                    .filter(|(_, name)| !skip.contains(name))
                    .map(|(remote, name)| {
                        let shown = (sftp::parent(remote) == self.remote_dir)
                            .then(|| self.remote.items.iter().find(|i| &i.name == name))
                            .flatten();
                        let saved = self.saved.iter().find(|s| &s.remote == remote);
                        let folder = shown.map_or(saved.is_some_and(|s| s.folder), |i| i.is_dir);
                        let size = match (shown, saved) {
                            (Some(i), _) if !i.is_dir => Some(i.size),
                            (None, Some(s)) if !s.folder => Some(s.size),
                            _ => None,
                        };
                        Row::new(name, to.join(name), remote.clone(), folder, size)
                    })
                    .collect();
                Some((false, rows))
            }
            _ => None,
        }
    }

    /// The upload or download is over; `cut`: cancelled or lost, so what is
    /// left is kept to resume.
    fn end_transfer(&mut self, cut: bool) {
        let Some(t) = &mut self.transfer else {
            return;
        };
        if !t.is_running() {
            return;
        }
        let upload = t.upload;
        let left = t.finish(cut);
        for row in left {
            self.save_row(upload, &row);
        }
    }

    pub fn disconnect(&mut self) {
        self.sudo = false;
        self.watches.clear();
        self.edit_wait = None;
        self.clean_edits();
        self.end_transfer(true);
        self.connection = None;
        self.pending = 0;
        self.progress = None;
        self.prompt = None;
        self.message = "Disconnected".into();
    }

    /// Sets the program for editing from the options.
    pub fn set_external(&mut self, program: &str, types: &str) {
        if self.external != program {
            self.external = program.to_string();
        }
        let types: Vec<String> = types
            .split([',', ' ', ';'])
            .map(|t| t.trim().trim_start_matches('.').to_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        if self.external_types != types {
            self.external_types = types;
        }
    }

    fn uses_external(&self, name: &str) -> bool {
        if self.external.trim().is_empty() {
            return false;
        }
        let ext = std::path::Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        self.external_types.is_empty() || self.external_types.contains(&ext)
    }

    fn clean_edits(&mut self) {
        if let Some(root) = self.edit_root.take() {
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// Opens the chosen files in another program. Files of the server are
    /// downloaded to a private folder first and sent back when they change.
    fn open_external(&mut self, side: Side, program: String) {
        let names: Vec<(String, bool)> = self
            .pane(side)
            .chosen()
            .map(|i| (i.name.clone(), i.is_dir))
            .collect();
        let files: Vec<String> = names
            .into_iter()
            .filter(|(_, dir)| !dir)
            .map(|(n, _)| n)
            .take(20)
            .collect();
        if files.is_empty() {
            self.message = "Choose a file, not a folder".into();
            return;
        }
        match side {
            Side::Local => {
                let paths: Vec<PathBuf> = files.iter().map(|n| self.local_dir.join(n)).collect();
                if let Err(e) = launch(&program, &paths) {
                    self.fail(e);
                }
            }
            Side::Remote => {
                if !self.ready() {
                    return;
                }
                let root = self.edit_root.get_or_insert_with(|| {
                    std::env::temp_dir().join(format!("tabterm-edit-{}", std::process::id()))
                });
                self.edit_count += 1;
                let dir = root.join(self.edit_count.to_string());
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    self.fail(format!("cannot make a temporary folder: {e}"));
                    return;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    for d in [root.as_path(), dir.as_path()] {
                        let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
                    }
                }
                let items: Vec<(String, String)> = files
                    .iter()
                    .filter(|n| sftp::safe_local_name(n))
                    .map(|n| (sftp::join(&self.remote_dir, n), n.clone()))
                    .collect();
                let local: Vec<(String, PathBuf)> = items
                    .iter()
                    .map(|(remote, name)| (remote.clone(), dir.join(name)))
                    .collect();
                self.edit_wait = Some(EditWait {
                    program,
                    files: local,
                });
                self.message = "Downloading…".into();
                self.send(Request::Download {
                    items,
                    to: dir,
                    overwrite: true,
                    skip: Vec::new(),
                    resume: Vec::new(),
                });
            }
        }
    }

    /// The download for an editor has finished: start the program.
    fn start_external(&mut self, wait: EditWait) {
        let paths: Vec<PathBuf> = wait
            .files
            .iter()
            .map(|(_, local)| local.clone())
            .filter(|p| p.exists())
            .collect();
        if paths.is_empty() {
            self.fail("The files could not be downloaded".into());
            return;
        }
        match launch(&wait.program, &paths) {
            Ok(()) => {
                for (remote, local) in wait.files {
                    if let Some(stamp) = file_stamp(&local) {
                        let name = local
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        self.watches.push(Watch {
                            remote,
                            local,
                            name,
                            stamp,
                            changed: None,
                        });
                    }
                }
                self.message = "Opened. Saving the file in the program uploads it again.".into();
            }
            Err(e) => self.fail(e),
        }
    }

    /// Sends back the files that the other programs have saved.
    fn watch_files(&mut self) {
        if self.watches.is_empty()
            || self.watch_checked.elapsed() < std::time::Duration::from_millis(600)
        {
            return;
        }
        self.watch_checked = std::time::Instant::now();
        let ready = self.ready();
        let mut send = None;
        for (i, watch) in self.watches.iter_mut().enumerate() {
            let Some(stamp) = file_stamp(&watch.local) else {
                continue;
            };
            if stamp != watch.stamp {
                watch.stamp = stamp;
                watch.changed = Some(std::time::Instant::now());
            }
            if watch
                .changed
                .is_some_and(|t| t.elapsed() > std::time::Duration::from_millis(900))
                && ready
                && send.is_none()
            {
                send = Some(i);
            }
        }
        if let Some(i) = send {
            self.watches[i].changed = None;
            let (local, remote, name) = {
                let w = &self.watches[i];
                (w.local.clone(), w.remote.clone(), w.name.clone())
            };
            match std::fs::metadata(&local) {
                Ok(m) if m.len() > EXTERNAL_LIMIT => {
                    self.fail(format!("{name} is larger than 100 MB: not uploaded"));
                }
                _ => match std::fs::read(&local) {
                    Ok(data) => {
                        self.message = format!("Saving {name}…");
                        self.send(Request::Write(remote, data));
                    }
                    Err(e) => self.fail(format!("cannot read {name}: {e}")),
                },
            }
        }
    }

    /// Connects again: with the files served through `sudo` when a password is
    /// given, else as the plain user. Goes back to the folder and sends `retry`.
    pub fn restart(
        &mut self,
        session: &Session,
        offer: Option<Offer>,
        ctx: &egui::Context,
        sudo: Option<(&str, &str)>,
        retry: Option<Request>,
    ) {
        let mut first = Vec::new();
        if !self.remote_dir.is_empty() {
            first.push(Request::List(Some(self.remote_dir.clone())));
        }
        first.extend(retry);
        self.watches.clear();
        self.edit_wait = None;
        self.connection = None;
        self.prompt = None;
        self.progress = None;
        let count = first.len().max(1);
        match Connection::open(session, offer, ctx.clone(), sudo, first) {
            Ok(connection) => {
                self.connection = Some(connection);
                self.pending = count;
                self.sudo = sudo.is_some();
                self.failed = false;
                self.message = if self.sudo {
                    "Connecting with sudo…".into()
                } else {
                    "Connecting…".into()
                };
            }
            Err(e) => {
                self.sudo = false;
                self.fail(format!("{e:#}"));
            }
        }
    }

    fn note(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let now = chrono_now();
        self.history.push(format!("{now}  {text}"));
        if self.history.len() > 200 {
            self.history.remove(0);
        }
    }

    fn fail(&mut self, message: String) {
        self.note(&message);
        self.message = message;
        self.failed = true;
    }

    fn read_local(&mut self, dir: PathBuf) {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                self.fail(format!("{}: {e}", dir.display()));
                self.local.path.clone_from(&self.local.shown);
                return;
            }
        };
        let items = entries
            .filter_map(|e| e.ok())
            .map(|e| {
                let meta = std::fs::metadata(e.path()).ok();
                let modified = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                Item {
                    name: e.file_name().to_string_lossy().into_owned(),
                    is_dir: meta.as_ref().is_some_and(|m| m.is_dir()),
                    size: meta.map_or(0, |m| m.len()),
                    modified: modified.map_or(0, |d| d.as_secs() as i64),
                    mode: 0,
                }
            })
            .collect();
        self.local.set(dir.display().to_string(), items);
        self.local_dir = dir;
    }

    fn send(&mut self, request: Request) {
        let Some(connection) = &self.connection else {
            return;
        };
        let (what, detail) = match &request {
            Request::Download { items, to, .. } => (
                "sftp download",
                format!(
                    "{} -> {}",
                    items
                        .iter()
                        .map(|(p, _)| p.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    to.display()
                ),
            ),
            Request::Upload { files, to, .. } => (
                "sftp upload",
                format!(
                    "{} -> {to}",
                    files
                        .iter()
                        .map(|p| p.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ),
            Request::Mkdir(p) => ("sftp mkdir", p.clone()),
            Request::Rename(a, b) => ("sftp rename", format!("{a} -> {b}")),
            Request::Delete(p) => ("sftp delete", p.join(", ")),
            Request::Chmod(p, mode) => ("sftp chmod", format!("{:o} {}", mode, p.join(", "))),
            Request::Write(p, data) => ("sftp write", format!("{p} ({} bytes)", data.len())),
            _ => ("", String::new()),
        };
        if !what.is_empty() {
            let sudo = if self.sudo { " [sudo]" } else { "" };
            crate::audit::log(what, &format!("{}{sudo}: {detail}", self.audit_host));
        }
        if let Some((upload, rows)) = self.rows_of(&request) {
            let here = format!(
                "{} {}",
                crate::lang::tr("This computer"),
                self.local_dir.display()
            );
            let there = format!("{} {}", self.server, self.remote_dir);
            let (from, to) = if upload { (here, there) } else { (there, here) };
            self.transfer = Some(Transfer::new(upload, from, to, self.server.clone(), rows));
        } else if matches!(request, Request::Delete(_)) {
            self.progress = Some(("Starting…".into(), 0, 0));
        }
        self.last_request = match &request {
            Request::Write(_, data) if data.len() > 4 * 1024 * 1024 => None,
            other => Some(other.clone()),
        };
        match connection.send(request) {
            Ok(()) => {
                self.pending += 1;
                self.failed = false;
            }
            Err(e) => self.fail(format!("{e:#}")),
        }
    }

    fn list(&mut self, path: String) {
        self.send(Request::List(Some(path)));
    }

    fn refresh(&mut self) {
        self.read_local(self.local_dir.clone());
        self.list(self.remote_dir.clone());
    }

    pub fn poll(&mut self) {
        self.watch_files();
        if self.progress.is_none() {
            self.rate = Rate::default();
        }
        loop {
            let Some(reply) = self
                .connection
                .as_ref()
                .and_then(|c| c.replies.try_recv().ok())
            else {
                return;
            };
            if !matches!(reply, Reply::Progress(..)) {
                self.pending = self.pending.saturating_sub(1);
            }
            match reply {
                Reply::Listing(path, entries) => {
                    let items = entries
                        .iter()
                        .map(|e: &Entry| Item {
                            name: e.name.clone(),
                            is_dir: e.attributes.is_dir(),
                            size: e.attributes.size,
                            modified: e.attributes.modified.into(),
                            mode: e.attributes.permissions & 0o7777,
                        })
                        .collect();
                    self.remote.set(path.clone(), items);
                    if self.remote_dir.is_empty() {
                        self.message.clear();
                    }
                    self.remote_dir = path;
                }
                Reply::Progress(name, done, total) => {
                    if let Some(t) = &mut self.transfer
                        && t.is_running()
                    {
                        t.progress(done);
                    } else {
                        self.rate.report(&name, done);
                        self.progress = Some((name, done, total));
                    }
                }
                Reply::File(event) => {
                    let Some(t) = &mut self.transfer else {
                        continue;
                    };
                    let upload = t.upload;
                    if let Some((job, state, done)) = t.event(event) {
                        if state == State::Done {
                            let host = self.audit_host.clone();
                            self.change_saved(|s| s.forget(&host, &job.local, &job.remote));
                        } else if state.resumable() {
                            let mut row =
                                Row::new("", job.local, job.remote, false, Some(job.size));
                            row.done = done;
                            self.save_row(upload, &row);
                        }
                    }
                }
                Reply::Content(path, data) => {
                    self.message.clear();
                    if let Some((wanted, edit)) = self.reading.take()
                        && wanted == path
                    {
                        self.show_text(Side::Remote, path, data, edit);
                    }
                }
                Reply::Exists(conflicts, request) => {
                    self.progress = None;
                    self.transfer = None;
                    let upload = matches!(request, Request::Upload { .. });
                    let mut resume = Vec::new();
                    let mut decided = 0;
                    if std::mem::take(&mut self.resume_first) {
                        // "Resume" from the menu: the cut-off copies go on at once.
                        let fits = |c: &crate::transfer::Conflict| {
                            let (mine, theirs) = if upload {
                                (c.local.0, c.remote.0)
                            } else {
                                (c.remote.0, c.local.0)
                            };
                            !c.folder && theirs > 0 && theirs < mine
                        };
                        while decided < conflicts.len() && fits(&conflicts[decided]) {
                            resume.push(conflicts[decided].name.clone());
                            decided += 1;
                        }
                    }
                    let prompt = Prompt::Overwrite {
                        conflicts,
                        request,
                        upload,
                        skip: Vec::new(),
                        resume,
                        decided,
                        all: false,
                    };
                    match &prompt {
                        Prompt::Overwrite {
                            conflicts, decided, ..
                        } if *decided >= conflicts.len() => {
                            self.confirm(&prompt);
                        }
                        _ => self.prompt = Some(prompt),
                    }
                }
                Reply::Finished(message) => {
                    if let Some(editor) = &mut self.editor
                        && editor.saving
                    {
                        editor.saving = false;
                        editor.saved.clone_from(&editor.text);
                        editor.error.clear();
                    }
                    let failed_rows: Vec<(bool, PathBuf, String)> = match &self.transfer {
                        Some(t) if t.is_running() => t
                            .rows
                            .iter()
                            .filter(|r| r.state == State::Failed && denied(&r.error))
                            .map(|r| (t.upload, r.local.clone(), r.remote.clone()))
                            .collect(),
                        _ => Vec::new(),
                    };
                    self.end_transfer(false);
                    // A file the server refused: offer sudo, as for one request.
                    if !failed_rows.is_empty()
                        && !self.sudo
                        && !self.never_ask_sudo
                        && self.prompt.is_none()
                    {
                        self.prompt = Some(Prompt::Sudo {
                            password: Zeroizing::default(),
                            retry: Self::again(&failed_rows),
                        });
                    }
                    if self.progress.is_some() && self.rate.total() > 0 {
                        let note = format!(
                            "{message} ({} in {})",
                            size_text(self.rate.total()),
                            duration_text(self.rate.started.elapsed().as_secs())
                        );
                        self.note(&note);
                    } else {
                        self.note(&message);
                    }
                    self.progress = None;
                    self.refresh();
                    self.message = message;
                    if let Some(wait) = self.edit_wait.take() {
                        self.start_external(wait);
                    }
                }
                Reply::Failed(message) => {
                    self.reading = None;
                    self.edit_wait = None;
                    // `refresh` below sends a request too: keep the refused one.
                    let refused = self.last_request.take();
                    if let Some(editor) = &mut self.editor
                        && editor.saving
                    {
                        editor.saving = false;
                        editor.error.clone_from(&message);
                    }
                    // Part of a transfer or deletion may have happened.
                    let moving = self.transfer.as_ref().is_some_and(Transfer::is_running);
                    self.end_transfer(true);
                    if self.progress.take().is_some() || moving {
                        self.refresh();
                    }
                    self.remote.path.clone_from(&self.remote_dir);
                    if denied(&message)
                        && !self.sudo
                        && !self.never_ask_sudo
                        && self.prompt.is_none()
                    {
                        self.prompt = Some(Prompt::Sudo {
                            password: Zeroizing::default(),
                            retry: refused,
                        });
                    }
                    self.fail(message);
                }
                Reply::Disconnected(message) => {
                    let message = if self.sudo {
                        format!("sudo did not start: wrong password, or not allowed.\n{message}")
                    } else {
                        message
                    };
                    self.disconnect();
                    self.fail(message);
                }
            }
        }
    }

    /// The server can take a new request.
    fn ready(&self) -> bool {
        self.connection.is_some() && self.pending == 0 && self.is_connected()
    }

    fn pane(&self, side: Side) -> &Pane {
        match side {
            Side::Local => &self.local,
            Side::Remote => &self.remote,
        }
    }

    fn pane_mut(&mut self, side: Side) -> &mut Pane {
        match side {
            Side::Local => &mut self.local,
            Side::Remote => &mut self.remote,
        }
    }

    fn upload(&mut self, files: Vec<PathBuf>) {
        if !files.is_empty() && self.ready() {
            self.send(Request::Upload {
                files,
                to: self.remote_dir.clone(),
                overwrite: false,
                skip: Vec::new(),
                resume: Vec::new(),
            });
        }
    }

    /// Full paths of the selected items.
    fn chosen_paths(&self, side: Side) -> Vec<String> {
        self.pane(side)
            .chosen()
            .map(|i| match side {
                Side::Local => self.local_dir.join(&i.name).display().to_string(),
                Side::Remote => sftp::join(&self.remote_dir, &i.name),
            })
            .collect()
    }

    /// How much of the chosen file is on the other side already, when that
    /// is a shorter copy (a cut-off one, maybe a `.part` file).
    fn resume_done(&self, side: Side) -> Option<u64> {
        let mut chosen = self.pane(side).chosen();
        let one = chosen.next()?;
        if chosen.next().is_some() || one.is_dir {
            return None;
        }
        let other = self.pane(if side == Side::Local {
            Side::Remote
        } else {
            Side::Local
        });
        let part = format!("{}.part", one.name);
        other
            .items
            .iter()
            .filter(|i| !i.is_dir && (i.name == one.name || i.name == part))
            .map(|i| i.size)
            .find(|&n| n > 0 && n < one.size)
    }

    fn copy(&mut self, from: Side) {
        if !self.ready() {
            return;
        }
        match from {
            Side::Local => {
                let files = self
                    .local
                    .chosen()
                    .map(|i| self.local_dir.join(&i.name))
                    .collect();
                self.upload(files);
            }
            Side::Remote => {
                let items: Vec<(String, String)> = self
                    .remote
                    .chosen()
                    .map(|i| (sftp::join(&self.remote_dir, &i.name), i.name.clone()))
                    .collect();
                if !items.is_empty() {
                    self.send(Request::Download {
                        items,
                        to: self.local_dir.clone(),
                        overwrite: false,
                        skip: Vec::new(),
                        resume: Vec::new(),
                    });
                }
            }
        }
    }

    fn run(&mut self, side: Side, command: Command) {
        // The server side waits until the previous request has finished.
        let usable = side == Side::Local || self.ready();
        match command {
            Command::Copy => self.copy(side),
            Command::CopyResume => {
                self.resume_first = true;
                self.copy(side);
            }
            Command::Edit if usable => {
                let name = self.pane(side).chosen().next().map(|i| i.name.clone());
                if self.pane(side).selected.len() == 1
                    && name.is_some_and(|n| self.uses_external(&n))
                {
                    self.open_external(side, self.external.clone());
                } else {
                    self.open_file(side, true);
                }
            }
            Command::View | Command::EditBuiltin if usable => {
                self.open_file(side, matches!(command, Command::EditBuiltin));
            }
            Command::Sudo if self.connection.is_some() => {
                if self.sudo {
                    self.event = Some(ViewEvent::Sudo {
                        password: None,
                        retry: None,
                    });
                } else {
                    self.prompt = Some(Prompt::Sudo {
                        password: Zeroizing::default(),
                        retry: None,
                    });
                }
            }
            Command::OpenWith if usable => {
                if let Some(file) = rfd::FileDialog::new().set_title("Open with…").pick_file() {
                    self.open_external(side, file.display().to_string());
                }
            }
            Command::Rename if usable => {
                let pane = self.pane(side);
                let one = pane.selected.len() == 1;
                let name = pane.chosen().next().map(|i| i.name.clone());
                let from = self.chosen_paths(side).pop();
                if let (true, Some(name), Some(from)) = (one, name, from) {
                    self.prompt = Some(Prompt::Rename { side, from, name });
                }
            }
            Command::NewFolder if usable => {
                self.prompt = Some(Prompt::NewFolder(side, String::new()));
            }
            Command::Delete if usable => {
                let paths = self.chosen_paths(side);
                if !paths.is_empty() {
                    self.prompt = Some(Prompt::Delete(side, paths));
                }
            }
            Command::Properties if side == Side::Remote && usable => {
                let paths = self.chosen_paths(side);
                let first = self.remote.chosen().next().map(|i| i.mode);
                if let Some(mode) = first {
                    self.prompt = Some(Prompt::Properties {
                        paths,
                        mode,
                        octal: format!("{mode:04o}"),
                    });
                }
            }
            Command::Refresh if usable => match side {
                Side::Local => self.read_local(self.local_dir.clone()),
                Side::Remote => self.list(self.remote_dir.clone()),
            },
            Command::Parent if usable => match side {
                Side::Local => {
                    if let Some(parent) = self.local_dir.parent() {
                        self.read_local(parent.to_path_buf());
                    }
                }
                Side::Remote => self.list(sftp::parent(&self.remote_dir)),
            },
            Command::Home if usable => match side {
                Side::Local => self.read_local(home()),
                Side::Remote => self.send(Request::List(None)),
            },
            Command::Open(name) if usable => match side {
                Side::Local => self.read_local(self.local_dir.join(name)),
                Side::Remote => self.list(sftp::join(&self.remote_dir, &name)),
            },
            Command::Go(path) if usable => match side {
                Side::Local => self.read_local(path.into()),
                Side::Remote => self.list(path),
            },
            Command::SelectAll | Command::Invert => {
                let invert = matches!(command, Command::Invert);
                let hidden = self.hidden;
                let pane = self.pane_mut(side);
                pane.selected = pane
                    .order(hidden)
                    .into_iter()
                    .map(|i| pane.items[i].name.clone())
                    .filter(|n| !(invert && pane.selected.contains(n)))
                    .collect();
            }
            Command::Clear => self.pane_mut(side).selected.clear(),
            Command::Sort(by) => {
                let sort = &mut self.pane_mut(side).sort;
                *sort = (by, sort.0 == by && !sort.1);
            }
            _ => {}
        }
    }

    /// Opens the chosen file in the viewer or editor.
    fn open_file(&mut self, side: Side, edit: bool) {
        let pane = self.pane(side);
        let Some(item) = pane.chosen().next().filter(|_| pane.selected.len() == 1) else {
            self.message = "Choose one file".into();
            return;
        };
        let (name, size, is_dir) = (item.name.clone(), item.size, item.is_dir);
        if is_dir {
            self.message = "Choose a file, not a folder".into();
            return;
        }
        if size > sftp::EDIT_LIMIT {
            self.fail(format!(
                "{name} is larger than {} MB",
                sftp::EDIT_LIMIT / (1024 * 1024)
            ));
            return;
        }
        match side {
            Side::Local => {
                let path = self.local_dir.join(&name);
                match std::fs::read(&path) {
                    Ok(data) => self.show_text(side, path.display().to_string(), data, edit),
                    Err(e) => self.fail(format!("cannot read {name}: {e}")),
                }
            }
            Side::Remote => {
                let path = sftp::join(&self.remote_dir, &name);
                self.reading = Some((path.clone(), edit));
                self.message = format!("Reading {name}…");
                self.send(Request::Read(path));
            }
        }
    }

    fn show_text(&mut self, side: Side, path: String, data: Vec<u8>, edit: bool) {
        let Ok(text) = String::from_utf8(data) else {
            self.fail(format!("{path} is not a UTF-8 text file"));
            return;
        };
        let crlf = text.contains("\r\n");
        let text = if crlf {
            text.replace("\r\n", "\n")
        } else {
            text
        };
        self.editor = Some(Editor {
            side,
            path,
            saved: text.clone(),
            text,
            crlf,
            editable: edit,
            saving: false,
            error: String::new(),
            confirm_close: false,
        });
    }

    fn save_editor(&mut self, editor: &mut Editor) {
        let mut text = editor.text.clone();
        if editor.crlf {
            text = text.replace('\n', "\r\n");
        }
        match editor.side {
            Side::Local => match std::fs::write(&editor.path, text) {
                Ok(()) => {
                    editor.saved.clone_from(&editor.text);
                    editor.error.clear();
                    self.read_local(self.local_dir.clone());
                }
                Err(e) => editor.error = format!("cannot save: {e}"),
            },
            Side::Remote if self.ready() => {
                editor.saving = true;
                editor.error.clear();
                self.send(Request::Write(editor.path.clone(), text.into_bytes()));
            }
            Side::Remote => editor.error = "The server is busy, try again in a moment.".into(),
        }
    }

    fn show_editor(&mut self, ctx: &egui::Context) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        let size = ctx.input(|i| i.viewport_rect().size());
        let (mut save, mut close, mut discard) = (false, false, false);
        if editor.editable
            && !editor.saving
            && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S))
        {
            save = true;
        }
        let modal = egui::Modal::new(egui::Id::NULL.with("sftp editor")).show(ctx, |ui| {
            let width = (size.x - 120.0).clamp(300.0, 1100.0);
            let height = (size.y - 220.0).clamp(150.0, 800.0);
            ui.set_width(width);
            let dirty = editor.text != editor.saved;
            ui.horizontal(|ui| {
                let mode = if editor.editable { "Edit" } else { "View" };
                let mark = if dirty { " *" } else { "" };
                ui.label(egui::RichText::new(format!("{mode}: {}{mark}", editor.path)).strong());
            });
            ui.horizontal(|ui| {
                if editor.editable {
                    let can = dirty && !editor.saving;
                    if ui
                        .add_enabled(can, egui::Button::new(crate::lang::tr("Save")))
                        .clicked()
                    {
                        save = true;
                    }
                }
                if ui.button(crate::lang::tr("Close")).clicked() {
                    close = true;
                }
                if editor.saving {
                    ui.label(crate::lang::tr("Saving…"));
                } else if editor.editable {
                    ui.weak(crate::lang::tr("Ctrl+S saves"));
                } else {
                    ui.weak(crate::lang::tr("read-only"));
                }
            });
            if !editor.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &editor.error);
            }
            if editor.confirm_close {
                ui.horizontal(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, "Unsaved changes.");
                    if ui.button(crate::lang::tr("Discard")).clicked() {
                        discard = true;
                    }
                    if ui.button(crate::lang::tr("Keep editing")).clicked() {
                        editor.confirm_close = false;
                    }
                });
            }
            ui.separator();
            egui::ScrollArea::both()
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let rows = (height / 16.0) as usize;
                    if editor.editable {
                        ui.add_enabled(
                            !editor.saving,
                            egui::TextEdit::multiline(&mut editor.text)
                                .font(egui::TextStyle::Monospace)
                                .code_editor()
                                .desired_width(f32::INFINITY)
                                .desired_rows(rows),
                        );
                    } else {
                        // A shared slice can be selected and copied, not changed.
                        let mut view = editor.text.as_str();
                        ui.add(
                            egui::TextEdit::multiline(&mut view)
                                .font(egui::TextStyle::Monospace)
                                .code_editor()
                                .desired_width(f32::INFINITY)
                                .desired_rows(rows),
                        );
                    }
                });
        });
        if modal.should_close() {
            close = true;
        }
        if save {
            self.save_editor(&mut editor);
        }
        if close && !discard {
            if editor.text != editor.saved && !editor.saving {
                editor.confirm_close = true;
            } else {
                return;
            }
        }
        if discard {
            return;
        }
        self.editor = Some(editor);
    }

    /// The header of a menu about the chosen files: the name, size and rights
    /// of one, or how many are chosen.
    fn chosen_header(&self, ui: &mut egui::Ui, side: Side) {
        let pane = self.pane(side);
        let chosen: Vec<&Item> = pane.chosen().collect();
        match chosen.as_slice() {
            [] => {}
            [one] => {
                let rights = if side == Side::Remote {
                    rights_text(one.mode)
                } else {
                    String::new()
                };
                let detail = if one.is_dir {
                    format!("{} · {rights}", crate::lang::tr("folder"))
                } else {
                    format!("{} · {rights}", size_text(one.size))
                };
                let icon = if one.is_dir { "Open" } else { "Edit" };
                crate::menu::header(
                    ui,
                    crate::menu::Mark::Icon(icon),
                    &one.name,
                    detail.trim_end_matches(" · "),
                );
            }
            many => {
                let size: u64 = many.iter().filter(|i| !i.is_dir).map(|i| i.size).sum();
                crate::menu::header(
                    ui,
                    crate::menu::Mark::Icon("Select All"),
                    &format!("{} {}", many.len(), crate::lang::tr("items")),
                    &size_text(size),
                );
            }
        }
    }

    fn menus(&mut self, ui: &mut egui::Ui, out: &mut Vec<(Side, Command)>) -> Option<ViewEvent> {
        let mut event = None;
        let active = self.active;
        let ready = self.ready();
        let usable = active == Side::Local || ready;
        let selected = self.pane(active).selected.len();
        let sudo = self.sudo;
        let linked = self.connection.is_some();
        let local_title = format!("{}", self.local_dir.display());
        let remote_title = self.remote_dir.clone();
        let sorts = (self.local.sort, self.remote.sort);
        let side_menu = |ui: &mut egui::Ui, side: Side, out: &mut Vec<(Side, Command)>| {
            let usable = side == Side::Local || ready;
            let (title, path, sort) = match side {
                Side::Local => ("This computer", &local_title, sorts.0),
                Side::Remote => ("Server", &remote_title, sorts.1),
            };
            let dot = if side == Side::Remote && linked {
                crate::menu::ACCENT
            } else {
                ui.visuals().weak_text_color()
            };
            crate::menu::header(
                ui,
                crate::menu::Mark::Dot(dot),
                &crate::lang::tr(title),
                path,
            );
            crate::menu::section(ui, "Go to");
            if item(ui, "Parent Folder", "Backspace", usable) {
                out.push((side, Command::Parent));
            }
            if item(ui, "Home Folder", "", usable) {
                out.push((side, Command::Home));
            }
            if item(ui, "Refresh", "Ctrl+R", usable) {
                out.push((side, Command::Refresh));
            }
            if side == Side::Remote {
                crate::menu::separator(ui);
                crate::menu::section(ui, "Access");
                let text = if sudo {
                    "Stop using sudo"
                } else {
                    "Use sudo…"
                };
                if item(ui, text, "", linked) {
                    out.push((side, Command::Sudo));
                }
            }
            crate::menu::separator(ui);
            crate::menu::section(ui, "Sort by");
            let arrow = |by: SortBy| {
                if sort.0 == by {
                    if sort.1 { " ↓" } else { " ↑" }
                } else {
                    ""
                }
            };
            let cells = [
                crate::menu::Cell::new(format!(
                    "{}{}",
                    crate::lang::tr("Name"),
                    arrow(SortBy::Name)
                )),
                crate::menu::Cell::new(format!(
                    "{}{}",
                    crate::lang::tr("Size"),
                    arrow(SortBy::Size)
                )),
                crate::menu::Cell::new(format!(
                    "{}{}",
                    crate::lang::tr("Date"),
                    arrow(SortBy::Changed)
                )),
            ];
            let current = [SortBy::Name, SortBy::Size, SortBy::Changed]
                .iter()
                .position(|b| *b == sort.0);
            if let Some(i) = crate::menu::segmented(ui, &cells, current) {
                let by = [SortBy::Name, SortBy::Size, SortBy::Changed][i];
                out.push((side, Command::Sort(by)));
            }
        };

        egui::MenuBar::new().ui(ui, |ui| {
            crate::menu::bar(ui, &crate::lang::tr("Local"), |ui| {
                side_menu(ui, Side::Local, out);
                #[cfg(windows)]
                {
                    crate::menu::separator(ui);
                    crate::iconset::submenu(ui, "Open", "Drive", |ui| {
                        for letter in 'C'..='Z' {
                            let root = format!("{letter}:\\");
                            if std::path::Path::new(&root).is_dir()
                                && crate::menu::Item::new("", root.clone()).show(ui).clicked()
                            {
                                out.push((Side::Local, Command::Go(root)));
                            }
                        }
                    });
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("Mark"), |ui| {
                if item(ui, "Select All", "Ctrl+A", true) {
                    out.push((active, Command::SelectAll));
                }
                if item(ui, "Invert Selection", "", true) {
                    out.push((active, Command::Invert));
                }
                if item(ui, "Clear Selection", "", selected > 0) {
                    out.push((active, Command::Clear));
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("Files"), |ui| {
                self.chosen_header(ui, active);
                let remote = active == Side::Remote;
                let mut menu = None;
                file_menu(
                    ui,
                    &mut menu,
                    FileMenu {
                        remote,
                        folder: false,
                        usable,
                        ready: ready && selected > 0,
                        one: selected == 1,
                        any: selected > 0,
                        resume: self.resume_done(active),
                    },
                );
                if let Some(command) = menu {
                    out.push((active, command));
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("Commands"), |ui| {
                if item(ui, "Open Terminal", "Ctrl+T", true) {
                    event = Some(ViewEvent::Terminal);
                }
                crate::iconset::toggle(
                    ui,
                    "Show Hidden Files",
                    "Show Hidden Files",
                    &mut self.hidden,
                );
                crate::menu::separator(ui);
                if crate::iconset::danger(ui, "Disconnect", "Disconnect", self.connection.is_some())
                    .clicked()
                {
                    self.disconnect();
                }
            });
            crate::menu::bar(ui, &crate::lang::tr("Remote"), |ui| {
                side_menu(ui, Side::Remote, out)
            });
        });

        // The tool bar: Upload | Download as one pair, then the other actions.
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let local = ready && !self.local.selected.is_empty();
            let remote = ready && !self.remote.selected.is_empty();
            if let Some(side) = transfer_pair(ui, active, local, remote) {
                out.push((side, Command::Copy));
            }
            ui.separator();
            let mut button = |ui: &mut egui::Ui,
                              key: &str,
                              text: &str,
                              enabled: bool,
                              danger: bool,
                              command: Command| {
                if crate::menu::tool_button(ui, key, &crate::lang::tr(text), enabled, danger)
                    .clicked()
                {
                    out.push((active, command));
                }
            };
            button(
                ui,
                "Rename",
                "Rename",
                usable && selected == 1,
                false,
                Command::Rename,
            );
            button(
                ui,
                "New Folder",
                "New Folder",
                usable,
                false,
                Command::NewFolder,
            );
            button(
                ui,
                "Delete",
                "Delete",
                usable && selected > 0,
                true,
                Command::Delete,
            );
            let remote = active == Side::Remote;
            button(
                ui,
                "Properties",
                "Properties",
                remote && ready && selected > 0,
                false,
                Command::Properties,
            );
            ui.separator();
            if crate::menu::tool_button(
                ui,
                "Open Terminal",
                &crate::lang::tr("Terminal"),
                true,
                false,
            )
            .clicked()
            {
                event = Some(ViewEvent::Terminal);
            }
            // The state of the connection, in the empty right part.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let phase = self.phase();
                if crate::menu::tool_button(
                    ui,
                    "Reconnect",
                    &crate::lang::tr("Reconnect"),
                    phase.can_reconnect(),
                    false,
                )
                .clicked()
                {
                    event = Some(ViewEvent::Reconnect);
                }
                crate::menu::chip_detail(
                    ui,
                    phase.color(),
                    &crate::lang::tr(phase.label()),
                    &self.audit_host,
                );
            });
        });
        event
    }

    /// One side as a card: blue for this computer (the client), amber for
    /// the server, so that the two are never mixed up.
    fn show_pane(&mut self, ui: &mut egui::Ui, side: Side, out: &mut Vec<(Side, Command)>) {
        let tint = side_color(side);
        let active = self.active == side;
        let v = ui.visuals().clone();
        let fill = ui
            .visuals()
            .window_fill
            .lerp_to_gamma(tint, if v.dark_mode { 0.06 } else { 0.05 });
        crate::theme::card(
            ui,
            Some(tint),
            fill,
            active,
            egui::Margin::symmetric(8, 6),
            |ui| {
                ui.set_width(ui.available_width());
                self.show_pane_inner(ui, side, out);
            },
        );
    }

    fn show_pane_inner(&mut self, ui: &mut egui::Ui, side: Side, out: &mut Vec<(Side, Command)>) {
        let hidden = self.hidden;
        let ready = self.ready();
        let usable = side == Side::Local || ready;
        let server = self.audit_host.clone();
        let whole = ui.available_rect_before_wrap();
        let resume_done = self.resume_done(side);
        let pane = self.pane_mut(side);

        let title = match side {
            Side::Local => "This computer",
            Side::Remote => "Server",
        };
        let tint = side_color(side);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(crate::lang::tr(title).to_uppercase())
                    .strong()
                    .small()
                    .color(tint),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                match side {
                    Side::Local => ui.weak(crate::lang::tr("client")),
                    Side::Remote => ui.weak(server),
                };
            });
        });
        ui.horizontal(|ui| {
            if side == Side::Local {
                drive_picker(ui, &pane.path, out);
            }
            if ui
                .button("⬆")
                .on_hover_text(crate::lang::tr("Parent folder"))
                .clicked()
            {
                out.push((side, Command::Parent));
            }
            if ui
                .button("🏠")
                .on_hover_text(crate::lang::tr("Home folder"))
                .clicked()
            {
                out.push((side, Command::Home));
            }
            if ui
                .button("⟳")
                .on_hover_text(crate::lang::tr("Refresh"))
                .clicked()
            {
                out.push((side, Command::Refresh));
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut pane.path)
                    .desired_width(ui.available_width().max(60.0)),
            );
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                out.push((side, Command::Go(pane.path.clone())));
            }
        });

        let order = pane.order(hidden);
        // Row 0 is "..", so item rows are shifted by one.
        let scroll_to = std::mem::take(&mut pane.scroll)
            .then(|| {
                let cursor = pane.cursor.as_ref()?;
                order.iter().position(|&i| &pane.items[i].name == cursor)
            })
            .flatten()
            .map(|row| row + 1);
        let height = ui.spacing().interact_size.y;
        let table_height = (ui.available_height() - 48.0).max(60.0);
        let remote = side == Side::Remote;

        let mut table = TableBuilder::new(ui)
            .id_salt(side)
            .striped(true)
            .sense(Sense::click_and_drag())
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::remainder().at_least(70.0).clip(true))
            .column(Column::initial(64.0).clip(true).resizable(true))
            .column(Column::initial(100.0).clip(true).resizable(true))
            .auto_shrink([false, false])
            .min_scrolled_height(0.0)
            .max_scroll_height(table_height);
        if remote {
            table = table.column(Column::initial(70.0).clip(true));
        }
        if let Some(row) = scroll_to {
            table = table.scroll_to_row(row, None);
        }

        let (sort, descending) = pane.sort;
        let mut clicked = None;
        let mut menu = None;
        table
            .header(height, |mut header| {
                let columns = [
                    ("Name", SortBy::Name),
                    ("Size", SortBy::Size),
                    ("Changed", SortBy::Changed),
                    ("Rights", SortBy::Rights),
                ];
                for (text, by) in columns.into_iter().take(if remote { 4 } else { 3 }) {
                    header.col(|ui| {
                        let arrow = match (sort == by, descending) {
                            (false, _) => "",
                            (true, false) => " ⏶",
                            (true, true) => " ⏷",
                        };
                        let text = egui::RichText::new(format!("{text}{arrow}")).strong();
                        if ui.add(egui::Button::new(text).frame(false)).clicked() {
                            out.push((side, Command::Sort(by)));
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(height, order.len() + 1, |mut row| {
                    let cell = |ui: &mut egui::Ui, text: String| {
                        ui.add(egui::Label::new(text).selectable(false).truncate());
                    };
                    let Some(n) = row.index().checked_sub(1) else {
                        row.col(|ui| cell(ui, "⬆ ..".into()));
                        for _ in 0..if remote { 3 } else { 2 } {
                            row.col(|_| {});
                        }
                        if row.response().double_clicked() {
                            out.push((side, Command::Parent));
                        }
                        return;
                    };
                    let entry = &pane.items[order[n]];
                    row.set_selected(pane.selected.contains(&entry.name));
                    let icon = if entry.is_dir { "📁" } else { "📄" };
                    row.col(|ui| cell(ui, format!("{icon} {}", entry.name)));
                    row.col(|ui| {
                        if !entry.is_dir {
                            cell(ui, size_text(entry.size));
                        }
                    });
                    row.col(|ui| cell(ui, date_text(entry.modified)));
                    if remote {
                        row.col(|ui| cell(ui, rights_text(entry.mode)));
                    }
                    let response = row.response();
                    if response.double_clicked() && entry.is_dir {
                        out.push((side, Command::Open(entry.name.clone())));
                    } else {
                        if response.clicked() {
                            clicked = Some((n, response.ctx.input(|i| i.modifiers)));
                        }
                        if response.double_clicked() {
                            out.push((side, Command::Edit));
                        }
                    }
                    if response.secondary_clicked() || response.drag_started() {
                        // Acting on an unselected row selects just that one.
                        if !pane.selected.contains(&entry.name) {
                            clicked = Some((n, Modifiers::NONE));
                        }
                    }
                    if response.drag_started() {
                        response.dnd_set_drag_payload(Dragged(side));
                    }
                    let one = pane.selected.len() <= 1;
                    let is_dir = entry.is_dir;
                    let (size, mode) = (entry.size, entry.mode);
                    let name = entry.name.clone();
                    response.context_menu(|ui| {
                        let rights = if remote {
                            format!(" · {}", rights_text(mode))
                        } else {
                            String::new()
                        };
                        let detail = if is_dir {
                            format!("{}{rights}", crate::lang::tr("folder"))
                        } else {
                            format!("{}{rights}", size_text(size))
                        };
                        let icon = if is_dir { "Open" } else { "Edit" };
                        crate::menu::header(ui, crate::menu::Mark::Icon(icon), &name, &detail);
                        let mut chosen = None;
                        file_menu(
                            ui,
                            &mut chosen,
                            FileMenu {
                                remote,
                                folder: is_dir,
                                usable,
                                ready,
                                one,
                                any: true,
                                resume: resume_done,
                            },
                        );
                        menu = match chosen {
                            Some(Command::Open(_)) => Some(Command::Open(name.clone())),
                            other => other.or(menu.take()),
                        };
                    });
                });
            });

        if let Some((row, modifiers)) = clicked {
            pane.select(&order, row, modifiers);
        }
        let summary = pane.summary();
        ui.weak(summary);
        if let Some(command) = menu {
            out.push((side, command));
        }

        let area = ui.interact(whole, ui.scope_id().with((side, "drop")), Sense::hover());
        if area.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
            self.active = side;
        }
        if area
            .dnd_hover_payload::<Dragged>()
            .is_some_and(|d| d.0 != side)
        {
            let stroke = ui.visuals().selection.stroke;
            ui.painter()
                .rect_stroke(whole, 4.0, stroke, egui::StrokeKind::Inside);
        }
        if let Some(from) = area.dnd_release_payload::<Dragged>()
            && from.0 == side.other()
        {
            out.push((from.0, Command::Copy));
        }
    }

    fn keys(&mut self, ctx: &egui::Context, out: &mut Vec<(Side, Command)>) -> Option<ViewEvent> {
        // Typing a path or an open menu keeps the keys; so does the editor.
        if self.editor.is_some() || ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
            return None;
        }
        // Otherwise Enter would also press whichever button has the focus.
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        let mut event = None;
        let side = self.active;
        let hidden = self.hidden;
        ctx.input_mut(|i| {
            let plain = Modifiers::NONE;
            for (modifiers, key, command) in [
                (plain, Key::F2, Command::Rename),
                (plain, Key::F3, Command::View),
                (plain, Key::F4, Command::Edit),
                (plain, Key::F5, Command::Copy),
                (plain, Key::F7, Command::NewFolder),
                (plain, Key::F8, Command::Delete),
                (plain, Key::Delete, Command::Delete),
                (plain, Key::F9, Command::Properties),
                (plain, Key::Backspace, Command::Parent),
                (Modifiers::COMMAND, Key::A, Command::SelectAll),
                (Modifiers::COMMAND, Key::R, Command::Refresh),
            ] {
                if i.consume_key(modifiers, key) {
                    out.push((side, command));
                }
            }
            if i.consume_key(Modifiers::COMMAND, Key::T) {
                event = Some(ViewEvent::Terminal);
            }
            if i.consume_key(plain, Key::Tab) {
                self.active = side.other();
            }
            let pane = match side {
                Side::Local => &mut self.local,
                Side::Remote => &mut self.remote,
            };
            for (key, down) in [(Key::ArrowDown, true), (Key::ArrowUp, false)] {
                // Shift first: egui ignores extra Shift when matching.
                for modifiers in [Modifiers::SHIFT, plain] {
                    if i.consume_key(modifiers, key) {
                        pane.step(&pane.order(hidden), down, modifiers);
                    }
                }
            }
            if i.consume_key(plain, Key::Enter)
                && let Some(item) = pane
                    .cursor
                    .as_ref()
                    .and_then(|c| pane.items.iter().find(|i| &i.name == c))
                && item.is_dir
            {
                out.push((side, Command::Open(item.name.clone())));
            }
        });
        event
    }

    fn status(&mut self, ui: &mut egui::Ui, out: &mut Vec<(Side, Command)>) {
        if self.sudo {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "The server side runs as root (sudo). Remote > Stop using sudo ends it.",
            );
        }
        let mut cmd = None;
        if let Some(t) = &self.transfer {
            cmd = if t.is_running() {
                transfer_panel(ui, t)
            } else {
                summary_card(ui, t, self.show_history)
            };
        } else if let Some((name, done, total)) = &self.progress {
            ui.horizontal(|ui| {
                if ui.button(crate::lang::tr("Cancel")).clicked()
                    && let Some(c) = &self.connection
                {
                    c.cancel.store(true, Ordering::Relaxed);
                }
                let more = self.rate.text(total.saturating_sub(*done));
                let bar = if *total == 0 {
                    egui::ProgressBar::new(0.0).text(name.as_str())
                } else {
                    egui::ProgressBar::new(*done as f32 / *total as f32).text(format!(
                        "{name}  {} / {}  {more}",
                        size_text(*done),
                        size_text(*total)
                    ))
                };
                ui.add(bar);
            });
        } else if self.failed {
            ui.colored_label(ui.visuals().error_fg_color, &self.message);
        } else if !self.message.is_empty()
            && !matches!(self.message.as_str(), "Disconnected" | "Connecting…")
        {
            ui.label(&self.message);
        }
        if self.transfer.is_none() && !self.saved.is_empty() {
            cmd = saved_panel(ui, &self.saved, self.ready()).or(cmd);
        }
        if (self.show_history || self.transfer.is_none()) && !self.history.is_empty() {
            // A small log of what happened, scrolled to the newest line.
            egui::ScrollArea::vertical()
                .id_salt("transfer log")
                .max_height(46.0)
                .stick_to_bottom(true)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for line in &self.history {
                        ui.add(
                            egui::Label::new(egui::RichText::new(line).small().weak()).truncate(),
                        );
                    }
                });
        }
        if let Some(cmd) = cmd {
            self.transfer_cmd(cmd);
        }
        // The function keys, drawn as keycaps.
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (key, text, command) in [
                ("F2", "Rename", Command::Rename),
                ("F3", "View", Command::View),
                ("F4", "Edit", Command::Edit),
                ("F5", "Copy", Command::Copy),
                ("F7", "New Folder", Command::NewFolder),
                ("F8", "Delete", Command::Delete),
                ("F9", "Properties", Command::Properties),
            ] {
                if crate::menu::key_hint(ui, key, &crate::lang::tr(text), false).clicked() {
                    out.push((self.active, command));
                }
            }
            let font = egui::TextStyle::Small.resolve(ui.style());
            let (rect, _) = ui.allocate_exact_size(egui::vec2(34.0, 22.0), Sense::hover());
            crate::menu::keycap(ui, rect.shrink2(egui::vec2(2.0, 2.0)), "Tab", &font, true);
            ui.weak(crate::lang::tr("switch side"));
        });
    }

    /// Carries out a click of the Transfers panel.
    fn transfer_cmd(&mut self, cmd: TransferCmd) {
        match cmd {
            TransferCmd::Pause => {
                if let (Some(t), Some(c)) = (&mut self.transfer, &self.connection) {
                    t.paused = !t.paused;
                    c.pause.store(t.paused, Ordering::Relaxed);
                }
            }
            TransferCmd::Cancel => {
                if let Some(c) = &self.connection {
                    c.pause.store(false, Ordering::Relaxed);
                    c.cancel.store(true, Ordering::Relaxed);
                }
            }
            TransferCmd::SkipFile => {
                if let Some(c) = &self.connection {
                    c.skip.store(true, Ordering::Relaxed);
                }
            }
            TransferCmd::Fold => {
                if let Some(t) = &mut self.transfer {
                    t.folded = !t.folded;
                }
            }
            TransferCmd::Close => {
                self.transfer = None;
                self.show_history = false;
            }
            TransferCmd::History => self.show_history = !self.show_history,
            TransferCmd::Again(items) => {
                if self.ready()
                    && let Some(request) = Self::again(&items)
                {
                    self.send(request);
                }
            }
            TransferCmd::Sudo(items) => {
                self.prompt = Some(Prompt::Sudo {
                    password: Zeroizing::default(),
                    retry: Self::again(&items),
                });
            }
            TransferCmd::Forget(items) => {
                let host = self.audit_host.clone();
                self.change_saved(|store| {
                    for (_, local, remote) in &items {
                        store.forget(&host, local, remote);
                    }
                });
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, enabled: bool) -> Option<ViewEvent> {
        self.poll();
        if !self.watches.is_empty() {
            // The other programs save without telling the window.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(600));
        }
        // Files dragged from the desktop are uploaded.
        let dropped: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        let mut commands = Vec::new();
        let mut event = None;
        if enabled && self.prompt.is_none() {
            self.upload(dropped);
            event = self.keys(ui.ctx(), &mut commands);
        }

        egui::Panel::top("sftp menu").show(ui, |ui| {
            event = self.menus(ui, &mut commands).or(event.take());
            ui.add_space(2.0);
        });
        egui::Panel::bottom("sftp status").show(ui, |ui| self.status(ui, &mut commands));
        egui::CentralPanel::default().show(ui, |ui| {
            ui.columns(2, |columns| {
                self.show_pane(&mut columns[0], Side::Local, &mut commands);
                self.show_pane(&mut columns[1], Side::Remote, &mut commands);
            });
        });

        if self.prompt.is_none() && self.editor.is_none() {
            for (side, command) in commands {
                self.run(side, command);
            }
        }
        if enabled {
            self.show_prompt(ui.ctx());
            self.show_editor(ui.ctx());
        }
        event.or_else(|| self.event.take())
    }

    fn rename_local(&mut self, from: &str, name: &str) -> std::io::Result<()> {
        let to = self.local_dir.join(name);
        // `rename` would silently replace another file.
        let same = std::fs::canonicalize(&to).ok() == std::fs::canonicalize(from).ok();
        if to.symlink_metadata().is_ok() && !same {
            return Err(std::io::Error::other("that name is already used"));
        }
        std::fs::rename(from, to)
    }

    /// Carries out the confirmed prompt. `false` keeps it open.
    fn confirm(&mut self, prompt: &Prompt) -> bool {
        let local = match prompt {
            Prompt::NewFolder(side, name) => {
                if !plain_name(name) {
                    return false;
                }
                match side {
                    Side::Local => std::fs::create_dir(self.local_dir.join(name.trim()))
                        .map_err(|e| e.to_string()),
                    Side::Remote => {
                        let path = sftp::join(&self.remote_dir, name.trim());
                        self.send(Request::Mkdir(path));
                        return true;
                    }
                }
            }
            Prompt::Rename { side, from, name } => {
                if !plain_name(name) {
                    return false;
                }
                match side {
                    Side::Local => self
                        .rename_local(from, name.trim())
                        .map_err(|e| e.to_string()),
                    Side::Remote => {
                        let to = sftp::join(&sftp::parent(from), name.trim());
                        self.send(Request::Rename(from.clone(), to));
                        return true;
                    }
                }
            }
            Prompt::Delete(Side::Local, paths) => {
                trash::delete_all(paths).map_err(|e| e.to_string())
            }
            Prompt::Delete(Side::Remote, paths) => {
                self.send(Request::Delete(paths.clone()));
                return true;
            }
            Prompt::Overwrite {
                request,
                skip,
                resume,
                ..
            } => {
                let mut request = request.clone();
                match &mut request {
                    Request::Upload {
                        skip: s, resume: r, ..
                    }
                    | Request::Download {
                        skip: s, resume: r, ..
                    } => {
                        s.extend(skip.iter().cloned());
                        r.extend(resume.iter().cloned());
                    }
                    _ => {}
                }
                self.send(request);
                return true;
            }
            Prompt::Properties { paths, mode, .. } => {
                self.send(Request::Chmod(paths.clone(), *mode));
                return true;
            }
            Prompt::Sudo { password, retry } => {
                self.event = Some(ViewEvent::Sudo {
                    password: Some(password.clone()),
                    retry: retry.clone(),
                });
                return true;
            }
        };
        self.read_local(self.local_dir.clone());
        if let Err(e) = local {
            self.fail(e);
        }
        true
    }

    /// Asks about the files that are there already, one at a time: keep
    /// which one? Both are shown with their size and date.
    fn show_overwrite(&mut self, ctx: &egui::Context, mut prompt: Prompt) {
        let Prompt::Overwrite {
            conflicts,
            upload,
            skip,
            resume,
            decided,
            all,
            ..
        } = &mut prompt
        else {
            return;
        };
        let Some(conflict) = conflicts.get(*decided).cloned() else {
            self.confirm(&prompt);
            return;
        };
        let left = conflicts.len() - *decided;
        #[derive(PartialEq)]
        enum Answer {
            Overwrite,
            Resume,
            Skip,
            Cancel,
        }
        let mut answer = None;
        let warn = ctx.global_style().visuals.warn_fg_color;
        let modal = egui::Modal::new(egui::Id::unique("sftp overwrite")).show(ctx, |ui| {
            ui.set_width(470.0);
            let top = ui.max_rect();
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    top.min - egui::vec2(0.0, 6.0),
                    egui::vec2(top.width(), 2.0),
                ),
                1.0,
                warn,
            );
            ui.label(
                egui::RichText::new(format!(
                    "⚠ {}",
                    crate::lang::tr(match (*upload, conflict.folder) {
                        (true, false) => "The file is already on the server",
                        (false, false) => "The file is already on this computer",
                        (true, true) => "The folder is already on the server",
                        (false, true) => "The folder is already on this computer",
                    })
                ))
                .heading()
                .strong(),
            );
            ui.weak(format!(
                "{} — {}",
                conflict.name,
                crate::lang::tr(if conflict.folder {
                    "Overwrite puts the files into it and replaces the ones of the same name."
                } else {
                    "which one stays?"
                })
            ));
            ui.add_space(6.0);
            let newer_here = conflict.local.1 > conflict.remote.1;
            let newer_there = conflict.remote.1 > conflict.local.1;
            ui.columns(2, |cols| {
                let sides = [
                    ("This computer", conflict.local, newer_here),
                    ("Server", conflict.remote, newer_there),
                ];
                for (ui, (title, (size, time), newer)) in cols.iter_mut().zip(sides) {
                    let green = egui::Color32::from_rgb(0x3f, 0xb9, 0x50);
                    let v = ui.visuals().clone();
                    egui::Frame::new()
                        .fill(if newer {
                            green.gamma_multiply(0.12)
                        } else {
                            v.faint_bg_color
                        })
                        .stroke(egui::Stroke::new(
                            1.0,
                            if newer {
                                green.gamma_multiply(0.8)
                            } else {
                                v.widgets.noninteractive.bg_stroke.color
                            },
                        ))
                        .corner_radius(6)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let mut head = crate::lang::tr(title).to_uppercase();
                            if newer {
                                head += &format!(" · {}", crate::lang::tr("newer").to_uppercase());
                            }
                            ui.label(egui::RichText::new(head).small().strong().color(if newer {
                                green
                            } else {
                                v.text_color()
                            }));
                            if !conflict.folder {
                                ui.label(size_text(size));
                            }
                            ui.label(date_text(time));
                        });
                }
            });
            ui.add_space(4.0);
            if left > 1 {
                crate::menu::check(ui,
                    all,
                    format!(
                        "{} ({})",
                        crate::lang::tr("The same answer for the other files"),
                        left - 1
                    ),
                );
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let overwrite = egui::Button::new(
                    egui::RichText::new(crate::lang::tr("Overwrite"))
                        .strong()
                        .color(egui::Color32::WHITE),
                )
                .fill(crate::menu::ACCENT);
                if ui.add(overwrite).clicked() {
                    answer = Some(Answer::Overwrite);
                }
                // A file on the other side that is shorter than this one may be
                // a copy that was cut off: go on from where it stopped.
                let (mine, theirs) = if *upload {
                    (conflict.local.0, conflict.remote.0)
                } else {
                    (conflict.remote.0, conflict.local.0)
                };
                if !conflict.folder
                    && theirs > 0
                    && theirs < mine
                    && ui
                        .button(crate::lang::tr("Resume"))
                        .on_hover_text(crate::lang::tr(
                            "Goes on from where the copy stopped; starts again if the end does not match.",
                        ))
                        .clicked()
                {
                    answer = Some(Answer::Resume);
                }
                if ui.button(crate::lang::tr("Skip")).clicked() {
                    answer = Some(Answer::Skip);
                }
                if conflicts.len() > 1 {
                    ui.weak(format!("{} / {}", *decided + 1, conflicts.len()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(crate::lang::tr("Cancel")).clicked() {
                        answer = Some(Answer::Cancel);
                    }
                });
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(Answer::Cancel);
        }
        match answer {
            None => {}
            Some(Answer::Cancel) => return,
            Some(answer) => {
                let upto = if *all { conflicts.len() } else { *decided + 1 };
                if answer == Answer::Skip {
                    skip.extend(conflicts[*decided..upto].iter().map(|c| c.name.clone()));
                }
                if answer == Answer::Resume {
                    resume.extend(conflicts[*decided..upto].iter().map(|c| c.name.clone()));
                }
                *decided = upto;
            }
        }
        if *decided >= conflicts.len() {
            self.confirm(&prompt);
        } else {
            self.prompt = Some(prompt);
        }
    }

    fn show_prompt(&mut self, ctx: &egui::Context) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        if matches!(prompt, Prompt::Overwrite { .. }) {
            self.show_overwrite(ctx, prompt);
            return;
        }
        let mut keep = true;
        let mut accepted = false;
        let modal = egui::Modal::new(egui::Id::unique("sftp prompt")).show(ctx, |ui| {
            ui.set_width(340.0);
            let names = |ui: &mut egui::Ui, names: &[String]| {
                egui::ScrollArea::vertical()
                    .max_height(150.0)
                    .show(ui, |ui| {
                        for name in names {
                            ui.monospace(name);
                        }
                    });
            };
            let mut typed = false;
            let ok_label = match &mut prompt {
                Prompt::NewFolder(side, name) => {
                    ui.label(match side {
                        Side::Local => "Name of the new folder on this computer",
                        Side::Remote => "Name of the new folder on the server",
                    });
                    ui.text_edit_singleline(name).request_focus();
                    typed = true;
                    "Create"
                }
                Prompt::Rename { name, .. } => {
                    ui.label(crate::lang::tr("New name"));
                    ui.text_edit_singleline(name).request_focus();
                    typed = true;
                    "Rename"
                }
                Prompt::Delete(Side::Local, paths) => {
                    ui.label(format!("Move {} item(s) to the recycle bin?", paths.len()));
                    names(ui, paths);
                    "Move to Recycle Bin"
                }
                Prompt::Delete(Side::Remote, paths) => {
                    ui.label(format!(
                        "Delete {} item(s) on the server? Folders go with everything \
                         in them. This cannot be undone.",
                        paths.len()
                    ));
                    names(ui, paths);
                    "Delete"
                }
                // Shown by `show_overwrite`.
                Prompt::Overwrite { .. } => "Overwrite",
                Prompt::Properties { paths, mode, octal } => {
                    ui.label(format!("Permissions of {} item(s)", paths.len()));
                    names(ui, paths);
                    let before = *mode;
                    egui::Grid::new("rights").num_columns(4).show(ui, |ui| {
                        for (who, shift) in [("Owner", 6), ("Group", 3), ("Others", 0)] {
                            ui.label(who);
                            for (what, bit) in [("Read", 4), ("Write", 2), ("Execute", 1)] {
                                let bit = bit << shift;
                                let mut on = *mode & bit != 0;
                                if crate::menu::check(ui, &mut on, what).changed() {
                                    *mode ^= bit;
                                }
                            }
                            ui.end_row();
                        }
                    });
                    if *mode != before {
                        *octal = format!("{mode:04o}");
                    }
                    ui.horizontal(|ui| {
                        ui.label(crate::lang::tr("Octal"));
                        let field = egui::TextEdit::singleline(octal).desired_width(60.0);
                        if ui.add(field).changed()
                            && let Ok(value) = u32::from_str_radix(octal, 8)
                            && value <= 0o7777
                        {
                            *mode = value;
                        }
                    });
                    ui.weak(crate::lang::tr("The contents of folders are not changed."));
                    "Apply"
                }
                Prompt::Sudo { password, retry } => {
                    ui.label(if retry.is_some() {
                        "The server refused this. Serve the files through sudo (as root) \
                         and try again?"
                    } else {
                        "Serve the files through sudo (as root) from now on?"
                    });
                    ui.add_space(4.0);
                    ui.label(crate::lang::tr(
                        "Password of sudo (leave empty if it needs none)",
                    ));
                    ui.add(
                        egui::TextEdit::singleline(&mut **password)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    )
                    .request_focus();
                    ui.weak(crate::lang::tr(
                        "It stays in memory and goes only to this server.",
                    ));
                    typed = true;
                    "Use sudo"
                }
            };
            ui.horizontal(|ui| {
                // Enter never confirms a deletion or an overwrite.
                let enter = typed && ui.input(|i| i.key_pressed(Key::Enter));
                accepted = ui.button(ok_label).clicked() || enter;
                if ui.button(crate::lang::tr("Cancel")).clicked() {
                    keep = false;
                }
            });
        });
        if accepted && self.confirm(&prompt) {
            return;
        }
        // `confirm` may have failed; Escape and Cancel close the prompt.
        if keep && !modal.should_close() {
            self.prompt = Some(prompt);
        }
    }
}

/// What the menu of files may offer.
struct FileMenu {
    remote: bool,
    folder: bool,
    /// The side can be used now.
    usable: bool,
    /// A copy to the other side can start.
    ready: bool,
    /// Exactly one item is chosen.
    one: bool,
    any: bool,
    /// Bytes of a cut-off copy on the other side, to go on from.
    resume: Option<u64>,
}

/// The entries of the Files menu and of the right-click menu of a file or
/// a folder, in sections: Transfer, Open, Change.
fn file_menu(ui: &mut egui::Ui, menu: &mut Option<Command>, m: FileMenu) {
    let copy = if m.remote { "Download" } else { "Upload" };
    let main = |ui: &mut egui::Ui, key: &str, text: &str, keys: &str, enabled: bool| {
        crate::menu::Item::new(key, crate::lang::tr(text))
            .enabled(enabled)
            .keys(keys)
            .main()
            .show(ui)
            .clicked()
    };
    if m.folder {
        if crate::menu::Item::new("Open", crate::lang::tr("Open"))
            .enabled(m.usable)
            .keys("Enter")
            .show(ui)
            .clicked()
        {
            *menu = Some(Command::Open(String::new()));
        }
        if main(ui, copy, copy, "F5", m.ready) {
            *menu = Some(Command::Copy);
        }
    } else {
        crate::menu::section(ui, "Transfer");
        if main(ui, copy, copy, "F5", m.ready) {
            *menu = Some(Command::Copy);
        }
        if let Some(done) = m.resume
            && crate::menu::Item::new(
                "Resume",
                format!(
                    "{} {copy} ({} done)",
                    crate::lang::tr("Resume"),
                    size_text(done)
                ),
            )
            .enabled(m.ready)
            .show(ui)
            .clicked()
        {
            *menu = Some(Command::CopyResume);
        }
        crate::menu::separator(ui);
        crate::menu::section(ui, "Open");
        if item(ui, "View", "F3", m.usable && m.one) {
            *menu = Some(Command::View);
        }
        if item(ui, "Edit", "F4", m.usable && m.one) {
            *menu = Some(Command::Edit);
        }
        if item(ui, "Edit in built-in editor", "", m.usable && m.one) {
            *menu = Some(Command::EditBuiltin);
        }
        if item(ui, "Open with…", "", m.usable && m.any) {
            *menu = Some(Command::OpenWith);
        }
    }
    crate::menu::separator(ui);
    if !m.folder {
        crate::menu::section(ui, "Change");
    }
    if item(ui, "Rename", "F2", m.usable && m.one) {
        *menu = Some(Command::Rename);
    }
    if item(ui, "New Folder", "F7", m.usable) {
        *menu = Some(Command::NewFolder);
    }
    if m.remote && item(ui, "Properties", "F9", m.ready && m.any) {
        *menu = Some(Command::Properties);
    }
    if crate::menu::Item::new("Delete", crate::lang::tr("Delete"))
        .enabled(m.usable && m.any)
        .keys("F8")
        .danger()
        .show(ui)
        .clicked()
    {
        *menu = Some(Command::Delete);
    }
}

/// Upload and Download side by side as one control; the side in use is
/// in the accent colour with its F5 key. Gives the side to copy from.
fn transfer_pair(ui: &mut egui::Ui, active: Side, local: bool, remote: bool) -> Option<Side> {
    let mut chosen = None;
    let v = ui.visuals().clone();
    let line = v.widgets.noninteractive.bg_stroke.color;
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, line))
        .corner_radius(7)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (side, key, text, enabled) in [
                (Side::Local, "Upload", "Upload", local),
                (Side::Remote, "Download", "Download", remote),
            ] {
                let on = active == side;
                let label = crate::lang::tr(text);
                let mut rich = egui::RichText::new(label);
                if on {
                    rich = rich.strong().color(egui::Color32::WHITE);
                }
                let mut button = match crate::iconset::menu_icon(ui, key, enabled) {
                    Some(image) => egui::Button::image_and_text(image, rich),
                    None => egui::Button::new(rich),
                };
                if on {
                    button = button.fill(crate::menu::ACCENT).shortcut_text(
                        egui::RichText::new("F5")
                            .small()
                            .color(egui::Color32::WHITE),
                    );
                } else {
                    button = button.frame(false);
                }
                let radius = match side {
                    Side::Local => egui::CornerRadius {
                        nw: 6,
                        sw: 6,
                        ne: 0,
                        se: 0,
                    },
                    Side::Remote => egui::CornerRadius {
                        nw: 0,
                        sw: 0,
                        ne: 6,
                        se: 6,
                    },
                };
                let button = button.corner_radius(radius).min_size(egui::vec2(0.0, 26.0));
                if ui.add_enabled(enabled, button).clicked() {
                    chosen = Some(side);
                }
            }
        });
    chosen
}

/// A click in the Transfers panel.
enum TransferCmd {
    Pause,
    Cancel,
    SkipFile,
    Fold,
    /// Put the summary away.
    Close,
    History,
    /// Move these again: resume what was cut off, or try a failed one again.
    Again(Vec<(bool, PathBuf, String)>),
    /// The same, with the files served through sudo.
    Sudo(Vec<(bool, PathBuf, String)>),
    /// Drop these from the list of files to resume.
    Forget(Vec<(bool, PathBuf, String)>),
}

const GREEN: egui::Color32 = egui::Color32::from_rgb(0x3f, 0xb9, 0x50);
const RED: egui::Color32 = egui::Color32::from_rgb(0xe5, 0x48, 0x4d);
const ORANGE: egui::Color32 = egui::Color32::from_rgb(0xf0, 0xa0, 0x30);

/// A rounded card with the accent line on top.
fn card<R>(
    ui: &mut egui::Ui,
    fill: Option<egui::Color32>,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let v = ui.visuals().clone();
    let inner = egui::Frame::new()
        .fill(fill.unwrap_or(v.faint_bg_color))
        .stroke(egui::Stroke::new(
            1.0,
            v.widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
    inner.inner
}

/// A wide progress bar, blue to teal, with moving stripes while it runs.
fn big_bar(ui: &mut egui::Ui, fraction: f32, height: f32, moving: bool) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let painter = ui.painter();
    let radius = egui::CornerRadius::same((height / 2.0) as u8);
    painter.rect_filled(rect, radius, ui.visuals().extreme_bg_color);
    let filled = egui::Rect::from_min_size(
        rect.min,
        egui::vec2(
            (rect.width() * fraction.clamp(0.0, 1.0)).max(height),
            height,
        ),
    );
    if fraction <= 0.0 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    for (i, (x, color)) in [
        (filled.left(), crate::menu::ACCENT),
        (filled.right(), crate::menu::TEAL),
    ]
    .into_iter()
    .enumerate()
    {
        mesh.colored_vertex(egui::pos2(x, filled.top()), color);
        mesh.colored_vertex(egui::pos2(x, filled.bottom()), color);
        if i == 1 {
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
        }
    }
    let clip = painter
        .clip_rect()
        .intersect(filled.shrink2(egui::vec2(height / 2.0 - 1.0, 0.0)));
    let round = painter.with_clip_rect(clip);
    round.add(egui::Shape::mesh(mesh.clone()));
    // Round ends.
    painter.circle_filled(
        egui::pos2(filled.left() + height / 2.0, filled.center().y),
        height / 2.0,
        crate::menu::ACCENT,
    );
    painter.circle_filled(
        egui::pos2(filled.right() - height / 2.0, filled.center().y),
        height / 2.0,
        crate::menu::TEAL,
    );
    if moving {
        let t = ui.input(|i| i.time) as f32;
        let step = 12.0;
        let shift = (t * 18.0) % step;
        let stripes = painter.with_clip_rect(clip);
        let mut x = filled.left() - height + shift;
        while x < filled.right() {
            stripes.line_segment(
                [
                    egui::pos2(x, filled.bottom()),
                    egui::pos2(x + height, filled.top()),
                ],
                egui::Stroke::new(3.0, egui::Color32::from_white_alpha(28)),
            );
            x += step;
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
    }
}

/// The mark in front of a line: done, moving, waiting, failed, stopped.
fn state_mark(ui: &mut egui::Ui, state: State) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), Sense::hover());
    let c = rect.center();
    let painter = ui.painter();
    let weak = ui.visuals().weak_text_color();
    match state {
        State::Done => {
            painter.circle_filled(c, 8.0, GREEN);
            let s = egui::Stroke::new(1.8, egui::Color32::WHITE);
            painter.line_segment([c + egui::vec2(-3.5, 0.0), c + egui::vec2(-1.0, 2.8)], s);
            painter.line_segment([c + egui::vec2(-1.0, 2.8), c + egui::vec2(3.8, -2.8)], s);
        }
        State::Running => {
            let t = ui.input(|i| i.time) as f32 * 5.0;
            let points: Vec<egui::Pos2> = (0..=18)
                .map(|k| {
                    let a = t + k as f32 * 0.28;
                    c + egui::vec2(a.cos(), a.sin()) * 7.0
                })
                .collect();
            painter.add(egui::Shape::line(
                points,
                egui::Stroke::new(2.0, crate::menu::ACCENT),
            ));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        State::Queued => {
            for k in 0..12 {
                let a = k as f32 * std::f32::consts::TAU / 12.0;
                painter.circle_filled(c + egui::vec2(a.cos(), a.sin()) * 7.0, 0.9, weak);
            }
        }
        State::Failed => {
            painter.circle_filled(c, 8.0, RED);
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                "!",
                egui::FontId::proportional(12.0),
                egui::Color32::WHITE,
            );
        }
        State::Skipped | State::Interrupted => {
            painter.circle_stroke(c, 7.5, egui::Stroke::new(1.5, ORANGE));
            let s = egui::Stroke::new(2.0, ORANGE);
            painter.line_segment([c + egui::vec2(-2.0, -3.5), c + egui::vec2(-2.0, 3.5)], s);
            painter.line_segment([c + egui::vec2(2.0, -3.5), c + egui::vec2(2.0, 3.5)], s);
        }
    }
}

/// The arrow in a box in front of the file being moved.
fn direction_box(ui: &mut egui::Ui, upload: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(42.0, 42.0), Sense::hover());
    let color = if upload { GREEN } else { crate::menu::ACCENT };
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, color.gamma_multiply(0.18));
    let c = rect.center();
    let (tip, tail, head) = if upload {
        (c + egui::vec2(0.0, -10.0), c + egui::vec2(0.0, 10.0), 1.0)
    } else {
        (c + egui::vec2(0.0, 10.0), c + egui::vec2(0.0, -10.0), -1.0)
    };
    painter.line_segment(
        [tail, tip + egui::vec2(0.0, 4.0 * head)],
        egui::Stroke::new(4.0, color),
    );
    painter.add(egui::Shape::convex_polygon(
        vec![
            tip,
            tip + egui::vec2(-8.0, 8.0 * head),
            tip + egui::vec2(8.0, 8.0 * head),
        ],
        color,
        egui::Stroke::NONE,
    ));
}

/// The upload or download going on: the file now with a big bar, its speed
/// and time left, then each file with its state.
fn transfer_panel(ui: &mut egui::Ui, t: &Transfer) -> Option<TransferCmd> {
    let mut cmd = None;
    let (done, all) = t.counts();
    card(ui, None, |ui| {
        let top = ui.max_rect();
        let line = egui::Rect::from_min_max(
            egui::pos2(top.left() - 2.0, top.top() - 9.0),
            egui::pos2(top.right() + 2.0, top.top() - 7.0),
        );
        let mut mesh = egui::Mesh::default();
        for (x, color) in [
            (line.left(), crate::menu::ACCENT),
            (line.right(), crate::menu::TEAL),
        ] {
            mesh.colored_vertex(egui::pos2(x, line.top()), color);
            mesh.colored_vertex(egui::pos2(x, line.bottom()), color);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 2, 3);
        ui.painter().add(egui::Shape::mesh(mesh));

        ui.horizontal(|ui| {
            crate::menu::section_label(ui, "Transfers");
            let way = crate::lang::tr(if t.upload {
                "uploading to {server}"
            } else {
                "downloading from {server}"
            })
            .replace("{server}", &t.server);
            ui.label(format!(
                "{done} / {all} {} · {} / {} · {way}",
                crate::lang::tr("files"),
                size_text(t.done_bytes()),
                size_text(t.total_bytes()),
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let fold = if t.folded { "▲ Show" } else { "▼ Hide" };
                if ui.button(crate::lang::tr(fold)).clicked() {
                    cmd = Some(TransferCmd::Fold);
                }
                let cancel = egui::Button::new(
                    egui::RichText::new(format!("× {}", crate::lang::tr("Cancel"))).color(RED),
                )
                .fill(RED.gamma_multiply(0.12))
                .stroke(egui::Stroke::new(1.0, RED.gamma_multiply(0.5)));
                if ui
                    .add(cancel)
                    .on_hover_text(crate::lang::tr(
                        "What is not through yet is kept, to resume later",
                    ))
                    .clicked()
                {
                    cmd = Some(TransferCmd::Cancel);
                }
                let pause = if t.paused { "▶ Resume" } else { "⏸ Pause" };
                if ui.button(crate::lang::tr(pause)).clicked() {
                    cmd = Some(TransferCmd::Pause);
                }
            });
        });
        ui.add_space(4.0);
        // The file being moved now.
        egui::Frame::new()
            .fill(ui.visuals().panel_fill)
            .stroke(egui::Stroke::new(
                1.0,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    direction_box(ui, t.upload);
                    let percent = format!("{:.0}%", t.fraction() * 100.0);
                    let big = egui::RichText::new(percent).size(26.0).strong();
                    let percent_width = 74.0;
                    ui.vertical(|ui| {
                        ui.set_width((ui.available_width() - percent_width).max(120.0));
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(t.current_name()).strong());
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!("{} → {}", t.from, t.to))
                                        .small()
                                        .weak(),
                                )
                                .truncate(),
                            );
                        });
                        big_bar(ui, t.fraction(), 10.0, !t.paused);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 16.0;
                            if let Some((done, size)) = t.current_file() {
                                ui.label(format!("{} / {}", size_text(done), size_text(size)));
                            }
                            let speed = if t.paused {
                                crate::lang::tr("Paused")
                            } else if t.speed >= 1.0 {
                                format!("{}/s", size_text(t.speed as u64))
                            } else {
                                "…".into()
                            };
                            ui.label(format!("{} {speed}", crate::lang::tr("Speed")));
                            if let Some(eta) = t.eta() {
                                ui.label(format!(
                                    "{} {}",
                                    crate::lang::tr("Time left"),
                                    duration_text(eta)
                                ));
                            }
                            ui.weak(format!("{} {}", crate::lang::tr("Started"), t.started_at));
                        });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(big);
                    });
                });
            });
        if !t.folded {
            ui.add_space(4.0);
            cmd = rows_list(ui, t).or(cmd.take());
        }
    });
    cmd
}

/// Each file of a transfer with its state.
fn rows_list(ui: &mut egui::Ui, t: &Transfer) -> Option<TransferCmd> {
    let mut cmd = None;
    egui::ScrollArea::vertical()
        .id_salt("transfer rows")
        .max_height(116.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (n, row) in t.rows.iter().enumerate() {
                let fill = if n % 2 == 1 {
                    ui.visuals().panel_fill.gamma_multiply(0.6)
                } else {
                    egui::Color32::TRANSPARENT
                };
                egui::Frame::new()
                    .fill(fill)
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_width(ui.available_width());
                            if row.child {
                                ui.add_space(14.0);
                            }
                            state_mark(ui, row.state);
                            let mut name = egui::RichText::new(&row.name);
                            if row.state == State::Failed {
                                name = name.color(RED);
                            }
                            let width = ui.available_width();
                            let left = egui::Layout::left_to_right(egui::Align::Center);
                            ui.allocate_ui_with_layout(egui::vec2(width * 0.42, 20.0), left, |ui| {
                                ui.set_width(width * 0.42);
                                ui.add(egui::Label::new(name).truncate());
                            });
                            let size = row.size.map(size_text).unwrap_or_default();
                            let right = egui::Layout::right_to_left(egui::Align::Center);
                            ui.allocate_ui_with_layout(egui::vec2(80.0, 20.0), right, |ui| {
                                ui.set_width(80.0);
                                ui.weak(size);
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let item = vec![(t.upload, row.local.clone(), row.remote.clone())];
                                match row.state {
                                    State::Done => {
                                        let took = row.took.map_or(0, |d| d.as_secs());
                                        let what = if row.folder {
                                            format!("{} {}", row.files_done, crate::lang::tr("files"))
                                        } else {
                                            crate::lang::tr("Done")
                                        };
                                        ui.weak(format!("{what} · {}", duration_text(took)));
                                    }
                                    State::Running => {
                                        if ui
                                            .small_button(crate::lang::tr("Skip"))
                                            .on_hover_text(crate::lang::tr(
                                                "Leave this file for now and go on with the next one; it can be resumed later",
                                            ))
                                            .clicked()
                                        {
                                            cmd = Some(TransferCmd::SkipFile);
                                        }
                                        if row.folder {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&row.current).small().weak(),
                                                )
                                                .truncate(),
                                            );
                                        } else {
                                            ui.label(format!("{:.0}%", row.fraction() * 100.0));
                                            ui.add(
                                                egui::ProgressBar::new(row.fraction())
                                                    .desired_width(110.0)
                                                    .desired_height(6.0),
                                            );
                                        }
                                    }
                                    State::Queued => {
                                        ui.weak(crate::lang::tr("Queued"));
                                    }
                                    State::Skipped | State::Interrupted => {
                                        let word = if row.state == State::Skipped {
                                            "Skipped"
                                        } else {
                                            "Interrupted"
                                        };
                                        ui.weak(format!(
                                            "{} · {:.0}%",
                                            crate::lang::tr(word),
                                            row.fraction() * 100.0
                                        ));
                                    }
                                    State::Failed => {
                                        let short = row.error.lines().next().unwrap_or_default();
                                        if denied(&row.error) {
                                            if ui.link(crate::lang::tr("retry with sudo")).clicked() {
                                                cmd = Some(TransferCmd::Sudo(item));
                                            }
                                            ui.weak(format!("{} ·", crate::lang::tr("Permission denied")));
                                        } else {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(short).small().weak(),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&row.error);
                                        }
                                    }
                                }
                            });
                        });
                    });
            }
        });
    cmd
}

/// After a transfer: a green card with how it went (orange with errors).
fn summary_card(ui: &mut egui::Ui, t: &Transfer, history: bool) -> Option<TransferCmd> {
    let mut cmd = None;
    let (done, all) = t.counts();
    let errors = t.errors();
    let left: Vec<(bool, PathBuf, String)> = t
        .rows
        .iter()
        .filter(|r| r.state.resumable() || r.state == State::Failed)
        .map(|r| (t.upload, r.local.clone(), r.remote.clone()))
        .collect();
    let color = if done == all { GREEN } else { ORANGE };
    card(ui, Some(color.gamma_multiply(0.12)), |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 16.0, color);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if done == all { "✔" } else { "!" },
                egui::FontId::proportional(17.0),
                egui::Color32::WHITE,
            );
            ui.vertical(|ui| {
                let verb = if t.upload {
                    "{done} of {all} uploaded"
                } else {
                    "{done} of {all} downloaded"
                };
                let text = crate::lang::tr(verb)
                    .replace("{done}", &done.to_string())
                    .replace("{all}", &all.to_string());
                ui.label(egui::RichText::new(text).strong());
                let mut line = format!(
                    "{} · {} · {} {}/s",
                    size_text(t.done_bytes()),
                    duration_text(t.elapsed().as_secs()),
                    crate::lang::tr("average"),
                    size_text(t.average() as u64),
                );
                if errors > 0 {
                    line += &format!(" · {errors} {}", crate::lang::tr("failed"));
                }
                ui.weak(line);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("×").on_hover_text(crate::lang::tr("Close")).clicked() {
                    cmd = Some(TransferCmd::Close);
                }
                let label = if history { "Hide history" } else { "History" };
                if ui.button(crate::lang::tr(label)).clicked() {
                    cmd = Some(TransferCmd::History);
                }
                if !left.is_empty()
                    && ui
                        .button(crate::lang::tr("Continue"))
                        .on_hover_text(crate::lang::tr(
                            "Go on with the files that did not get through, from where they stopped",
                        ))
                        .clicked()
                {
                    cmd = Some(TransferCmd::Again(left.clone()));
                }
            });
        });
        if done < all {
            ui.add_space(4.0);
            cmd = rows_list(ui, t).or(cmd.take());
        }
    });
    cmd
}

/// Files of this server that were cut off earlier, each with a button to
/// go on from where it stopped.
fn saved_panel(ui: &mut egui::Ui, saved: &[Saved], ready: bool) -> Option<TransferCmd> {
    let mut cmd = None;
    card(ui, None, |ui| {
        ui.horizontal(|ui| {
            crate::menu::section_label(ui, "Interrupted");
            ui.label(format!(
                "{} {}",
                saved.len(),
                crate::lang::tr("file(s) can go on from where they stopped")
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let all: Vec<_> = saved
                    .iter()
                    .map(|s| (s.upload, s.local.clone(), s.remote.clone()))
                    .collect();
                if ui.button(crate::lang::tr("Forget all")).clicked() {
                    cmd = Some(TransferCmd::Forget(all.clone()));
                }
                if saved.len() > 1
                    && ui
                        .add_enabled(ready, egui::Button::new(crate::lang::tr("Continue all")))
                        .clicked()
                {
                    cmd = Some(TransferCmd::Again(all));
                }
            });
        });
        egui::ScrollArea::vertical()
            .id_salt("saved rows")
            .max_height(110.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for s in saved {
                    ui.horizontal(|ui| {
                        state_mark(ui, State::Interrupted);
                        let arrow = if s.upload { "⬆" } else { "⬇" };
                        let name = if s.upload {
                            s.local.display().to_string()
                        } else {
                            s.remote.clone()
                        };
                        ui.label(arrow);
                        ui.add(egui::Label::new(name).truncate());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let item = vec![(s.upload, s.local.clone(), s.remote.clone())];
                            if ui
                                .small_button("×")
                                .on_hover_text(crate::lang::tr("Forget"))
                                .clicked()
                            {
                                cmd = Some(TransferCmd::Forget(item.clone()));
                            }
                            if ui
                                .add_enabled(
                                    ready,
                                    egui::Button::new(
                                        egui::RichText::new(crate::lang::tr("Continue"))
                                            .color(crate::menu::ACCENT),
                                    ),
                                )
                                .clicked()
                            {
                                cmd = Some(TransferCmd::Again(item));
                            }
                            let part = if s.size > 0 && !s.folder {
                                format!(
                                    "{} / {} ({:.0}%)",
                                    size_text(s.done),
                                    size_text(s.size),
                                    s.done as f64 * 100.0 / s.size as f64
                                )
                            } else {
                                crate::lang::tr("folder")
                            };
                            ui.weak(format!("{part} · {}", s.when));
                        });
                    });
                }
            });
    });
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_the_speed_text() {
        assert_eq!(duration_text(65), "1:05");
        assert_eq!(duration_text(3723), "1:02:03");
        let mut rate = Rate::default();
        assert_eq!(rate.text(100), "");
        rate.speed = 1024.0 * 1024.0;
        assert_eq!(rate.text(60 * 1024 * 1024), "1.0 MB/s, 1:00 left");
        rate.report("a", 100);
        rate.report("b", 50);
        assert_eq!(rate.total(), 150);
    }

    fn entry(name: &str, is_dir: bool, size: u64) -> Item {
        Item {
            name: name.into(),
            is_dir,
            size,
            modified: 0,
            mode: 0,
        }
    }

    fn names(pane: &Pane, hidden: bool) -> Vec<&str> {
        pane.order(hidden)
            .into_iter()
            .map(|i| pane.items[i].name.as_str())
            .collect()
    }

    #[test]
    fn sorting_keeps_folders_first() {
        let mut pane = Pane::default();
        pane.set(
            "/".into(),
            vec![
                entry("b", false, 1),
                entry("A", false, 9),
                entry(".z", false, 5),
                entry("dir", true, 0),
            ],
        );
        assert_eq!(names(&pane, true), ["dir", ".z", "A", "b"]);
        assert_eq!(names(&pane, false), ["dir", "A", "b"]);
        pane.sort = (SortBy::Size, true);
        assert_eq!(names(&pane, false), ["dir", "A", "b"]);
        pane.sort = (SortBy::Name, true);
        assert_eq!(names(&pane, false), ["dir", "b", "A"]);
    }

    #[test]
    fn selection_follows_names_through_refresh() {
        let mut pane = Pane::default();
        pane.set("/".into(), vec![entry("a", false, 1), entry("b", false, 2)]);
        let order = pane.order(true);
        pane.select(&order, 0, Modifiers::NONE);
        pane.select(&order, 1, Modifiers::SHIFT);
        assert_eq!(pane.selected.len(), 2);
        pane.set("/".into(), vec![entry("b", false, 2)]);
        assert_eq!(
            pane.chosen().map(|i| &i.name[..]).collect::<Vec<_>>(),
            ["b"]
        );
        pane.set("/other".into(), vec![entry("b", false, 2)]);
        assert!(pane.selected.is_empty());
    }

    #[test]
    fn texts() {
        assert_eq!(rights_text(0o754), "rwxr-xr--");
        assert_eq!(size_text(1536), "1.5 KB");
        assert!(!plain_name(".."));
        assert!(!plain_name("a/b"));
        assert!(plain_name("new folder"));
    }
}
