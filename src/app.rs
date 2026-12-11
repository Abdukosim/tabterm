//! Main window: menu, toolbar, session manager, tabs and dialogs.

use std::collections::HashSet;
use std::path::PathBuf;

use eframe::egui::{self, Color32, Key, Modifiers, Sense, ViewportCommand};

use crate::config::{Session, Store, normalize_folder};
use crate::terminal::Terminal;
use crate::view::{self, ViewState};
use crate::{putty, ssh};

struct Tab {
    id: u64,
    session: Session,
    terminal: Result<Terminal, String>,
    view: ViewState,
}

impl Tab {
    fn is_running(&self) -> bool {
        self.terminal.as_ref().is_ok_and(Terminal::is_running)
    }

    fn status_color(&self) -> Color32 {
        match &self.terminal {
            Ok(t) => match t.exit_code() {
                None => Color32::from_rgb(0x3f, 0xb9, 0x50),
                Some(0) => Color32::GRAY,
                Some(_) => Color32::from_rgb(0xe0, 0x4b, 0x4b),
            },
            Err(_) => Color32::from_rgb(0xe0, 0x4b, 0x4b),
        }
    }

    fn status_text(&self) -> String {
        match &self.terminal {
            Ok(t) => match t.exit_code() {
                // `ssh` is running; it may still be asking for a password.
                None => "Running".into(),
                Some(code) => format!("Disconnected (exit code {code})"),
            },
            Err(_) => "Failed".into(),
        }
    }
}

enum Dialog {
    Edit {
        /// `None` for a new session.
        index: Option<usize>,
        draft: Session,
        port: String,
        error: String,
    },
    Folder {
        /// `None` for a new folder.
        old: Option<String>,
        name: String,
    },
    QuickConnect {
        target: String,
        error: bool,
    },
    DeleteSession(usize),
    CloseTab(u64),
    Paste {
        tab: u64,
        text: String,
    },
    Quit,
    Message(String),
    About,
}

enum Action {
    Connect(Session),
    New(String),
    Edit(usize),
    Duplicate(usize),
    Delete(usize),
    NewFolder(String),
    RenameFolder(String),
    DeleteFolder(String),
    QuickConnect,
    Import,
    CloseTab(u64),
    Reconnect,
    Disconnect,
    About,
    Quit,
}

pub struct App {
    store: Store,
    path: PathBuf,
    /// Saving is disabled if the file exists but could not be read.
    read_only: bool,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    selected: Option<usize>,
    filter: String,
    show_manager: bool,
    font_size: f32,
    dialog: Option<Dialog>,
    focus_terminal: bool,
    quit_confirmed: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_theme(egui::ThemePreference::Light);
        // Ctrl+Minus and friends belong to the remote shell.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let path = Store::default_path();
        let mut dialog = None;
        let mut read_only = false;
        let store = Store::load(&path).unwrap_or_else(|e| {
            read_only = true;
            dialog = Some(Dialog::Message(format!(
                "{e:#}\n\nChanges will not be saved until the file is fixed."
            )));
            Store::default()
        });
        Self {
            store,
            path,
            read_only,
            tabs: Vec::new(),
            active: 0,
            next_id: 0,
            selected: None,
            filter: String::new(),
            show_manager: true,
            font_size: 14.0,
            dialog,
            focus_terminal: false,
            quit_confirmed: false,
        }
    }

    fn save(&mut self) {
        if self.read_only {
            return;
        }
        if let Err(e) = self.store.save(&self.path) {
            self.dialog = Some(Dialog::Message(format!("Cannot save: {e:#}")));
        }
    }

    fn start(session: &Session, ctx: &egui::Context) -> Result<Terminal, String> {
        ssh::args(session)
            .and_then(|args| Terminal::spawn("ssh", &args, ctx.clone()))
            .map_err(|e| format!("{e:#}"))
    }

    fn connect(&mut self, session: Session, ctx: &egui::Context) {
        let terminal = Self::start(&session, ctx);
        self.next_id += 1;
        self.tabs.push(Tab {
            id: self.next_id,
            session,
            terminal,
            view: ViewState::default(),
        });
        self.active = self.tabs.len() - 1;
        self.focus_terminal = true;
    }

    fn close_tab(&mut self, id: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            self.tabs.remove(i);
            if self.active > i || self.active >= self.tabs.len() {
                self.active = self.active.saturating_sub(1);
            }
            self.focus_terminal = true;
        }
    }

    fn edit_dialog(index: Option<usize>, draft: Session) -> Dialog {
        Dialog::Edit {
            index,
            port: draft.port.to_string(),
            draft,
            error: String::new(),
        }
    }

    fn run(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Connect(session) => self.connect(session, ctx),
            Action::New(folder) => {
                let draft = Session {
                    folder,
                    ..Default::default()
                };
                self.dialog = Some(Self::edit_dialog(None, draft));
            }
            Action::Edit(i) => {
                if let Some(s) = self.store.sessions.get(i) {
                    self.dialog = Some(Self::edit_dialog(Some(i), s.clone()));
                }
            }
            Action::Duplicate(i) => {
                if let Some(s) = self.store.sessions.get(i) {
                    let mut copy = s.clone();
                    copy.name.push_str(" (copy)");
                    self.dialog = Some(Self::edit_dialog(None, copy));
                }
            }
            Action::Delete(i) => self.dialog = Some(Dialog::DeleteSession(i)),
            Action::NewFolder(parent) => {
                let name = if parent.is_empty() {
                    parent
                } else {
                    format!("{parent}/")
                };
                self.dialog = Some(Dialog::Folder { old: None, name });
            }
            Action::RenameFolder(folder) => {
                self.dialog = Some(Dialog::Folder {
                    old: Some(folder.clone()),
                    name: folder,
                });
            }
            Action::DeleteFolder(folder) => {
                if self.store.folder_is_empty(&folder) {
                    self.store.remove_folder(&folder);
                    self.save();
                } else {
                    self.dialog = Some(Dialog::Message(
                        "The folder still has sessions. Delete or move them first.".into(),
                    ));
                }
            }
            Action::QuickConnect => {
                self.dialog = Some(Dialog::QuickConnect {
                    target: String::new(),
                    error: false,
                });
            }
            Action::Import => {
                let message = match putty::import(&mut self.store) {
                    Ok(r) => {
                        self.save();
                        let mut text = format!(
                            "Imported {} PuTTY session(s), skipped {}.",
                            r.added, r.skipped
                        );
                        if r.ppk > 0 {
                            text += &format!(
                                "\n\n{} session(s) used a .ppk key. Convert it with PuTTYgen \
                                 (Conversions > Export OpenSSH key) and set it in the session.",
                                r.ppk
                            );
                        }
                        text
                    }
                    Err(e) => format!("No PuTTY sessions imported: {e:#}"),
                };
                self.dialog = Some(Dialog::Message(message));
            }
            Action::CloseTab(id) => {
                if self.tabs.iter().any(|t| t.id == id && t.is_running()) {
                    self.dialog = Some(Dialog::CloseTab(id));
                } else {
                    self.close_tab(id);
                }
            }
            Action::Reconnect => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.terminal = Self::start(&tab.session, ctx);
                    tab.view = ViewState::default();
                    self.focus_terminal = true;
                }
            }
            Action::Disconnect => {
                if let Some(tab) = self.tabs.get_mut(self.active)
                    && let Ok(t) = &mut tab.terminal
                {
                    t.kill();
                }
            }
            Action::About => self.dialog = Some(Dialog::About),
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Quick Connect…").clicked() {
                    actions.push(Action::QuickConnect);
                }
                if ui.button("New Session…").clicked() {
                    actions.push(Action::New(String::new()));
                }
                if ui.button("New Folder…").clicked() {
                    actions.push(Action::NewFolder(String::new()));
                }
                ui.separator();
                if ui.button("Import PuTTY Sessions").clicked() {
                    actions.push(Action::Import);
                }
                ui.separator();
                if ui.button("Exit").clicked() {
                    actions.push(Action::Quit);
                }
            });
            ui.menu_button("View", |ui| {
                ui.checkbox(&mut self.show_manager, "Session Manager");
                ui.separator();
                if ui.button("Larger Font").clicked() {
                    self.font_size = (self.font_size + 1.0).min(28.0);
                }
                if ui.button("Smaller Font").clicked() {
                    self.font_size = (self.font_size - 1.0).max(8.0);
                }
            });
            ui.menu_button("Help", |ui| {
                if ui.button("About tabterm").clicked() {
                    actions.push(Action::About);
                }
            });
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            if ui.button("Quick Connect").clicked() {
                actions.push(Action::QuickConnect);
            }
            let selected = self.selected.and_then(|i| self.store.sessions.get(i));
            if ui
                .add_enabled(selected.is_some(), egui::Button::new("Connect"))
                .clicked()
                && let Some(s) = selected
            {
                actions.push(Action::Connect(s.clone()));
            }
            let tab = self.tabs.get(self.active);
            // Only for a dropped session, so a live one is not killed by accident.
            let dropped = tab.is_some_and(|t| !t.is_running());
            if ui
                .add_enabled(dropped, egui::Button::new("Reconnect"))
                .clicked()
            {
                actions.push(Action::Reconnect);
            }
            let running = tab.is_some_and(Tab::is_running);
            if ui
                .add_enabled(running, egui::Button::new("Disconnect"))
                .clicked()
            {
                actions.push(Action::Disconnect);
            }
        });
    }

    fn manager(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.strong("Session Manager");
        ui.horizontal(|ui| {
            if ui.button("+ Session").clicked() {
                actions.push(Action::New(String::new()));
            }
            if ui.button("+ Folder").clicked() {
                actions.push(Action::NewFolder(String::new()));
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Filter…")
                .desired_width(f32::INFINITY),
        );
        ui.separator();

        let filter = self.filter.trim().to_lowercase();
        let visible: HashSet<usize> = self
            .store
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                filter.is_empty()
                    || [&s.name, &s.host, &s.folder]
                        .iter()
                        .any(|v| v.to_lowercase().contains(&filter))
            })
            .map(|(i, _)| i)
            .collect();
        let folders = self.store.all_folders();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.tree(ui, "", &folders, &visible, !filter.is_empty(), actions);
                if self.store.sessions.is_empty() && folders.is_empty() {
                    ui.weak("No sessions yet.");
                    if ui.button("Import PuTTY Sessions").clicked() {
                        actions.push(Action::Import);
                    }
                }
            });
    }

    fn tree(
        &mut self,
        ui: &mut egui::Ui,
        parent: &str,
        folders: &[String],
        visible: &HashSet<usize>,
        filtering: bool,
        actions: &mut Vec<Action>,
    ) {
        let children = folders.iter().filter(|f| match f.rsplit_once('/') {
            Some((head, _)) => head == parent,
            None => parent.is_empty(),
        });
        for folder in children {
            let prefix = format!("{folder}/");
            let has_match = visible.iter().any(|&i| {
                let f = &self.store.sessions[i].folder;
                f == folder || f.starts_with(&prefix)
            });
            if filtering && !has_match {
                continue;
            }
            let label = folder.rsplit('/').next().unwrap_or(folder);
            let header = egui::CollapsingHeader::new(label)
                .id_salt(folder)
                .default_open(true)
                .open(filtering.then_some(true))
                .show(ui, |ui| {
                    self.tree(ui, folder, folders, visible, filtering, actions)
                });
            header.header_response.context_menu(|ui| {
                if ui.button("New Session…").clicked() {
                    actions.push(Action::New(folder.clone()));
                }
                if ui.button("New Subfolder…").clicked() {
                    actions.push(Action::NewFolder(folder.clone()));
                }
                if ui.button("Rename or Move…").clicked() {
                    actions.push(Action::RenameFolder(folder.clone()));
                }
                if ui.button("Delete Folder").clicked() {
                    actions.push(Action::DeleteFolder(folder.clone()));
                }
            });
        }

        let mut here: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|&i| self.store.sessions[i].folder == parent)
            .collect();
        here.sort_by_key(|&i| (self.store.sessions[i].name.to_lowercase(), i));
        for i in here {
            let session = &self.store.sessions[i];
            let response = ui
                .selectable_label(self.selected == Some(i), &session.name)
                .on_hover_text(format!("{}:{}", session.host, session.port));
            if response.clicked() || response.secondary_clicked() {
                self.selected = Some(i);
            }
            if response.double_clicked() {
                actions.push(Action::Connect(session.clone()));
            }
            response.context_menu(|ui| {
                if ui.button("Connect").clicked() {
                    actions.push(Action::Connect(session.clone()));
                }
                if ui.button("Properties…").clicked() {
                    actions.push(Action::Edit(i));
                }
                if ui.button("Duplicate…").clicked() {
                    actions.push(Action::Duplicate(i));
                }
                if ui.button("Delete…").clicked() {
                    actions.push(Action::Delete(i));
                }
            });
        }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, tab) in self.tabs.iter().enumerate() {
                    let fill = if i == self.active {
                        ui.visuals().selection.bg_fill
                    } else {
                        ui.visuals().widgets.inactive.weak_bg_fill
                    };
                    egui::Frame::new()
                        .fill(fill)
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(egui::vec2(8.0, 16.0), Sense::hover());
                            ui.painter()
                                .circle_filled(dot.center(), 4.0, tab.status_color());
                            let title = ui.add(
                                egui::Label::new(&tab.session.name)
                                    .selectable(false)
                                    .sense(Sense::click()),
                            );
                            if title.clicked() {
                                self.active = i;
                                self.focus_terminal = true;
                            }
                            if title.middle_clicked()
                                || ui.add(egui::Button::new("×").frame(false)).clicked()
                            {
                                actions.push(Action::CloseTab(tab.id));
                            }
                        });
                }
                if ui.button("+").on_hover_text("Quick Connect").clicked() {
                    actions.push(Action::QuickConnect);
                }
            });
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let Some(tab) = self.tabs.get(self.active) else {
                ui.label("Ready");
                return;
            };
            ui.label(tab.status_text());
            ui.separator();
            let s = &tab.session;
            let at = if s.user.is_empty() { "" } else { "@" };
            ui.label(format!("{}{at}{}:{}", s.user, s.host, s.port));
            if let Ok(t) = &tab.terminal {
                let size = t.size();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("xterm-256color");
                    ui.separator();
                    ui.label(format!("{}×{}", size.cols, size.rows));
                });
            }
        });
    }

    fn central(&mut self, ui: &mut egui::Ui) {
        let blocked = self.dialog.is_some();
        let grab = !blocked && std::mem::take(&mut self.focus_terminal);
        let Some(tab) = self.tabs.get_mut(self.active) else {
            ui.centered_and_justified(|ui| {
                ui.weak("Double-click a session, or use Quick Connect.");
            });
            return;
        };
        match &mut tab.terminal {
            Ok(terminal) => {
                // Separate widget ids keep keyboard focus per tab.
                let output = ui
                    .push_id(tab.id, |ui| {
                        view::show(ui, terminal, &mut tab.view, self.font_size, grab, blocked)
                    })
                    .inner;
                if let Some(text) = output.confirm_paste {
                    self.dialog = Some(Dialog::Paste { tab: tab.id, text });
                }
            }
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                ui.label("tabterm uses the system OpenSSH client (`ssh`).");
            }
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut keep = true;
        let mut quit = false;
        let modal = egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            match &mut dialog {
                Dialog::Edit {
                    index,
                    draft,
                    port,
                    error,
                } => {
                    ui.heading(if index.is_some() {
                        "Session Properties"
                    } else {
                        "New Session"
                    });
                    egui::Grid::new("edit").num_columns(2).show(ui, |ui| {
                        for (label, value, hint) in [
                            ("Name", &mut draft.name, "same as host"),
                            ("Folder", &mut draft.folder, "e.g. Office/Linux"),
                            ("Host", &mut draft.host, ""),
                            ("Port", &mut *port, "22"),
                            ("User", &mut draft.user, ""),
                            ("Key file", &mut draft.identity_file, "OpenSSH private key"),
                            ("Jump host", &mut draft.jump_host, "user@bastion:22"),
                        ] {
                            ui.label(label);
                            ui.add(
                                egui::TextEdit::singleline(value)
                                    .hint_text(hint)
                                    .desired_width(270.0),
                            );
                            ui.end_row();
                        }
                    });
                    ui.checkbox(
                        &mut draft.legacy_algorithms,
                        "Allow legacy algorithms (old switches, less secure)",
                    );
                    if !error.is_empty() {
                        ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            let mut s = draft.clone();
                            s.host = s.host.trim().into();
                            s.user = s.user.trim().into();
                            s.jump_host = s.jump_host.trim().into();
                            s.folder = normalize_folder(&s.folder);
                            s.name = s.name.trim().into();
                            if s.name.is_empty() {
                                s.name = s.host.clone();
                            }
                            match port.trim().parse::<u16>() {
                                Ok(p) if p > 0 => {
                                    s.port = p;
                                    match ssh::args(&s) {
                                        Ok(_) => {
                                            match *index {
                                                Some(i) if i < self.store.sessions.len() => {
                                                    self.store.sessions[i] = s
                                                }
                                                _ => self.store.sessions.push(s),
                                            }
                                            self.save();
                                            keep = false;
                                        }
                                        Err(e) => *error = e.to_string(),
                                    }
                                }
                                _ => *error = "Port must be 1-65535".into(),
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Folder { old, name } => {
                    ui.heading(if old.is_some() {
                        "Rename or Move Folder"
                    } else {
                        "New Folder"
                    });
                    ui.label("Use / for subfolders.");
                    let field = ui.text_edit_singleline(name);
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if field.gained_focus() || ui.memory(|m| m.focused().is_none()) {
                        field.request_focus();
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() || enter {
                            let new = normalize_folder(name);
                            if !new.is_empty() {
                                match old {
                                    Some(old) => self.store.rename_folder(old, &new),
                                    None => self.store.folders.push(new),
                                }
                                self.save();
                                keep = false;
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::QuickConnect { target, error } => {
                    ui.heading("Quick Connect");
                    let field = ui.add(
                        egui::TextEdit::singleline(target)
                            .hint_text("user@host:port")
                            .desired_width(f32::INFINITY),
                    );
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if ui.memory(|m| m.focused().is_none()) && !enter {
                        field.request_focus();
                    }
                    if *error {
                        ui.colored_label(ui.visuals().error_fg_color, "Invalid address");
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Connect").clicked() || enter {
                            match ssh::parse_target(target).filter(|s| ssh::args(s).is_ok()) {
                                Some(s) => {
                                    self.connect(s, ui.ctx());
                                    keep = false;
                                }
                                None => *error = true,
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::DeleteSession(i) => {
                    let name = self.store.sessions.get(*i).map(|s| s.name.clone());
                    ui.label(format!("Delete session \"{}\"?", name.unwrap_or_default()));
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            if *i < self.store.sessions.len() {
                                // Keep the folder even if it is now empty.
                                let folder = self.store.sessions.remove(*i).folder;
                                if !folder.is_empty() && !self.store.folders.contains(&folder) {
                                    self.store.folders.push(folder);
                                }
                                self.selected = None;
                                self.save();
                            }
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::CloseTab(id) => {
                    ui.label("The session is still connected. Close the tab?");
                    ui.horizontal(|ui| {
                        if ui.button("Close Tab").clicked() {
                            self.close_tab(*id);
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Paste { tab, text } => {
                    ui.heading(format!("Paste {} lines?", text.trim_end().lines().count()));
                    egui::ScrollArea::vertical()
                        .max_height(180.0)
                        .show(ui, |ui| ui.monospace(text.as_str()));
                    ui.horizontal(|ui| {
                        if ui.button("Paste").clicked() {
                            if let Some(Tab {
                                terminal: Ok(t), ..
                            }) = self.tabs.iter().find(|t| t.id == *tab)
                            {
                                view::paste(t, text);
                            }
                            self.focus_terminal = true;
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            self.focus_terminal = true;
                            keep = false;
                        }
                    });
                }
                Dialog::Quit => {
                    let n = self.tabs.iter().filter(|t| t.is_running()).count();
                    ui.label(format!("{n} session(s) still connected. Exit anyway?"));
                    ui.horizontal(|ui| {
                        if ui.button("Exit").clicked() {
                            quit = true;
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Message(text) => {
                    ui.label(text.as_str());
                    if ui.button("OK").clicked() {
                        keep = false;
                    }
                }
                Dialog::About => {
                    ui.heading(concat!("tabterm ", env!("CARGO_PKG_VERSION")));
                    ui.label("Tabbed SSH session manager. MIT OR Apache-2.0.");
                    ui.label("No telemetry. Passwords are never stored.");
                    ui.label(format!("Sessions file: {}", self.path.display()));
                    if ui.button("OK").clicked() {
                        keep = false;
                    }
                }
            }
        });
        if modal.should_close() {
            keep = false;
        }
        if quit {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        // A button may have opened another dialog (for example a save error).
        if keep && self.dialog.is_none() {
            self.dialog = Some(dialog);
        }
        if self.dialog.is_none() {
            // Give the keyboard back to the terminal.
            self.focus_terminal = true;
            ctx.request_repaint();
        }
    }

    /// Shortcuts that must not reach the remote shell.
    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.dialog.is_some() {
            return;
        }
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        let (previous, next, close) = ctx.input_mut(|i| {
            (
                // Shift first: egui ignores extra Shift when matching.
                i.consume_key(ctrl_shift, Key::Tab),
                i.consume_key(Modifiers::CTRL, Key::Tab),
                i.consume_key(ctrl_shift, Key::W),
            )
        });
        let n = self.tabs.len();
        if n > 0 && (previous || next) {
            self.active = (self.active + if next { 1 } else { n - 1 }) % n;
            self.focus_terminal = true;
        }
        if close && let Some(tab) = self.tabs.get(self.active) {
            actions.push(Action::CloseTab(tab.id));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut actions = Vec::new();

        if ctx.input(|i| i.viewport().close_requested())
            && !self.quit_confirmed
            && self.tabs.iter().any(Tab::is_running)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.dialog = Some(Dialog::Quit);
        }
        self.shortcuts(&ctx, &mut actions);

        egui::Panel::top("menu").show(ui, |ui| {
            self.menu(ui, &mut actions);
            ui.separator();
            self.toolbar(ui, &mut actions);
            ui.add_space(2.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if self.show_manager {
            egui::Panel::left("sessions")
                .resizable(true)
                .default_size(240.0)
                .show(ui, |ui| self.manager(ui, &mut actions));
        }
        if !self.tabs.is_empty() {
            egui::Panel::top("tabs").show(ui, |ui| self.tab_bar(ui, &mut actions));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| self.central(ui));

        for action in actions {
            self.run(action, &ctx);
        }
        self.dialogs(&ctx);
    }
}
