//! Modal dialogs.

use eframe::egui::{self, Key, ViewportCommand};
use zeroize::Zeroizing;

use crate::app::{Action, App, Content};
use crate::config::{Session, normalize_folder};
use crate::keystore::KeePass;
use crate::manager::ICONS;
use crate::vault::Vault;
use crate::{ssh, theme, view};

pub enum Dialog {
    Edit {
        /// `None` for a new session.
        index: Option<usize>,
        draft: Session,
        port: String,
        error: String,
        /// A password to save into KeePass.
        new_password: Zeroizing<String>,
        database_password: Zeroizing<String>,
        search: String,
    },
    /// Asks for the database before connecting.
    Unlock {
        password: Zeroizing<String>,
        error: String,
        then: Option<Box<Action>>,
    },
    KeePass {
        database: String,
        key_file: String,
        password: Zeroizing<String>,
        repeat: Zeroizing<String>,
        error: String,
    },
    Folder {
        /// `None` for a new group.
        old: Option<String>,
        name: String,
        icon: String,
        /// Sessions to move into a new group.
        members: Vec<usize>,
    },
    QuickConnect {
        target: String,
        error: bool,
    },
    DeleteSessions(Vec<usize>),
    CloseTab(u64),
    Paste {
        tab: u64,
        text: String,
    },
    Password {
        current: Zeroizing<String>,
        new: Zeroizing<String>,
        repeat: Zeroizing<String>,
        error: String,
    },
    Appearance,
    Quit,
    Message(String),
    SshOptions,
    About,
}

impl Dialog {
    pub fn edit(index: Option<usize>, draft: Session) -> Self {
        Self::Edit {
            index,
            port: draft.port.to_string(),
            draft,
            error: String::new(),
            new_password: Zeroizing::default(),
            database_password: Zeroizing::default(),
            search: String::new(),
        }
    }

    pub fn unlock(then: Action) -> Self {
        Self::Unlock {
            password: Zeroizing::default(),
            error: String::new(),
            then: Some(Box::new(then)),
        }
    }

    pub fn keepass(app: &App) -> Self {
        let mut database = app.settings.keepass_database.clone();
        if database.is_empty() {
            let suggested = app.path.with_file_name("passwords.kdbx");
            database = suggested.display().to_string();
        }
        Self::KeePass {
            database,
            key_file: app.settings.keepass_key_file.clone(),
            password: Zeroizing::default(),
            repeat: Zeroizing::default(),
            error: String::new(),
        }
    }

    pub fn password() -> Self {
        Self::Password {
            current: Zeroizing::default(),
            new: Zeroizing::default(),
            repeat: Zeroizing::default(),
            error: String::new(),
        }
    }
}

const MIN_PASSWORD: usize = 8;

fn secret(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.label(label);
    ui.add(
        egui::TextEdit::singleline(value)
            .password(true)
            .desired_width(220.0),
    );
    ui.end_row();
}

impl App {
    pub fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut keep = true;
        let mut quit = false;
        let modal = egui::Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
            ui.set_width(390.0);
            match &mut dialog {
                Dialog::Edit {
                    index,
                    draft,
                    port,
                    error,
                    new_password,
                    database_password,
                    search,
                } => {
                    ui.heading(if index.is_some() {
                        "Session Properties"
                    } else {
                        "New Session"
                    });
                    egui::Grid::new("edit").num_columns(2).show(ui, |ui| {
                        for (label, value, hint) in [
                            ("Name", &mut draft.name, "same as host"),
                            ("Group", &mut draft.folder, "e.g. Office/Linux"),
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
                    ui.separator();
                    self.password_section(
                        ui,
                        draft,
                        new_password,
                        database_password,
                        search,
                        error,
                    );
                    ui.separator();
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
                                    let checked = ssh::args(&s)
                                        .and_then(|_| self.save_password(&mut s, new_password));
                                    match checked {
                                        Ok(()) => {
                                            draft.keepass_entry.clone_from(&s.keepass_entry);
                                            match *index {
                                                Some(i) if i < self.store.sessions.len() => {
                                                    self.store.sessions[i] = s
                                                }
                                                _ => self.store.sessions.push(s),
                                            }
                                            self.save();
                                            keep = false;
                                        }
                                        Err(e) => *error = format!("{e:#}"),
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
                Dialog::Folder {
                    old,
                    name,
                    icon,
                    members,
                } => {
                    ui.heading(if old.is_some() {
                        "Group Name and Icon"
                    } else {
                        "New Group"
                    });
                    if !members.is_empty() {
                        ui.label(format!(
                            "{} selected session(s) will move here.",
                            members.len()
                        ));
                    }
                    ui.label("Name (use / for subgroups)");
                    let field = ui.text_edit_singleline(name);
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if ui.memory(|m| m.focused().is_none()) && !enter {
                        field.request_focus();
                    }
                    ui.label("Icon");
                    ui.horizontal_wrapped(|ui| {
                        for (n, choice) in ICONS.iter().enumerate() {
                            let chosen = icon == choice || (icon.is_empty() && n == 0);
                            let button = egui::Button::selectable(
                                chosen,
                                egui::RichText::new(*choice).size(20.0),
                            );
                            if ui.add(button).clicked() {
                                *icon = choice.to_string();
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() || enter {
                            let new = normalize_folder(name);
                            if !new.is_empty() {
                                match old {
                                    Some(old) => self.store.rename_folder(old, &new),
                                    None => {
                                        if !self.store.folders.contains(&new) {
                                            self.store.folders.push(new.clone());
                                        }
                                        self.store.move_sessions(members, &new);
                                    }
                                }
                                if icon.is_empty() || icon == ICONS[0] {
                                    self.store.icons.remove(&new);
                                } else {
                                    self.store.icons.insert(new, icon.clone());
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
                Dialog::DeleteSessions(indices) => {
                    match indices.as_slice() {
                        [i] => {
                            let name = self.store.sessions.get(*i).map(|s| s.name.as_str());
                            ui.label(format!("Delete session \"{}\"?", name.unwrap_or_default()));
                        }
                        many => {
                            ui.label(format!("Delete {} sessions?", many.len()));
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            indices.sort_unstable();
                            // From the end so the earlier indices stay valid.
                            for &i in indices.iter().rev() {
                                if i >= self.store.sessions.len() {
                                    continue;
                                }
                                // Keep the group even if it is now empty.
                                let folder = self.store.sessions.remove(i).folder;
                                if !folder.is_empty() && !self.store.folders.contains(&folder) {
                                    self.store.folders.push(folder);
                                }
                            }
                            self.clear_selection();
                            self.save();
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::CloseTab(id) => {
                    ui.label("The tab is still connected or transferring. Close it?");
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
                            if let Some(Content::Shell {
                                terminal: Ok(t), ..
                            }) = self.tabs.iter().find(|t| t.id == *tab).map(|t| &t.content)
                            {
                                view::paste(t, text);
                            }
                            keep = false;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::Password {
                    current,
                    new,
                    repeat,
                    error,
                } => {
                    let active = self.vault.is_some();
                    ui.heading("Master Password");
                    ui.label(
                        "Encrypts the sessions file. It cannot be recovered: \
                         if you forget it, the saved sessions are lost.",
                    );
                    egui::Grid::new("password").num_columns(2).show(ui, |ui| {
                        if active {
                            secret(ui, "Current", current);
                        }
                        secret(ui, "New", new);
                        secret(ui, "Repeat new", repeat);
                    });
                    if !error.is_empty() {
                        ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                    }
                    ui.horizontal(|ui| {
                        let set = ui.button(if active { "Change" } else { "Set" }).clicked();
                        let remove = active && ui.button("Remove").clicked();
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                        if !(set || remove) {
                            return;
                        }
                        if !self.can_save() {
                            *error = "The sessions file could not be read.".into();
                        } else if self.vault.as_ref().is_some_and(|v| !v.matches(current)) {
                            *error = "The current password is wrong.".into();
                        } else if set && new.chars().count() < MIN_PASSWORD {
                            *error = format!("Use at least {MIN_PASSWORD} characters.");
                        } else if set && **new != **repeat {
                            *error = "The new passwords differ.".into();
                        } else {
                            let vault = if set {
                                Vault::create(new).map(Some)
                            } else {
                                Ok(None)
                            };
                            let saved = vault.and_then(|vault| {
                                self.store.save(&self.path, vault.as_ref())?;
                                Ok(vault)
                            });
                            match saved {
                                Ok(vault) => {
                                    self.vault = vault;
                                    keep = false;
                                }
                                Err(e) => *error = format!("{e:#}"),
                            }
                        }
                    });
                }
                Dialog::Appearance => {
                    ui.heading("Font and Colors");
                    let before = self.settings.clone();
                    egui::Grid::new("look").num_columns(2).show(ui, |ui| {
                        ui.label("Font");
                        let shown = |name: &str| {
                            if name.is_empty() {
                                "Built-in (Hack)".to_string()
                            } else {
                                name.to_string()
                            }
                        };
                        egui::ComboBox::from_id_salt("font")
                            .width(250.0)
                            .selected_text(shown(&self.settings.font))
                            .show_ui(ui, |ui| {
                                let names = self.fonts.iter().flat_map(|f| f.names().cloned());
                                for name in std::iter::once(String::new()).chain(names) {
                                    let label = shown(&name);
                                    ui.selectable_value(&mut self.settings.font, name, label);
                                }
                            });
                        ui.end_row();
                        ui.label("Size");
                        ui.add(
                            egui::Slider::new(&mut self.settings.font_size, 8.0..=32.0)
                                .step_by(1.0),
                        );
                        ui.end_row();
                        ui.label("Colors");
                        egui::ComboBox::from_id_salt("scheme")
                            .width(250.0)
                            .selected_text(self.settings.scheme.as_str())
                            .show_ui(ui, |ui| {
                                for scheme in theme::SCHEMES {
                                    ui.selectable_value(
                                        &mut self.settings.scheme,
                                        scheme.name.to_string(),
                                        scheme.name,
                                    );
                                }
                            });
                        ui.end_row();
                    });
                    ui.checkbox(&mut self.settings.dark_interface, "Dark menus and panels");

                    let scheme = theme::find(&self.settings.scheme);
                    let size = self.settings.font_size;
                    egui::Frame::new()
                        .fill(scheme.background)
                        .inner_margin(8)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let text =
                                |s: &str, c| egui::RichText::new(s).monospace().size(size).color(c);
                            ui.label(text("user@server:~$ ls -l /var", scheme.foreground));
                            ui.horizontal(|ui| {
                                for (i, word) in
                                    ["red", "green", "yellow", "blue"].iter().enumerate()
                                {
                                    ui.label(text(word, scheme.ansi(i + 1)));
                                }
                            });
                        });

                    if self.settings.font != before.font {
                        self.apply_font(ui.ctx());
                    }
                    if self.settings.dark_interface != before.dark_interface {
                        self.apply_theme(ui.ctx());
                    }
                    if ui.button("Close").clicked() {
                        keep = false;
                    }
                }
                Dialog::Quit => {
                    let n = self.tabs.iter().filter(|t| t.is_running()).count();
                    ui.label(format!("{n} tab(s) still connected. Exit anyway?"));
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
                Dialog::Unlock {
                    password,
                    error,
                    then,
                } => {
                    ui.heading("Unlock KeePass");
                    ui.label(self.settings.keepass_database.as_str());
                    ui.label("Database password");
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut **password)
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if ui.memory(|m| m.focused().is_none()) && !enter {
                        field.request_focus();
                    }
                    if !error.is_empty() {
                        ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                    }
                    ui.horizontal(|ui| {
                        let mut go = false;
                        if ui.button("Unlock").clicked() || enter {
                            let path = std::path::Path::new(&self.settings.keepass_database);
                            let key_file = &self.settings.keepass_key_file;
                            match KeePass::open(path, password, key_file) {
                                Ok(keepass) => {
                                    self.keepass = Some(keepass);
                                    go = true;
                                }
                                Err(e) => {
                                    *error = format!("{e:#}");
                                    *password = Zeroizing::default();
                                }
                            }
                        }
                        if ui.button("Connect without it").clicked() {
                            go = true;
                        }
                        if ui.button("Cancel").clicked() {
                            keep = false;
                        }
                        if go {
                            keep = false;
                            if let Some(action) = then.take() {
                                self.run_now(*action, ui.ctx());
                            }
                        }
                    });
                }
                Dialog::KeePass {
                    database,
                    key_file,
                    password,
                    repeat,
                    error,
                } => {
                    ui.heading("KeePass Database");
                    ui.label(
                        "Saved server passwords are kept in this file. You can open \
                         it with KeePass or KeePassXC. Drag a file here to choose it.",
                    );
                    // A dropped .kdbx is the database, anything else a key file.
                    for file in ui.input(|i| i.raw.dropped_files.clone()) {
                        let path = file.path().to_path_buf();
                        if path.as_os_str().is_empty() {
                            continue;
                        }
                        let is_database = path
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("kdbx"));
                        let target = if is_database {
                            &mut *database
                        } else {
                            &mut *key_file
                        };
                        *target = path.display().to_string();
                    }
                    let file = std::path::PathBuf::from(database.trim());
                    let exists = file.is_file();
                    egui::Grid::new("keepass").num_columns(2).show(ui, |ui| {
                        ui.label("Database");
                        ui.add(egui::TextEdit::singleline(database).desired_width(270.0));
                        ui.end_row();
                        if exists {
                            ui.label("Key file");
                            ui.add(
                                egui::TextEdit::singleline(key_file)
                                    .hint_text("optional")
                                    .desired_width(270.0),
                            );
                            ui.end_row();
                        }
                        secret(ui, "Password", password);
                        if !exists {
                            secret(ui, "Repeat", repeat);
                        }
                    });
                    let open = self.keepass.as_ref().is_some_and(|k| k.path() == file);
                    ui.weak(if open {
                        "Unlocked."
                    } else if exists {
                        "Locked."
                    } else {
                        "This file does not exist yet: it will be created."
                    });
                    if !error.is_empty() {
                        ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                    }
                    ui.horizontal(|ui| {
                        let label = if exists { "Unlock" } else { "Create" };
                        if ui.button(label).clicked() {
                            let key_file = if exists { key_file.trim() } else { "" };
                            let result = if file.as_os_str().is_empty() {
                                Err(anyhow::anyhow!("Enter the file name."))
                            } else if exists {
                                KeePass::open(&file, password, key_file)
                            } else if password.chars().count() < MIN_PASSWORD {
                                Err(anyhow::anyhow!("Use at least {MIN_PASSWORD} characters."))
                            } else if **password != **repeat {
                                Err(anyhow::anyhow!("The passwords differ."))
                            } else {
                                KeePass::create(&file, password)
                            };
                            match result {
                                Ok(keepass) => {
                                    self.keepass = Some(keepass);
                                    self.settings.keepass_database = file.display().to_string();
                                    self.settings.keepass_key_file = key_file.to_string();
                                    self.save_settings();
                                    keep = false;
                                }
                                Err(e) => *error = format!("{e:#}"),
                            }
                        }
                        let used = !self.settings.keepass_database.is_empty();
                        if used && ui.button("Stop using").clicked() {
                            // The file itself stays where it is.
                            self.keepass = None;
                            self.settings.keepass_database.clear();
                            self.settings.keepass_key_file.clear();
                            self.save_settings();
                            keep = false;
                        }
                        if ui.button("Close").clicked() {
                            keep = false;
                        }
                    });
                }
                Dialog::SshOptions => {
                    ui.heading("SSH Options");
                    let changed = ui
                        .checkbox(
                            &mut self.settings.legacy_ssh,
                            "Connect to old SSH servers (all sessions)",
                        )
                        .changed();
                    ui.weak(
                        "Adds old key exchange (diffie-hellman-group1/14/exchange-sha1), \
                         CBC and 3DES ciphers, ssh-rsa and ssh-dss host keys and \
                         hmac-sha1/md5. They stay behind the modern ones and are \
                         less secure: use it for old switches, routers and servers.",
                    );
                    ui.weak("A single session can also enable this in its properties.");
                    ui.weak("SSH protocol 1 is not supported by OpenSSH any more.");
                    if changed {
                        self.save_settings();
                    }
                    if ui.button("OK").clicked() {
                        keep = false;
                    }
                }
                Dialog::About => {
                    ui.heading(concat!("tabterm ", env!("CARGO_PKG_VERSION")));
                    ui.label("Tabbed SSH session manager. MIT OR Apache-2.0.");
                    ui.label("No telemetry. Passwords are saved only in your KeePass database.");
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
        if !keep && matches!(dialog, Dialog::Appearance) {
            self.save_settings();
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

    /// Saves a newly typed password and links the session to it.
    fn save_password(&mut self, session: &mut Session, password: &str) -> anyhow::Result<()> {
        if password.is_empty() {
            return Ok(());
        }
        let keepass = self
            .keepass
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Unlock the KeePass database first."))?;
        let url = format!("ssh://{}:{}", session.host, session.port);
        session.keepass_entry = keepass.store(
            &session.keepass_entry,
            &session.name,
            &session.user,
            &url,
            password,
        )?;
        Ok(())
    }

    fn password_section(
        &mut self,
        ui: &mut egui::Ui,
        draft: &mut Session,
        new_password: &mut Zeroizing<String>,
        database_password: &mut Zeroizing<String>,
        search: &mut String,
        error: &mut String,
    ) {
        ui.strong("Password (KeePass)");
        if self.settings.keepass_database.is_empty() {
            ui.weak("To save passwords, choose a database in Options > KeePass Database.");
            return;
        }
        let Some(keepass) = &self.keepass else {
            if !draft.keepass_entry.is_empty() {
                ui.label("A saved password is linked to this session.");
            }
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut **database_password)
                        .password(true)
                        .hint_text("database password")
                        .desired_width(200.0),
                );
                if ui.button("Unlock").clicked() {
                    let path = std::path::Path::new(&self.settings.keepass_database);
                    let key_file = &self.settings.keepass_key_file;
                    match KeePass::open(path, database_password, key_file) {
                        Ok(keepass) => {
                            self.keepass = Some(keepass);
                            error.clear();
                        }
                        Err(e) => *error = format!("{e:#}"),
                    }
                    *database_password = Zeroizing::default();
                }
            });
            return;
        };

        let writable = keepass.writable();
        let entries = keepass.entries();
        let describe = |title: &str, user: &str, group: &str| {
            let mut text = title.to_string();
            if !user.is_empty() {
                text += &format!(" ({user})");
            }
            if !group.is_empty() {
                text += &format!("  [{group}]");
            }
            text
        };
        let current = if draft.keepass_entry.is_empty() {
            "None".to_string()
        } else {
            entries
                .iter()
                .find(|e| e.id == draft.keepass_entry)
                .map(|e| describe(&e.title, &e.user, &e.group))
                .unwrap_or_else(|| "Missing entry".into())
        };
        egui::Grid::new("entry").num_columns(2).show(ui, |ui| {
            ui.label("Find");
            ui.add(
                egui::TextEdit::singleline(search)
                    .hint_text("narrows the list below")
                    .desired_width(270.0),
            );
            ui.end_row();
            ui.label("Entry");
            egui::ComboBox::from_id_salt("keepass entry")
                .width(270.0)
                .truncate()
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut draft.keepass_entry, String::new(), "None");
                    let wanted = search.to_lowercase();
                    for entry in &entries {
                        let text = describe(&entry.title, &entry.user, &entry.group);
                        if text.to_lowercase().contains(&wanted)
                            && ui
                                .selectable_value(&mut draft.keepass_entry, entry.id.clone(), text)
                                .clicked()
                            && draft.user.is_empty()
                        {
                            draft.user.clone_from(&entry.user);
                        }
                    }
                });
            ui.end_row();
            ui.label("Password");
            let hint = if !writable {
                "read only database"
            } else if draft.keepass_entry.is_empty() {
                "type to save it"
            } else {
                "leave empty to keep it"
            };
            ui.add_enabled(
                writable,
                egui::TextEdit::singleline(&mut **new_password)
                    .password(true)
                    .hint_text(hint)
                    .desired_width(270.0),
            );
            ui.end_row();
        });
        if !writable {
            ui.weak("KDBX 3: entries can be used. To save here, change the format to KDBX 4.");
        }
        if !draft.keepass_entry.is_empty() && !new_password.is_empty() {
            ui.weak("Replaces the password of that entry; the old one goes to its history.");
        }
    }
}
