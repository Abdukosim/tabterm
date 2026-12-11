//! Modal dialogs.

use eframe::egui::{self, Key, ViewportCommand};
use zeroize::Zeroizing;

use crate::app::{App, Content};
use crate::config::{Session, normalize_folder};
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
    About,
}

impl Dialog {
    pub fn edit(index: Option<usize>, draft: Session) -> Self {
        Self::Edit {
            index,
            port: draft.port.to_string(),
            draft,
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
                Dialog::About => {
                    ui.heading(concat!("tabterm ", env!("CARGO_PKG_VERSION")));
                    ui.label("Tabbed SSH session manager. MIT OR Apache-2.0.");
                    ui.label("No telemetry. Server passwords are never stored.");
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
}
