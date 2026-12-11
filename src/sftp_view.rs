//! The two pane file window: this computer on the left, the server on the right.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use eframe::egui::{self, Key};

use crate::config::Session;
use crate::sftp::{self, Entry};
use crate::transfer::{Connection, Reply, Request};

struct Item {
    name: String,
    is_dir: bool,
    size: u64,
}

#[derive(Default)]
struct Pane {
    /// Editable path field.
    path: String,
    items: Vec<Item>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
}

enum Event {
    Up,
    Open(String),
    /// The path field was submitted.
    Go(String),
    Refresh,
}

enum Prompt {
    NewFolder(String),
    Rename { from: String, name: String },
    Delete(Vec<(String, bool)>),
    Overwrite(Vec<String>, Request),
}

pub struct SftpView {
    connection: Option<Connection>,
    local_dir: PathBuf,
    local: Pane,
    remote_dir: String,
    remote: Pane,
    /// Requests that have not been answered yet.
    pending: usize,
    progress: Option<(String, u64, u64)>,
    message: String,
    failed: bool,
    prompt: Option<Prompt>,
}

fn size_text(size: u64) -> String {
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

impl Pane {
    fn set(&mut self, path: String, items: Vec<Item>) {
        self.path = path;
        self.items = items;
        self.selected.clear();
        self.anchor = None;
    }

    fn show(&mut self, ui: &mut egui::Ui, title: &str) -> Option<Event> {
        let mut event = None;
        ui.strong(title);
        ui.horizontal(|ui| {
            if ui.button("⬆").on_hover_text("Parent folder").clicked() {
                event = Some(Event::Up);
            }
            if ui.button("⟳").on_hover_text("Refresh").clicked() {
                event = Some(Event::Refresh);
            }
            let field =
                ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(f32::INFINITY));
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                event = Some(Event::Go(self.path.clone()));
            }
        });
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt(title)
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 40.0).max(60.0))
            .show_rows(ui, height, self.items.len(), |ui, rows| {
                for i in rows {
                    let item = &self.items[i];
                    let icon = if item.is_dir { "📁" } else { "📄" };
                    ui.horizontal(|ui| {
                        let response = ui.add(egui::Button::selectable(
                            self.selected.contains(&i),
                            format!("{icon} {}", item.name),
                        ));
                        if !item.is_dir {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| ui.weak(size_text(item.size)),
                            );
                        }
                        if response.double_clicked() && item.is_dir {
                            event = Some(Event::Open(item.name.clone()));
                        } else if response.clicked() {
                            let modifiers = ui.input(|input| input.modifiers);
                            match self.anchor {
                                Some(a) if modifiers.shift => {
                                    self.selected = (a.min(i)..=a.max(i)).collect();
                                }
                                _ if modifiers.command => {
                                    if !self.selected.remove(&i) {
                                        self.selected.insert(i);
                                    }
                                    self.anchor = Some(i);
                                }
                                _ => {
                                    self.selected = [i].into();
                                    self.anchor = Some(i);
                                }
                            }
                        }
                    });
                }
            });
        event
    }

    fn chosen(&self) -> impl Iterator<Item = &Item> {
        self.selected.iter().filter_map(|&i| self.items.get(i))
    }
}

impl SftpView {
    pub fn open(session: &Session, ctx: &egui::Context) -> Self {
        let local_dir = directories::UserDirs::new()
            .map(|d| {
                d.download_dir()
                    .unwrap_or_else(|| d.home_dir())
                    .to_path_buf()
            })
            .unwrap_or_else(|| ".".into());
        let mut view = Self {
            connection: None,
            local_dir: local_dir.clone(),
            local: Pane::default(),
            remote_dir: String::new(),
            remote: Pane::default(),
            pending: 0,
            progress: None,
            message: "Connecting…".into(),
            failed: false,
            prompt: None,
        };
        view.read_local(local_dir);
        match Connection::open(session, ctx.clone()) {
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
        self.connection = None;
        self.pending = 0;
        self.progress = None;
        self.prompt = None;
        self.message = "Disconnected".into();
    }

    fn fail(&mut self, message: String) {
        self.message = message;
        self.failed = true;
    }

    fn read_local(&mut self, dir: PathBuf) {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                self.fail(format!("{}: {e}", dir.display()));
                self.local.path = self.local_dir.display().to_string();
                return;
            }
        };
        let mut items: Vec<Item> = entries
            .filter_map(|e| e.ok())
            .map(|e| {
                let meta = std::fs::metadata(e.path()).ok();
                Item {
                    name: e.file_name().to_string_lossy().into_owned(),
                    is_dir: meta.as_ref().is_some_and(|m| m.is_dir()),
                    size: meta.map_or(0, |m| m.len()),
                }
            })
            .collect();
        items.sort_by_key(|i| (!i.is_dir, i.name.to_lowercase()));
        self.local.set(dir.display().to_string(), items);
        self.local_dir = dir;
    }

    fn send(&mut self, request: Request) {
        let Some(connection) = &self.connection else {
            return;
        };
        if matches!(request, Request::Download { .. } | Request::Upload { .. }) {
            self.progress = Some(("Starting…".into(), 0, 0));
        }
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
                        })
                        .collect();
                    self.remote.set(path.clone(), items);
                    if self.remote_dir.is_empty() {
                        self.message.clear();
                    }
                    self.remote_dir = path;
                }
                Reply::Progress(name, done, total) => self.progress = Some((name, done, total)),
                Reply::Exists(names, again) => {
                    self.progress = None;
                    self.prompt = Some(Prompt::Overwrite(names, again));
                }
                Reply::Finished(message) => {
                    self.progress = None;
                    self.refresh();
                    self.message = message;
                }
                Reply::Failed(message) => {
                    self.progress = None;
                    self.remote.path = self.remote_dir.clone();
                    self.fail(message);
                }
                Reply::Disconnected(message) => {
                    self.disconnect();
                    self.fail(message);
                }
            }
        }
    }

    fn upload(&mut self, files: Vec<PathBuf>) {
        if !files.is_empty() && self.is_connected() {
            self.send(Request::Upload {
                files,
                to: self.remote_dir.clone(),
                overwrite: false,
            });
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, enabled: bool) {
        self.poll();
        // Files dragged from the desktop are uploaded.
        let dropped: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        let idle = self.connection.is_some() && self.pending == 0 && self.prompt.is_none();
        if idle && enabled {
            self.upload(dropped);
        }

        egui::Frame::new().inner_margin(8).show(ui, |ui| {
            ui.horizontal(|ui| {
                let ready = idle && self.is_connected();
                let local = ready && !self.local.selected.is_empty();
                let remote = ready && !self.remote.selected.is_empty();
                if ui
                    .add_enabled(local, egui::Button::new("Upload ➡"))
                    .clicked()
                {
                    let files = self
                        .local
                        .chosen()
                        .map(|i| self.local_dir.join(&i.name))
                        .collect();
                    self.upload(files);
                }
                if ui
                    .add_enabled(remote, egui::Button::new("⬅ Download"))
                    .clicked()
                {
                    let items = self
                        .remote
                        .chosen()
                        .map(|i| (sftp::join(&self.remote_dir, &i.name), i.name.clone()))
                        .collect();
                    self.send(Request::Download {
                        items,
                        to: self.local_dir.clone(),
                        overwrite: false,
                    });
                }
                ui.separator();
                ui.label("Server:");
                if ui
                    .add_enabled(ready, egui::Button::new("New Folder"))
                    .clicked()
                {
                    self.prompt = Some(Prompt::NewFolder(String::new()));
                }
                let one = remote && self.remote.selected.len() == 1;
                if ui.add_enabled(one, egui::Button::new("Rename")).clicked()
                    && let Some(item) = self.remote.chosen().next()
                {
                    self.prompt = Some(Prompt::Rename {
                        from: sftp::join(&self.remote_dir, &item.name),
                        name: item.name.clone(),
                    });
                }
                if ui
                    .add_enabled(remote, egui::Button::new("Delete"))
                    .clicked()
                {
                    let items = self
                        .remote
                        .chosen()
                        .map(|i| (sftp::join(&self.remote_dir, &i.name), i.is_dir))
                        .collect();
                    self.prompt = Some(Prompt::Delete(items));
                }
            });
            ui.separator();

            // Leave room for the message line below the panes.
            let height = (ui.available_height() - 50.0).max(120.0);
            let mut events = (None, None);
            ui.columns(2, |columns| {
                columns[0].set_max_height(height);
                columns[1].set_max_height(height);
                events.0 = self.local.show(&mut columns[0], "This computer");
                events.1 = self.remote.show(&mut columns[1], "Server");
            });
            match events.0 {
                Some(Event::Up) => {
                    if let Some(parent) = self.local_dir.parent() {
                        self.read_local(parent.to_path_buf());
                    }
                }
                Some(Event::Open(name)) => self.read_local(self.local_dir.join(name)),
                Some(Event::Go(path)) => self.read_local(path.into()),
                Some(Event::Refresh) => self.read_local(self.local_dir.clone()),
                None => {}
            }
            if idle && self.is_connected() {
                match events.1 {
                    Some(Event::Up) => self.list(sftp::parent(&self.remote_dir)),
                    Some(Event::Open(name)) => self.list(sftp::join(&self.remote_dir, &name)),
                    Some(Event::Go(path)) => self.list(path),
                    Some(Event::Refresh) => self.list(self.remote_dir.clone()),
                    None => {}
                }
            }

            ui.separator();
            if let Some((name, done, total)) = &self.progress {
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked()
                        && let Some(c) = &self.connection
                    {
                        // Cancelling closes the connection; Reconnect restores it.
                        c.cancel.store(true, Ordering::Relaxed);
                    }
                    let fraction = *done as f32 / (*total).max(1) as f32;
                    ui.add(egui::ProgressBar::new(fraction).text(format!(
                        "{name}  {} / {}",
                        size_text(*done),
                        size_text(*total)
                    )));
                });
            } else if self.failed {
                ui.colored_label(ui.visuals().error_fg_color, &self.message);
            } else {
                ui.label(&self.message);
            }
        });
        self.show_prompt(ui.ctx());
    }

    fn show_prompt(&mut self, ctx: &egui::Context) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        let mut keep = true;
        let mut request = None;
        let modal = egui::Modal::new(egui::Id::unique("sftp prompt")).show(ctx, |ui| {
            ui.set_width(340.0);
            let ok_label = match &mut prompt {
                Prompt::NewFolder(name) => {
                    ui.label("Name of the new folder on the server");
                    ui.text_edit_singleline(name).request_focus();
                    "Create"
                }
                Prompt::Rename { name, .. } => {
                    ui.label("New name");
                    ui.text_edit_singleline(name).request_focus();
                    "Rename"
                }
                Prompt::Delete(items) => {
                    ui.label(format!("Delete {} item(s) on the server?", items.len()));
                    egui::ScrollArea::vertical()
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for (path, _) in items.iter() {
                                ui.monospace(path);
                            }
                        });
                    "Delete"
                }
                Prompt::Overwrite(names, _) => {
                    ui.label("These already exist and will be overwritten:");
                    egui::ScrollArea::vertical()
                        .max_height(150.0)
                        .show(ui, |ui| {
                            for name in names.iter() {
                                ui.monospace(name);
                            }
                        });
                    "Overwrite"
                }
            };
            ui.horizontal(|ui| {
                let enter = ui.input(|i| i.key_pressed(Key::Enter))
                    && matches!(prompt, Prompt::NewFolder(_) | Prompt::Rename { .. });
                if ui.button(ok_label).clicked() || enter {
                    let valid = |n: &str| !n.trim().is_empty() && !n.contains('/');
                    request = match &prompt {
                        Prompt::NewFolder(name) if valid(name) => {
                            Some(Request::Mkdir(sftp::join(&self.remote_dir, name.trim())))
                        }
                        Prompt::Rename { from, name } if valid(name) => Some(Request::Rename(
                            from.clone(),
                            sftp::join(&sftp::parent(from), name.trim()),
                        )),
                        Prompt::Delete(items) => Some(Request::Delete(items.clone())),
                        Prompt::Overwrite(_, again) => Some(again.clone()),
                        _ => None,
                    };
                    keep = request.is_none();
                }
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        });
        if let Some(request) = request {
            self.send(request);
        } else if keep && !modal.should_close() {
            self.prompt = Some(prompt);
        }
    }
}
