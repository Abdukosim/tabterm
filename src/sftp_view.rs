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
use crate::transfer::{Connection, Reply, Request};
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
    Overwrite(Vec<String>, Request),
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

    pub fn is_transferring(&self) -> bool {
        self.connection.is_some() && self.progress.is_some()
    }

    pub fn disconnect(&mut self) {
        self.sudo = false;
        self.watches.clear();
        self.edit_wait = None;
        self.clean_edits();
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
        if matches!(
            request,
            Request::Download { .. } | Request::Upload { .. } | Request::Delete(_)
        ) {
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
                    self.rate.report(&name, done);
                    self.progress = Some((name, done, total));
                }
                Reply::Content(path, data) => {
                    self.message.clear();
                    if let Some((wanted, edit)) = self.reading.take()
                        && wanted == path
                    {
                        self.show_text(Side::Remote, path, data, edit);
                    }
                }
                Reply::Exists(names, again) => {
                    self.progress = None;
                    self.prompt = Some(Prompt::Overwrite(names, again));
                }
                Reply::Finished(message) => {
                    if let Some(editor) = &mut self.editor
                        && editor.saving
                    {
                        editor.saving = false;
                        editor.saved.clone_from(&editor.text);
                        editor.error.clear();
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
                    if self.progress.take().is_some() {
                        self.refresh();
                    }
                    self.remote.path.clone_from(&self.remote_dir);
                    let denied = message.contains("SFTP status 3")
                        || message.to_lowercase().contains("permission denied");
                    if denied && !self.sudo && !self.never_ask_sudo && self.prompt.is_none() {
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

    fn menus(&mut self, ui: &mut egui::Ui, out: &mut Vec<(Side, Command)>) -> Option<ViewEvent> {
        let mut event = None;
        let active = self.active;
        let ready = self.ready();
        let usable = active == Side::Local || ready;
        let selected = self.pane(active).selected.len();
        let sudo = self.sudo;
        let linked = self.connection.is_some();
        let side_menu = |ui: &mut egui::Ui, side: Side, out: &mut Vec<(Side, Command)>| {
            let usable = side == Side::Local || ready;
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
                let text = if sudo {
                    "Stop using sudo"
                } else {
                    "Use sudo…"
                };
                if item(ui, text, "", linked) {
                    out.push((side, Command::Sudo));
                }
            }
            ui.separator();
            for (text, by) in [
                ("Sort by Name", SortBy::Name),
                ("Sort by Size", SortBy::Size),
                ("Sort by Date", SortBy::Changed),
            ] {
                if item(ui, text, "", true) {
                    out.push((side, Command::Sort(by)));
                }
            }
        };

        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(crate::lang::tr("Local"), |ui| {
                side_menu(ui, Side::Local, out);
                #[cfg(windows)]
                {
                    ui.separator();
                    ui.menu_button(crate::lang::tr("Drive"), |ui| {
                        for letter in 'C'..='Z' {
                            let root = format!("{letter}:\\");
                            if std::path::Path::new(&root).is_dir() && ui.button(&root).clicked() {
                                out.push((Side::Local, Command::Go(root)));
                            }
                        }
                    });
                }
            });
            ui.menu_button(crate::lang::tr("Mark"), |ui| {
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
            ui.menu_button(crate::lang::tr("Files"), |ui| {
                let copy = if active == Side::Local {
                    "Upload"
                } else {
                    "Download"
                };
                if item(ui, copy, "F5", ready && selected > 0) {
                    out.push((active, Command::Copy));
                }
                if item(ui, "View", "F3", usable && selected == 1) {
                    out.push((active, Command::View));
                }
                if item(ui, "Edit", "F4", usable && selected == 1) {
                    out.push((active, Command::Edit));
                }
                if item(ui, "Edit in built-in editor", "", usable && selected == 1) {
                    out.push((active, Command::EditBuiltin));
                }
                if item(ui, "Open with…", "", usable && selected > 0) {
                    out.push((active, Command::OpenWith));
                }
                if item(ui, "Rename", "F2", usable && selected == 1) {
                    out.push((active, Command::Rename));
                }
                if item(ui, "New Folder", "F7", usable) {
                    out.push((active, Command::NewFolder));
                }
                if item(ui, "Delete", "F8", usable && selected > 0) {
                    out.push((active, Command::Delete));
                }
                let remote = active == Side::Remote;
                if item(ui, "Properties", "F9", remote && ready && selected > 0) {
                    out.push((active, Command::Properties));
                }
            });
            ui.menu_button(crate::lang::tr("Commands"), |ui| {
                if item(ui, "Open Terminal", "Ctrl+T", true) {
                    event = Some(ViewEvent::Terminal);
                }
                crate::iconset::toggle(
                    ui,
                    "Show Hidden Files",
                    "Show Hidden Files",
                    &mut self.hidden,
                );
                if item(ui, "Disconnect", "", self.connection.is_some()) {
                    self.disconnect();
                }
            });
            ui.menu_button(crate::lang::tr("Remote"), |ui| {
                side_menu(ui, Side::Remote, out)
            });
        });

        ui.horizontal(|ui| {
            let local = ready && !self.local.selected.is_empty();
            let remote = ready && !self.remote.selected.is_empty();
            if ui
                .add_enabled(local, egui::Button::new(crate::lang::tr("Upload ➡")))
                .clicked()
            {
                out.push((Side::Local, Command::Copy));
            }
            if ui
                .add_enabled(remote, egui::Button::new(crate::lang::tr("⬅ Download")))
                .clicked()
            {
                out.push((Side::Remote, Command::Copy));
            }
            ui.separator();
            let mut button = |ui: &mut egui::Ui, text: &str, enabled: bool, command: Command| {
                if ui.add_enabled(enabled, egui::Button::new(text)).clicked() {
                    out.push((active, command));
                }
            };
            button(ui, "Rename", usable && selected == 1, Command::Rename);
            button(ui, "New Folder", usable, Command::NewFolder);
            button(ui, "Delete", usable && selected > 0, Command::Delete);
            let remote = active == Side::Remote;
            button(
                ui,
                "Properties",
                remote && ready && selected > 0,
                Command::Properties,
            );
            ui.separator();
            if ui.button(crate::lang::tr("Terminal")).clicked() {
                event = Some(ViewEvent::Terminal);
            }
        });
        event
    }

    fn show_pane(&mut self, ui: &mut egui::Ui, side: Side, out: &mut Vec<(Side, Command)>) {
        let hidden = self.hidden;
        let ready = self.ready();
        let usable = side == Side::Local || ready;
        let active = self.active == side;
        let whole = ui.available_rect_before_wrap();
        let pane = self.pane_mut(side);

        let title = match side {
            Side::Local => "This computer",
            Side::Remote => "Server",
        };
        let mut title = egui::RichText::new(title).strong();
        if active {
            title = title.background_color(ui.visuals().selection.bg_fill);
        }
        ui.label(title);
        ui.horizontal(|ui| {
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
            let field =
                ui.add(egui::TextEdit::singleline(&mut pane.path).desired_width(f32::INFINITY));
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
            .column(Column::remainder().at_least(110.0).clip(true))
            .column(Column::initial(64.0).clip(true).resizable(true))
            .column(Column::initial(112.0).clip(true).resizable(true))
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
                    let name = entry.name.clone();
                    response.context_menu(|ui| {
                        if is_dir && item(ui, "Open", "Enter", usable) {
                            menu = Some(Command::Open(name));
                        }
                        if !is_dir && item(ui, "View", "F3", usable && one) {
                            menu = Some(Command::View);
                        }
                        if !is_dir && item(ui, "Edit", "F4", usable && one) {
                            menu = Some(Command::Edit);
                        }
                        if !is_dir && item(ui, "Edit in built-in editor", "", usable && one) {
                            menu = Some(Command::EditBuiltin);
                        }
                        if !is_dir && item(ui, "Open with…", "", usable) {
                            menu = Some(Command::OpenWith);
                        }
                        let copy = if remote { "Download" } else { "Upload" };
                        if item(ui, copy, "F5", ready) {
                            menu = Some(Command::Copy);
                        }
                        ui.separator();
                        if item(ui, "Rename", "F2", usable && one) {
                            menu = Some(Command::Rename);
                        }
                        if item(ui, "Delete", "F8", usable) {
                            menu = Some(Command::Delete);
                        }
                        if item(ui, "New Folder", "F7", usable) {
                            menu = Some(Command::NewFolder);
                        }
                        if remote && item(ui, "Properties", "F9", ready) {
                            menu = Some(Command::Properties);
                        }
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
        if let Some((name, done, total)) = &self.progress {
            ui.horizontal(|ui| {
                if ui.button(crate::lang::tr("Cancel")).clicked()
                    && let Some(c) = &self.connection
                {
                    // Cancelling closes the connection; Reconnect restores it.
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
        } else {
            ui.label(&self.message);
        }
        if !self.history.is_empty() {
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
        ui.horizontal(|ui| {
            for (text, command) in [
                ("F2 Rename", Command::Rename),
                ("F5 Copy", Command::Copy),
                ("F7 New Folder", Command::NewFolder),
                ("F8 Delete", Command::Delete),
                ("F9 Properties", Command::Properties),
            ] {
                if ui.button(text).clicked() {
                    out.push((self.active, command));
                }
            }
            ui.weak(crate::lang::tr("Tab switches sides"));
        });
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
            Prompt::Overwrite(_, again) => {
                self.send(again.clone());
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

    fn show_prompt(&mut self, ctx: &egui::Context) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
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
                Prompt::Overwrite(existing, _) => {
                    ui.label(crate::lang::tr(
                        "These already exist and will be overwritten:",
                    ));
                    names(ui, existing);
                    "Overwrite"
                }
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
                                if ui.checkbox(&mut on, what).changed() {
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
