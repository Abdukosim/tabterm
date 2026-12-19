//! Global Options: a category tree on the left, the page on the right.

use std::path::PathBuf;

use eframe::egui::{self, Key, RichText};
use zeroize::Zeroizing;

use crate::app::App;
use crate::backup;
use crate::dialogs::{MIN_PASSWORD, secret};
use crate::keybind;
use crate::keystore::KeePass;
use crate::settings::{Gateway, Proxy, ProxyKind};
use crate::theme;
use crate::vault::Vault;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Paths,
    MasterPassword,
    Lock,
    Credentials,
    Backup,
    Icons,
    Snippets,
    Appearance,
    /// Where the tab bar and the Session Manager are.
    Layout,
    Logging,
    SshOptions,
    Files,
    Proxies,
    /// Gateways from plugins (a bastion with its own menu).
    Gateways,
    Updates,
    Plugins,
    About,
    Command,
    Scrolling,
    Keys,
}

/// Tabs along the top, and the pages under each of them.
type Group = (&'static str, &'static [(Page, &'static str)]);
const TREE: [Group; 7] = [
    (
        "Session",
        &[
            (Page::Paths, "Paths"),
            (Page::MasterPassword, "Master Password"),
            (Page::Lock, "Lock"),
            (Page::Credentials, "Credentials"),
            (Page::Backup, "Export / Import"),
            (Page::Updates, "Updates"),
        ],
    ),
    ("Logging", &[(Page::Logging, "Logging")]),
    (
        "Terminal",
        &[
            (Page::Command, "Local shell"),
            (Page::Scrolling, "Scrolling"),
            (Page::Keys, "Keyboard"),
            (Page::Snippets, "Snippets"),
        ],
    ),
    (
        "Window",
        &[
            (Page::Appearance, "Appearance"),
            (Page::Layout, "Tabs and panels"),
            (Page::Icons, "Icons"),
        ],
    ),
    (
        "Connection",
        &[
            (Page::SshOptions, "SSH"),
            (Page::Files, "Files (SFTP)"),
            (Page::Proxies, "Proxies"),
        ],
    ),
    ("Plugins", &[(Page::Plugins, "Plugins")]),
    ("About", &[(Page::About, "About")]),
];

/// A text-size slider that applies the size when the handle is let go.
/// Changing it while dragging resizes the page under the pointer, which
/// makes the handle jump back and forth.
fn size_slider(ui: &mut egui::Ui, salt: &str, value: &mut f32) -> egui::Response {
    let id = ui.make_persistent_id(salt);
    let mut shown = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(*value);
    let response = ui.add(egui::Slider::new(&mut shown, 9.0..=24.0).step_by(1.0));
    if response.dragged() {
        ui.data_mut(|d| d.insert_temp(id, shown));
    } else {
        ui.data_mut(|d| d.remove_temp::<f32>(id));
        *value = shown;
    }
    response
}

/// The category tree on the left, like the one of PuTTY.
fn category_tree(ui: &mut egui::Ui, page: &mut Page, gateways: Option<&str>) {
    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
        for (group, pages) in TREE {
            if pages.len() == 1 {
                let text = RichText::new(crate::lang::tr(group)).strong();
                if ui.selectable_label(*page == pages[0].0, text).clicked() {
                    *page = pages[0].0;
                }
                continue;
            }
            let extra = gateways.filter(|_| group == "Connection");
            let holds = pages.iter().any(|(p, _)| p == page)
                || (extra.is_some() && *page == Page::Gateways);
            egui::CollapsingHeader::new(RichText::new(crate::lang::tr(group)).strong())
                .id_salt(("options group", group))
                .default_open(holds)
                .show(ui, |ui| {
                    for &(p, name) in pages {
                        if ui
                            .selectable_label(*page == p, crate::lang::tr(name))
                            .clicked()
                        {
                            *page = p;
                        }
                    }
                    if let Some(name) = extra
                        && ui.selectable_label(*page == Page::Gateways, name).clicked()
                    {
                        *page = Page::Gateways;
                    }
                });
        }
    });
}

#[derive(Default)]
struct KeePassForm {
    database: String,
    key_file: String,
    password: Zeroizing<String>,
    repeat: Zeroizing<String>,
    error: String,
    filter: String,
}

#[derive(Default)]
struct MasterForm {
    current: Zeroizing<String>,
    new: Zeroizing<String>,
    repeat: Zeroizing<String>,
    error: String,
}

#[derive(Default)]
struct FileForm {
    path: String,
    password: Zeroizing<String>,
    repeat: Zeroizing<String>,
    with_settings: bool,
    /// Export: the sessions and settings. Import: not used.
    with_config: bool,
    /// Export: the KeePass database. Import: restore it when the file has one.
    with_db: bool,
    message: String,
    failed: bool,
}

struct GatewayEdit {
    index: Option<usize>,
    draft: Gateway,
    port: String,
    sftp_port: String,
    /// A new password to save into KeePass for the gateway.
    password: Zeroizing<String>,
    /// A one-time code key to save into the KeePass entry.
    otp_key: Zeroizing<String>,
    search: String,
    error: String,
}

struct ProxyEdit {
    /// `None` for a new proxy.
    index: Option<usize>,
    draft: Proxy,
    port: String,
    search: String,
    error: String,
}

pub struct OptionsState {
    page: Page,
    keepass: KeePassForm,
    master: MasterForm,
    export: FileForm,
    import: FileForm,
    proxy: Option<ProxyEdit>,
    proxy_selected: Option<usize>,
    gateway: Option<GatewayEdit>,
    gateway_selected: Option<usize>,
}

fn home_file(name: &str) -> String {
    directories::UserDirs::new()
        .map(|d| d.home_dir().join(name))
        .unwrap_or_else(|| PathBuf::from(name))
        .display()
        .to_string()
}

impl OptionsState {
    pub fn new(page: Page, app: &App) -> Self {
        let mut database = app.settings.keepass_database.clone();
        if database.is_empty() {
            database = app
                .path
                .with_file_name("passwords.kdbx")
                .display()
                .to_string();
        }
        Self {
            page,
            keepass: KeePassForm {
                database,
                key_file: app.settings.keepass_key_file.clone(),
                ..Default::default()
            },
            master: MasterForm::default(),
            export: FileForm {
                path: home_file("tabterm-export.json"),
                with_config: true,
                with_db: true,
                ..Default::default()
            },
            import: FileForm {
                path: home_file("tabterm-export.json"),
                with_settings: true,
                with_db: true,
                ..Default::default()
            },
            proxy: None,
            proxy_selected: None,
            gateway: None,
            gateway_selected: None,
        }
    }
}

fn path_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(label);
    ui.add(
        egui::Label::new(RichText::new(value).monospace())
            .wrap()
            .selectable(true),
    );
    ui.end_row();
}

fn note(ui: &mut egui::Ui, text: &str, failed: bool) {
    if text.is_empty() {
        return;
    }
    if failed {
        ui.colored_label(ui.visuals().error_fg_color, text);
    } else {
        ui.label(text);
    }
}

fn page_keys(ui: &mut egui::Ui, settings: &mut crate::settings::Settings) {
    page_title(ui, &crate::lang::tr("Keybindings"));
    ui.label(crate::lang::tr(
        "Panes work like tmux: press the prefix key, release it, then press one key. \
         Press the prefix twice to send it to the program (also for a tmux on the server).",
    ));
    ui.add_space(6.0);
    crate::menu::title(ui, crate::lang::tr("Terminal keys"));
    crate::menu::check(
        ui,
        &mut settings.keyboard.backspace_ctrl_h,
        crate::lang::tr("Backspace sends Ctrl-H (8) instead of 127"),
    );
    crate::menu::check(
        ui,
        &mut settings.keyboard.rxvt_home_end,
        crate::lang::tr("Home and End send ESC [ 1 ~ and ESC [ 4 ~ (rxvt)"),
    );
    ui.horizontal(|ui| {
        ui.label(crate::lang::tr("Function keys"));
        let current = crate::keys::FunctionKeys::ALL
            .iter()
            .find(|(f, _)| *f == settings.keyboard.function)
            .map_or("", |(_, n)| *n);
        egui::ComboBox::from_id_salt("fn_keys")
            .selected_text(current)
            .show_ui(ui, |ui| {
                for (f, name) in crate::keys::FunctionKeys::ALL {
                    ui.selectable_value(&mut settings.keyboard.function, f, name);
                }
            });
    });
    ui.weak(crate::lang::tr(
        "Change these only if a server or device sends the wrong characters (for example \
         Backspace showing ^H, or Home and End not working). The defaults are what most \
         systems expect. Keys pressed with Shift, Ctrl or Alt keep the xterm form.",
    ));
    ui.add_space(8.0);
    crate::menu::title(ui, crate::lang::tr("Panes"));
    ui.horizontal(|ui| {
        ui.label(crate::lang::tr("Prefix"));
        let name = |p: &str| match p {
            "ctrl+b" => "Ctrl+B",
            "ctrl+a" => "Ctrl+A",
            "ctrl+space" => "Ctrl+Space",
            _ => "Off",
        };
        egui::ComboBox::from_id_salt("pane prefix")
            .selected_text(name(&settings.pane_prefix))
            .show_ui(ui, |ui| {
                for p in ["ctrl+b", "ctrl+a", "ctrl+space", "off"] {
                    ui.selectable_value(&mut settings.pane_prefix, p.to_string(), name(p));
                }
            });
    });
    ui.add_space(8.0);
    ui.label(RichText::new("Shortcuts you can change").strong());
    let capture_id = ui.make_persistent_id("key capture");
    let note_id = ui.make_persistent_id("key note");
    let mut capturing: Option<String> = ui.data(|d| d.get_temp(capture_id));
    let mut note: String = ui.data(|d| d.get_temp(note_id)).unwrap_or_default();
    // The key that was pressed while one is being asked for.
    let pressed = capturing.is_some().then(|| {
        ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        })
    });
    if let (Some(id), Some(Some((key, mods)))) = (capturing.clone(), pressed) {
        if key == egui::Key::Escape && !mods.any() {
            capturing = None;
            note.clear();
        } else {
            let combo = keybind::Combo {
                ctrl: mods.ctrl,
                shift: mods.shift,
                alt: mods.alt,
                key,
            };
            let function_key = matches!(
                key,
                egui::Key::F1
                    | egui::Key::F2
                    | egui::Key::F3
                    | egui::Key::F4
                    | egui::Key::F5
                    | egui::Key::F6
                    | egui::Key::F7
                    | egui::Key::F8
                    | egui::Key::F9
                    | egui::Key::F10
                    | egui::Key::F11
                    | egui::Key::F12
            );
            if !(mods.ctrl || mods.alt || function_key) {
                note = "Use Ctrl or Alt together with a key, so that typing is not caught.".into();
            } else if let Some(other) = keybind::taken_by(&settings.keys, &id, &combo) {
                note = format!("{} is already used for {other}.", combo.label());
            } else {
                if combo.text() == keybind::default_of(&id) {
                    settings.keys.remove(&id);
                } else {
                    settings.keys.insert(id, combo.text());
                }
                capturing = None;
                note.clear();
            }
        }
    }
    egui::Grid::new("keys")
        .num_columns(4)
        .spacing([16.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            for (id, name, default) in keybind::ACTIONS {
                ui.label(name);
                let current = keybind::combo(&settings.keys, id);
                let asking = capturing.as_deref() == Some(id);
                let text = if asking {
                    "Press the keys…".to_string()
                } else {
                    current.map_or("Off".to_string(), |c| c.label())
                };
                if ui
                    .add_sized(
                        [170.0, 22.0],
                        egui::Button::new(RichText::new(text).monospace()).selected(asking),
                    )
                    .on_hover_text(crate::lang::tr(
                        "Click, then press the new shortcut. Esc cancels.",
                    ))
                    .clicked()
                {
                    capturing = (!asking).then(|| id.to_string());
                    note.clear();
                }
                if ui
                    .add_enabled(
                        settings.keys.contains_key(id),
                        egui::Button::new(crate::lang::tr("Default")),
                    )
                    .on_hover_text(
                        keybind::Combo::parse(default).map_or(String::new(), |c| c.label()),
                    )
                    .clicked()
                {
                    settings.keys.remove(id);
                }
                if ui
                    .add_enabled(current.is_some(), egui::Button::new(crate::lang::tr("Off")))
                    .clicked()
                {
                    settings.keys.insert(id.to_string(), "none".into());
                }
                ui.end_row();
            }
        });
    if !note.is_empty() {
        ui.colored_label(ui.visuals().warn_fg_color, &note);
    }
    ui.add_space(10.0);
    ui.label(RichText::new("Fixed").strong());
    egui::Grid::new("fixed keys")
        .num_columns(2)
        .spacing([24.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            for (action, keys) in [
                ("Split: side by side", "prefix  %"),
                ("Split: one above the other", "prefix  \""),
                ("Move to the pane", "prefix  arrows"),
                ("Next pane", "prefix  o"),
                ("Close pane", "prefix  x"),
                ("Zoom pane (toggle)", "prefix  z"),
                ("New local terminal", "prefix  c"),
                ("Next / previous tab", "prefix  n / p"),
                ("Go to tab 1-9", "prefix  1 ... 9"),
                ("Paste", "Shift+Insert"),
                ("Edit file in SFTP", "F4"),
                ("View file in SFTP", "F3"),
                ("Save in the editor", "Ctrl+S"),
            ] {
                ui.label(action);
                ui.label(RichText::new(keys).monospace());
                ui.end_row();
            }
        });
    ui.data_mut(|d| {
        match capturing {
            Some(id) => {
                d.insert_temp(capture_id, id);
            }
            None => d.remove::<String>(capture_id),
        }
        d.insert_temp(note_id, note);
    });
}

fn page_about(ui: &mut egui::Ui) {
    page_title(ui, &crate::lang::tr("tabterm"));
    ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
    ui.add_space(4.0);
    ui.label(crate::lang::tr(
        "A tabbed SSH and serial session manager for Windows and Linux. \
         Written by Claude (Anthropic) for a user who wanted tabs in PuTTY.",
    ));
    ui.add_space(4.0);
    ui.hyperlink("https://github.com/Abdukosim/tabterm");
    ui.label(crate::lang::tr("License: MIT OR Apache-2.0"));
}

/// A drop-down with the entries of the KeePass database.
fn entry_picker(
    ui: &mut egui::Ui,
    id: &str,
    entries: &[crate::keystore::Found],
    value: &mut String,
    search: &str,
    none: &str,
) {
    let describe = |title: &str, user: &str| {
        if user.is_empty() {
            title.to_string()
        } else {
            format!("{title} ({user})")
        }
    };
    let current = entries
        .iter()
        .find(|e| e.id == *value)
        .map_or_else(|| none.to_string(), |e| describe(&e.title, &e.user));
    egui::ComboBox::from_id_salt(id)
        .width(280.0)
        .truncate()
        .selected_text(current)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, String::new(), none);
            let wanted = search.to_lowercase();
            for entry in entries {
                let text = describe(&entry.title, &entry.user);
                if text.to_lowercase().contains(&wanted) {
                    ui.selectable_value(value, entry.id.clone(), text);
                }
            }
        });
}

fn page_title(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(18.0).strong());
    ui.add_space(4.0);
}

impl App {
    /// Draws the dialog; returns false when it should close.
    pub fn options_ui(&mut self, ui: &mut egui::Ui, state: &mut OptionsState) -> bool {
        let mut keep = true;
        let gateway_label = self.gateway_label();
        // As tall as the window allows, and wider than before.
        let height = (ui.ctx().content_rect().height() - 230.0).clamp(400.0, 760.0);
        ui.horizontal_top(|ui| {
            egui::Frame::new()
                .fill(ui.visuals().faint_bg_color)
                .stroke(egui::Stroke::new(
                    1.0,
                    ui.visuals().widgets.noninteractive.bg_stroke.color,
                ))
                .corner_radius(3)
                .inner_margin(6)
                .show(ui, |ui| {
                    ui.set_width(190.0);
                    egui::ScrollArea::vertical()
                        .id_salt("options tree")
                        .max_height(height)
                        .min_scrolled_height(height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.vertical(|ui| {
                                category_tree(ui, &mut state.page, gateway_label.as_deref())
                            });
                        });
                });
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.set_width(700.0);
                egui::ScrollArea::vertical()
                    .id_salt(("options page", state.page as u8))
                    .max_height(height)
                    .min_scrolled_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(684.0);
                        match state.page {
                            Page::Paths => self.page_paths(ui),
                            Page::MasterPassword => self.page_master(ui, &mut state.master),
                            Page::Lock => self.page_lock(ui),
                            Page::Credentials => self.page_credentials(ui, &mut state.keepass),
                            Page::Backup => {
                                self.page_backup(ui, &mut state.export, &mut state.import)
                            }
                            Page::Icons => self.page_icons(ui),
                            Page::Snippets => self.page_snippets(ui),
                            Page::Appearance => self.page_appearance(ui),
                            Page::Layout => self.page_layout(ui),
                            Page::Logging => self.page_logging(ui),
                            Page::SshOptions => self.page_ssh(ui),
                            Page::Files => self.page_files(ui),
                            Page::Proxies => {
                                self.page_proxies(ui, &mut state.proxy, &mut state.proxy_selected)
                            }
                            Page::Gateways => self.page_gateways(
                                ui,
                                &mut state.gateway,
                                &mut state.gateway_selected,
                            ),
                            Page::Updates => self.page_updates(ui),
                            Page::Plugins => self.page_plugins(ui),
                            Page::About => page_about(ui),
                            Page::Command => self.page_command(ui),
                            Page::Scrolling => self.page_scrolling(ui),
                            Page::Keys => page_keys(ui, &mut self.settings),
                        }
                    });
            });
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(crate::lang::tr("  Close  ")).clicked() {
                    keep = false;
                }
            });
        });
        if ui.input(|i| i.key_pressed(Key::Escape)) && state.proxy.is_none() {
            keep = false;
        }
        if !keep {
            self.save_settings();
        }
        keep
    }

    fn page_paths(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Configuration Paths"));
        let sessions = self.path.display().to_string();
        let settings = self.settings_path.display().to_string();
        egui::Grid::new("paths")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                path_row(ui, "Sessions", &sessions);
                path_row(ui, "Settings", &settings);
                let database = &self.settings.keepass_database;
                path_row(
                    ui,
                    "Passwords",
                    if database.is_empty() {
                        "(none)"
                    } else {
                        database
                    },
                );
            });
        ui.add_space(6.0);
        ui.weak(crate::lang::tr(
            "Set the TABTERM_CONFIG environment variable to keep the sessions \
             file somewhere else.",
        ));
        ui.weak(if self.vault.is_some() {
            "The sessions file is encrypted with the master password."
        } else {
            "The sessions file is not encrypted. Set a master password to encrypt it."
        });
    }

    fn page_master(&mut self, ui: &mut egui::Ui, form: &mut MasterForm) {
        let active = self.vault.is_some();
        page_title(ui, &crate::lang::tr("Master Password"));
        ui.label(crate::lang::tr(
            "Encrypts the sessions file, and can open the KeePass database as well. \
             It cannot be recovered: if you forget it, the saved sessions are lost.",
        ));
        ui.add_space(6.0);
        egui::Grid::new("master")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                if active {
                    secret(ui, &crate::lang::tr("Current"), &mut form.current);
                }
                secret(ui, &crate::lang::tr("New"), &mut form.new);
                secret(ui, &crate::lang::tr("Repeat new"), &mut form.repeat);
            });
        note(ui, &form.error, true);
        ui.horizontal(|ui| {
            let set = ui.button(if active { "Change" } else { "Set" }).clicked();
            let remove = active && ui.button(crate::lang::tr("Remove")).clicked();
            if !(set || remove) {
                return;
            }
            if !self.can_save() {
                form.error = "The sessions file could not be read.".into();
            } else if self
                .vault
                .as_ref()
                .is_some_and(|v| !v.matches(&form.current))
            {
                form.error = "The current password is wrong.".into();
            } else if set && form.new.chars().count() < MIN_PASSWORD {
                form.error = format!("Use at least {MIN_PASSWORD} characters.");
            } else if set && *form.new != *form.repeat {
                form.error = "The new passwords differ.".into();
            } else {
                let vault = if set {
                    Vault::create(&form.new).map(Some)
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
                        self.set_master(set.then_some(form.new.as_str()));
                        *form = MasterForm::default();
                        form.error = if set {
                            String::new()
                        } else {
                            "The master password was removed.".into()
                        };
                    }
                    Err(e) => form.error = format!("{e:#}"),
                }
            }
        });
        if self.vault.is_some() && self.settings.master_opens_keepass {
            ui.add_space(6.0);
            ui.weak(crate::lang::tr(
                "This password is also tried on the KeePass database.",
            ));
        }
    }

    fn page_credentials(&mut self, ui: &mut egui::Ui, form: &mut KeePassForm) {
        page_title(ui, &crate::lang::tr("Credentials"));
        ui.label(crate::lang::tr(
            "Saved server passwords are kept in a KeePass database. You can open it \
             with KeePass or KeePassXC. Drag a file here to choose it.",
        ));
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
                &mut form.database
            } else {
                &mut form.key_file
            };
            *target = path.display().to_string();
        }
        ui.add_space(6.0);
        let file = PathBuf::from(form.database.trim());
        let exists = file.is_file();
        let open = self.keepass.as_ref().is_some_and(|k| k.path() == file);
        let mut enter = false;
        egui::Grid::new("keepass")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Database"));
                ui.add(egui::TextEdit::singleline(&mut form.database).desired_width(330.0));
                ui.end_row();
                if exists {
                    ui.label(crate::lang::tr("Key file"));
                    ui.add(
                        egui::TextEdit::singleline(&mut form.key_file)
                            .hint_text("optional")
                            .desired_width(330.0),
                    );
                    ui.end_row();
                }
                if !open {
                    ui.label(crate::lang::tr("Password"));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut *form.password)
                            .password(true)
                            .desired_width(220.0),
                    );
                    enter = exists && field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.end_row();
                    if !exists {
                        secret(ui, &crate::lang::tr("Repeat"), &mut form.repeat);
                    }
                }
            });
        ui.weak(if open {
            "Unlocked."
        } else if exists {
            "Locked."
        } else {
            "This file does not exist yet: it will be created."
        });
        note(ui, &form.error, true);
        ui.horizontal(|ui| {
            if !open {
                let label = if exists { "Unlock" } else { "Create" };
                if ui.button(label).clicked() || enter {
                    let key_file = if exists { form.key_file.trim() } else { "" };
                    let result = if file.as_os_str().is_empty() {
                        Err(anyhow::anyhow!("Enter the file name."))
                    } else if exists {
                        KeePass::open(&file, &form.password, key_file)
                    } else if form.password.chars().count() < MIN_PASSWORD {
                        Err(anyhow::anyhow!("Use at least {MIN_PASSWORD} characters."))
                    } else if *form.password != *form.repeat {
                        Err(anyhow::anyhow!("The passwords differ."))
                    } else {
                        KeePass::create(&file, &form.password)
                    };
                    match result {
                        Ok(keepass) => {
                            self.keepass = Some(keepass);
                            self.settings.keepass_database = file.display().to_string();
                            self.settings.keepass_key_file = key_file.to_string();
                            self.save_settings();
                            form.password = Zeroizing::default();
                            form.repeat = Zeroizing::default();
                            form.error.clear();
                        }
                        Err(e) => form.error = format!("{e:#}"),
                    }
                }
                if let Some(master) = &self.master
                    && ui
                        .button(crate::lang::tr("Use master password"))
                        .on_hover_text(crate::lang::tr("Fills in the master password"))
                        .clicked()
                {
                    form.password = Zeroizing::new(master.to_string());
                    form.repeat = Zeroizing::new(master.to_string());
                }
            }
            if !self.settings.keepass_database.is_empty()
                && ui.button(crate::lang::tr("Stop using")).clicked()
            {
                // The file itself stays where it is.
                self.keepass = None;
                self.settings.keepass_database.clear();
                self.settings.keepass_key_file.clear();
                self.save_settings();
            }
            if open && ui.button(crate::lang::tr("Lock")).clicked() {
                self.lock_keepass();
            }
        });

        ui.add_space(8.0);
        ui.separator();
        if self.vault.is_some()
            && crate::menu::check(
                ui,
                &mut self.settings.master_opens_keepass,
                crate::lang::tr("Unlock this database together with the master password"),
            )
            .on_hover_text(crate::lang::tr(
                "The database password is kept inside the encrypted sessions file, \
                     so it may differ from the master password.",
            ))
            .changed()
        {
            self.save_settings();
            let on = self.settings.master_opens_keepass;
            self.remember_keepass_password(on);
        }
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Tag for hosts"));
            let tag = ui.add(
                egui::TextEdit::singleline(&mut self.settings.keepass_tag)
                    .desired_width(120.0)
                    .hint_text("tabterm"),
            );
            if tag.lost_focus() {
                self.settings.keepass_tag = self.settings.keepass_tag.trim().to_string();
                self.save_settings();
            }
        });
        ui.weak(crate::lang::tr(
            "Entries with this tag are suggested when you type in \"Enter host\". \
             New passwords saved by tabterm get it automatically.",
        ));
        self.entry_table(ui, form);
    }

    /// The entries of the database with a switch for the tag.
    fn entry_table(&mut self, ui: &mut egui::Ui, form: &mut KeePassForm) {
        let tag = self.settings.keepass_tag.trim().to_string();
        let Some(keepass) = &mut self.keepass else {
            return;
        };
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Entries").strong());
            ui.add(
                egui::TextEdit::singleline(&mut form.filter)
                    .hint_text("find")
                    .desired_width(180.0),
            );
        });
        if tag.is_empty() {
            ui.weak(crate::lang::tr("Enter a tag above to mark entries."));
            return;
        }
        let writable = keepass.writable();
        if !writable {
            ui.weak(crate::lang::tr(
                "KDBX 3 databases are read only: tags cannot be changed here.",
            ));
        }
        let wanted = form.filter.to_lowercase();
        let entries = keepass.entries();
        let mut toggle = None;
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("entries")
                .max_height(150.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Grid::new("entry list")
                        .num_columns(4)
                        .striped(true)
                        .spacing([14.0, 4.0])
                        .show(ui, |ui| {
                            ui.weak(crate::lang::tr("Title"));
                            ui.weak(crate::lang::tr("User"));
                            ui.weak(crate::lang::tr("Host"));
                            ui.weak(format!("Tag \"{tag}\""));
                            ui.end_row();
                            for entry in &entries {
                                let host = entry
                                    .target()
                                    .map(|(h, p)| if p == 22 { h } else { format!("{h}:{p}") })
                                    .unwrap_or_default();
                                let hay =
                                    format!("{} {} {host}", entry.title, entry.user).to_lowercase();
                                if !hay.contains(&wanted) {
                                    continue;
                                }
                                ui.label(&entry.title);
                                ui.label(&entry.user);
                                ui.label(host);
                                let mut on = entry.has_tag(&tag);
                                if ui
                                    .add_enabled(writable, egui::Checkbox::without_text(&mut on))
                                    .changed()
                                {
                                    toggle = Some((entry.id.clone(), on));
                                }
                                ui.end_row();
                            }
                        });
                });
        });
        if let Some((id, on)) = toggle
            && let Err(e) = keepass.set_tag(&id, &tag, on)
        {
            form.error = format!("{e:#}");
        }
    }

    fn page_backup(&mut self, ui: &mut egui::Ui, export: &mut FileForm, import: &mut FileForm) {
        page_title(ui, &crate::lang::tr("Export / Import"));
        ui.label(crate::lang::tr(
            "Saves the sessions, groups, proxies and settings, and the KeePass database with \
             the passwords, in one file, to move them to another computer.",
        ));
        ui.add_space(8.0);
        ui.label(RichText::new("Export").strong());
        crate::menu::check(
            ui,
            &mut export.with_config,
            crate::lang::tr("Sessions, groups, proxies and settings"),
        );
        let has_db = !self.settings.keepass_database.trim().is_empty();
        ui.add_enabled_ui(has_db, |ui| {
            crate::menu::check(
                ui,
                &mut export.with_db,
                crate::lang::tr("KeePass database (the passwords)"),
            )
            .on_disabled_hover_text(crate::lang::tr("No KeePass database is set up."));
        });
        let with_db = has_db && export.with_db;
        if with_db {
            ui.weak(crate::lang::tr(
                "The database stays locked by its own master password. The export is \
                 encrypted too, so it needs a password below. The KeePass key file, if you \
                 use one, is not included: copy it yourself.",
            ));
        }
        ui.add_space(4.0);
        egui::Grid::new("export")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("File"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut export.path).desired_width(330.0));
                    if ui.button(crate::lang::tr("Browse…")).clicked() {
                        let start = PathBuf::from(export.path.trim());
                        let mut dialog = rfd::FileDialog::new()
                            .set_title("Save the export as")
                            .add_filter("tabterm export", &["json"]);
                        if let Some(name) = start.file_name() {
                            dialog = dialog.set_file_name(name.to_string_lossy());
                        }
                        if let Some(dir) = start.parent().filter(|d| d.is_dir()) {
                            dialog = dialog.set_directory(dir);
                        }
                        if let Some(file) = dialog.save_file() {
                            export.path = file.display().to_string();
                        }
                    }
                });
                ui.end_row();
                secret(ui, &crate::lang::tr("Password"), &mut export.password);
                if !export.password.is_empty() {
                    secret(ui, &crate::lang::tr("Repeat"), &mut export.repeat);
                }
            });
        ui.weak(if with_db {
            "The password is required: it encrypts the whole file."
        } else {
            "A password is optional; with it the file is encrypted."
        });
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Export")).clicked() {
                let path = PathBuf::from(export.path.trim());
                let password = (!export.password.is_empty()).then(|| export.password.as_str());
                let result = if !export.with_config && !with_db {
                    Err(anyhow::anyhow!("Choose what to export."))
                } else if with_db && password.is_none() {
                    Err(anyhow::anyhow!(
                        "Enter a password: the file holds the KeePass database."
                    ))
                } else if export.path.trim().is_empty() {
                    Err(anyhow::anyhow!("Enter the file name."))
                } else if path.exists() {
                    Err(anyhow::anyhow!(
                        "{} already exists. Choose another name or delete it.",
                        path.display()
                    ))
                } else if password.is_some() && export.password.chars().count() < MIN_PASSWORD {
                    Err(anyhow::anyhow!("Use at least {MIN_PASSWORD} characters."))
                } else if password.is_some() && *export.password != *export.repeat {
                    Err(anyhow::anyhow!("The passwords differ."))
                } else {
                    let db = std::path::PathBuf::from(self.settings.keepass_database.trim());
                    crate::audit::log("settings export", &path.display().to_string());
                    backup::export(
                        &path,
                        &self.store,
                        &self.settings,
                        backup::Parts {
                            config: export.with_config,
                            keepass: with_db.then_some(db.as_path()),
                        },
                        password,
                    )
                };
                export.failed = result.is_err();
                export.message = match result {
                    Ok(()) => format!("Saved to {}", path.display()),
                    Err(e) => format!("{e:#}"),
                };
            }
        });
        note(ui, &export.message, export.failed);

        ui.add_space(10.0);
        ui.separator();
        ui.label(RichText::new("Import").strong());
        egui::Grid::new("import")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("File"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut import.path).desired_width(330.0));
                    if ui.button(crate::lang::tr("Browse…")).clicked() {
                        let start = PathBuf::from(import.path.trim());
                        let mut dialog = rfd::FileDialog::new().set_title("Choose the export file");
                        if let Some(dir) = start.parent().filter(|d| d.is_dir()) {
                            dialog = dialog.set_directory(dir);
                        }
                        if let Some(file) = dialog.pick_file() {
                            import.path = file.display().to_string();
                        }
                    }
                });
                ui.end_row();
                secret(ui, &crate::lang::tr("Password"), &mut import.password);
            });
        crate::menu::check(
            ui,
            &mut import.with_settings,
            crate::lang::tr("Also take over the program settings"),
        );
        crate::menu::check(
            ui,
            &mut import.with_db,
            crate::lang::tr("Restore the KeePass database, if the file has one"),
        );
        ui.weak(crate::lang::tr(
            "Only sessions that are missing are added; nothing is deleted. A restored \
             database is saved as a new file next to the sessions file; it is used only \
             when none is set up yet.",
        ));
        if ui.button(crate::lang::tr("Import")).clicked() {
            let path = PathBuf::from(import.path.trim());
            let result = if !self.can_save() {
                Err(anyhow::anyhow!("The sessions file could not be read."))
            } else if backup::is_encrypted(&path).unwrap_or(false) && import.password.is_empty() {
                Err(anyhow::anyhow!(
                    "This file is encrypted: enter its password."
                ))
            } else {
                crate::audit::log("settings import", &path.display().to_string());
                backup::import(&path, &import.password)
            };
            match result {
                Ok(mut found) => {
                    let database = found.keepass.take();
                    let merged = backup::merge(
                        &mut self.store,
                        &mut self.settings,
                        found,
                        import.with_settings,
                    );
                    let mut restored = String::new();
                    if let (true, Some((name, bytes))) = (import.with_db, database) {
                        let dir = self.path.with_file_name("keepass");
                        restored = match backup::restore_keepass(
                            &dir,
                            &mut self.settings,
                            &name,
                            &bytes,
                        ) {
                            Ok((path, true)) => {
                                format!(
                                    " KeePass database saved as {} and now in use.",
                                    path.display()
                                )
                            }
                            Ok((path, false)) => format!(
                                " KeePass database saved as {} (not switched on: another one is in use).",
                                path.display()
                            ),
                            Err(e) => format!(" The KeePass database was not restored: {e:#}"),
                        };
                    }
                    self.save();
                    self.save_settings();
                    self.apply_theme(ui.ctx());
                    self.apply_font(ui.ctx());
                    import.failed = false;
                    import.message = format!(
                        "Added {} session(s) and {} prox(ies); skipped {}.{restored}",
                        merged.sessions, merged.proxies, merged.skipped
                    );
                    import.password = Zeroizing::default();
                }
                Err(e) => {
                    import.failed = true;
                    import.message = format!("{e:#}");
                }
            }
        }
        note(ui, &import.message, import.failed);
    }

    fn page_logging(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Session Logging"));
        ui.label(crate::lang::tr(
            "Everything a session shows (input and output, without colours) is written \
             to a log file. Logs may contain sensitive data: keep the folder private.",
        ));
        ui.add_space(8.0);
        let before = self.settings.clone();
        let default_dir = self.log_dir().display().to_string();
        crate::menu::check(
            ui,
            &mut self.settings.log_sessions,
            crate::lang::tr("Write a log file for every session"),
        );
        ui.add_space(6.0);
        egui::Grid::new("logging")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Folder"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.log_dir)
                        .hint_text(default_dir)
                        .desired_width(360.0),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Largest file"));
                ui.add(
                    egui::DragValue::new(&mut self.settings.log_max_mb)
                        .range(1..=1000)
                        .suffix(" MB"),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Keep for"));
                ui.add(
                    egui::DragValue::new(&mut self.settings.log_keep_days)
                        .range(1..=3650)
                        .suffix(" days"),
                );
                ui.end_row();
            });
        ui.weak(crate::lang::tr(
            "A file that reaches the largest size continues in a new part. Older files \
             are deleted whenever a new log is started.",
        ));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Delete old logs now")).clicked() {
                let n = crate::sessionlog::clean_old(&self.log_dir(), self.settings.log_keep_days);
                ui.data_mut(|d| {
                    d.insert_temp(
                        ui.make_persistent_id("log note"),
                        format!("Deleted {n} old log file(s)."),
                    )
                });
            }
            if ui.button(crate::lang::tr("Open folder")).clicked() {
                let dir = self.log_dir();
                let _ = std::fs::create_dir_all(&dir);
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab(format!("file://{}", dir.display())));
            }
        });
        if let Some(note) = ui.data(|d| d.get_temp::<String>(ui.make_persistent_id("log note"))) {
            ui.weak(note);
        }
        ui.add_space(14.0);
        ui.separator();
        crate::menu::title(ui, crate::lang::tr("Audit log"));
        ui.weak(crate::lang::tr(
            "One line for each start, lock, connection, file transfer and change of sessions, with the time and the user of this computer. Passwords and keys are never written.",
        ));
        crate::menu::check(
            ui,
            &mut self.settings.audit_on,
            crate::lang::tr("Write the audit log"),
        );
        let audit_dir = self.settings_dir();
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Largest file"));
            ui.add(
                egui::DragValue::new(&mut self.settings.audit_max_mb)
                    .range(1..=1024)
                    .suffix(" MB"),
            );
        });
        let used = crate::audit::size(&audit_dir);
        ui.horizontal(|ui| {
            ui.label(format!(
                "{}: {}",
                crate::lang::tr("Size now"),
                crate::sftp_view::size_text(used)
            ));
            if ui.button(crate::lang::tr("Open folder")).clicked() {
                let _ = std::fs::create_dir_all(&audit_dir);
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                    "file://{}",
                    audit_dir.display()
                )));
            }
            if ui.button(crate::lang::tr("Clear audit log")).clicked() {
                crate::audit::clear(&audit_dir);
            }
        });
        ui.weak(format!(
            "{}: {}",
            crate::lang::tr("File"),
            crate::audit::file_in(&audit_dir).display()
        ));
        ui.weak(crate::lang::tr(
            "When the file reaches the largest size, it continues in a new file; one older file is kept.",
        ));
        if self.settings != before {
            self.save_settings();
        }
    }

    fn page_command(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Command"));
        ui.label(crate::lang::tr("Program of \"New Local Terminal\" (File menu, Ctrl+Shift+T). Leave empty for the default."));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Local shell"));
            ui.add(
                egui::TextEdit::singleline(&mut self.settings.local_shell)
                    .hint_text(if cfg!(windows) { "cmd.exe" } else { "$SHELL" })
                    .desired_width(300.0),
            );
        });
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Presets"));
            let presets: &[&str] = if cfg!(windows) {
                &["cmd.exe", "powershell.exe", "pwsh.exe", "wsl.exe"]
            } else {
                &["/bin/bash", "/bin/zsh", "/bin/sh", "fish"]
            };
            for preset in presets {
                if ui.button(*preset).clicked() {
                    self.settings.local_shell = (*preset).to_string();
                }
            }
            if ui.button(crate::lang::tr("Default")).clicked() {
                self.settings.local_shell.clear();
            }
        });
        ui.add_space(4.0);
        ui.weak(crate::lang::tr(
            "Arguments may follow the program, separated by spaces (for example \
             `bash -l`). A saved session of the type \"Local shell\" can have its own command.",
        ));
    }

    fn page_lock(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Lock"));
        ui.label(crate::lang::tr(
            "Locking hides every tab behind a password screen. The connections stay \
             open and keep running; the master password unlocks them again.",
        ));
        if self.vault.is_none() {
            ui.add_space(4.0);
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Locking needs a master password: set one under Master Password first.",
            );
        }
        ui.add_space(6.0);
        ui.label(crate::lang::tr("Lock after"));
        // A long slider: drag it and the minutes change.
        ui.spacing_mut().slider_width = (ui.available_width() - 150.0).clamp(200.0, 520.0);
        ui.add(
            egui::Slider::new(&mut self.settings.lock_minutes, 0..=240)
                .clamping(egui::SliderClamping::Never)
                .custom_formatter(|n, _| {
                    if n == 0.0 {
                        "never".to_string()
                    } else {
                        format!("{n} min idle")
                    }
                })
                .custom_parser(|text| {
                    text.trim()
                        .trim_end_matches("idle")
                        .trim()
                        .trim_end_matches("min")
                        .trim()
                        .parse::<f64>()
                        .ok()
                }),
        )
        .on_hover_text(crate::lang::tr(
            "Idle means no key press and no mouse movement. 0 = never.",
        ));
        ui.add_space(6.0);
        if ui
            .add_enabled(
                self.vault.is_some(),
                egui::Button::new(crate::lang::tr("Lock now")),
            )
            .on_hover_text(crate::lang::tr(
                "Ctrl+Shift+L, or the padlock in the toolbar",
            ))
            .clicked()
        {
            self.lock_screen();
        }
    }

    fn page_scrolling(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Scrolling"));
        egui::Grid::new("scrolling").num_columns(2).show(ui, |ui| {
            ui.label(crate::lang::tr("Scrollback"));
            ui.add(
                egui::DragValue::new(&mut self.settings.scrollback)
                    .range(100..=100_000)
                    .speed(100)
                    .suffix(" lines"),
            );
            ui.end_row();
        });
        ui.weak(crate::lang::tr(
            "A new size applies to new tabs. The scroll bar is on the right of the terminal.",
        ));
        ui.add_space(10.0);
        crate::menu::title(ui, crate::lang::tr("Mouse"));
        let changed = crate::menu::check(
            ui,
            &mut self.settings.right_click_paste,
            crate::lang::tr("Right click pastes (instead of opening a menu)"),
        )
        .changed();
        ui.weak(crate::lang::tr(
            "Middle click always pastes. Shift+Insert pastes with either setting.",
        ));
        let plain = crate::menu::check(
            ui,
            &mut self.settings.plain_paste,
            crate::lang::tr("Plain paste: no highlight, one Enter runs it"),
        )
        .on_hover_text(crate::lang::tr(
            "Sends the text as typed and leaves out its last line break, so the shell \
                 shows it unmarked and Enter runs it. Off: \"bracketed paste\", which a \
                 shell can show highlighted and waits for a second Enter.",
        ))
        .changed();
        let delay = ui
            .horizontal(|ui| {
                ui.label(crate::lang::tr("Pause between pasted lines"));
                ui.add(egui::Slider::new(&mut self.settings.paste_delay_ms, 0..=1000).suffix(" ms"))
                    .on_hover_text(crate::lang::tr(
                        "For switches and other devices that lose lines when many arrive at \
                         once. 0: paste everything at once.",
                    ))
                    .drag_stopped()
            })
            .inner;
        if plain || delay {
            self.save_settings();
        }
        if changed {
            self.save_settings();
        }
    }

    fn page_plugins(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Plugins"));
        let dir = crate::plugin::dir_of(&self.path);
        let note_id = ui.make_persistent_id("plugins note");
        let path_id = ui.make_persistent_id("plugins path");
        let pick_id = ui.make_persistent_id("plugins pick");
        let mut note: String = ui.data(|d| d.get_temp(note_id)).unwrap_or_default();
        let mut typed: String = ui.data(|d| d.get_temp(path_id)).unwrap_or_default();
        let mut picked: String = ui.data(|d| d.get_temp(pick_id)).unwrap_or_default();

        ui.label(crate::lang::tr(
            "A plugin adds a protocol, for example RDP, by starting a program of this \
             computer in a tab. Switch on only plugins you trust: an enabled plugin \
             starts the program written in its plugin.toml.",
        ));
        ui.add_space(4.0);
        let mut sources: Vec<std::path::PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut typed)
                    .hint_text("Plugin folder or plugin.toml (or drop it here)")
                    .desired_width(300.0),
            );
            if ui.button(crate::lang::tr("Install")).clicked() && !typed.trim().is_empty() {
                sources.push(std::path::PathBuf::from(typed.trim()));
                typed.clear();
            }
            if ui
                .button(crate::lang::tr("Load file…"))
                .on_hover_text(crate::lang::tr("Choose a plugin.toml"))
                .clicked()
                && let Some(file) = rfd::FileDialog::new()
                    .set_title("Choose a plugin file")
                    .add_filter("Plugin", &["toml"])
                    .pick_file()
            {
                sources.push(file);
            }
            if ui
                .button(crate::lang::tr("Load folder…"))
                .on_hover_text(crate::lang::tr("Choose a folder that has a plugin.toml"))
                .clicked()
                && let Some(folder) = rfd::FileDialog::new()
                    .set_title("Choose a plugin folder")
                    .pick_folder()
            {
                sources.push(folder);
            }
            if ui
                .button(crate::lang::tr("Install examples"))
                .on_hover_text(crate::lang::tr(
                    "A Telnet plugin, to see how a plugin looks",
                ))
                .clicked()
            {
                note = match crate::plugin::install_bundled(&dir) {
                    Ok(0) => "The examples are already installed.".to_string(),
                    Ok(n) => format!("Installed {n} example plugin(s). Switch them on below."),
                    Err(e) => format!("{e:#}"),
                };
                self.reload_plugins();
            }
        });
        for source in sources {
            note = match crate::plugin::install(&dir, &source) {
                Ok(name) => format!("Installed {name}. Switch it on below."),
                Err(e) => format!("{e:#}"),
            };
            self.reload_plugins();
        }
        if !note.is_empty() {
            ui.weak(&note);
        }
        for problem in &self.plugin_problems {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(240.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(228.0);
                    ui.set_min_height(230.0);
                    if self.plugins.is_empty() {
                        ui.weak(crate::lang::tr("No plugins installed."));
                    }
                    for plugin in &self.plugins {
                        let id = plugin.manifest.protocol.clone();
                        let mut on = self.settings.plugins_enabled.contains(&id);
                        ui.horizontal(|ui| {
                            if crate::menu::check(ui, &mut on, "").changed() {
                                if on {
                                    self.settings.plugins_enabled.push(id.clone());
                                } else {
                                    self.settings.plugins_enabled.retain(|p| *p != id);
                                }
                            }
                            if ui
                                .selectable_label(picked == id, &plugin.manifest.name)
                                .clicked()
                            {
                                picked = id.clone();
                            }
                        });
                    }
                });
            });
            ui.vertical(|ui| {
                let found = self.plugins.iter().find(|p| p.manifest.protocol == picked);
                let Some(plugin) = found else {
                    ui.weak(crate::lang::tr("Choose a plugin to see what it does."));
                    return;
                };
                let m = &plugin.manifest;
                ui.label(RichText::new(&m.name).strong());
                if !m.description.is_empty() {
                    ui.label(&m.description);
                }
                egui::Grid::new("plugin details")
                    .num_columns(2)
                    .spacing([12.0, 3.0])
                    .show(ui, |ui| {
                        ui.weak(crate::lang::tr("Protocol"));
                        ui.label(plugin.label());
                        ui.end_row();
                        if !m.version.is_empty() {
                            ui.weak(crate::lang::tr("Version"));
                            ui.label(&m.version);
                            ui.end_row();
                        }
                        if !m.author.is_empty() {
                            ui.weak(crate::lang::tr("Author"));
                            ui.label(&m.author);
                            ui.end_row();
                        }
                        ui.weak(crate::lang::tr("Folder"));
                        ui.label(plugin.dir.display().to_string());
                        ui.end_row();
                    });
                if !plugin.supported() {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "This plugin has no program for this operating system.",
                    );
                }
                let in_use = self.store.sessions.iter().any(|s| s.protocol == m.protocol);
                ui.add_space(6.0);
                let protocol = m.protocol.clone();
                if ui
                    .add_enabled(!in_use, egui::Button::new(crate::lang::tr("Remove")))
                    .on_disabled_hover_text(crate::lang::tr("Sessions still use this protocol."))
                    .clicked()
                {
                    crate::plugin::remove(&dir, &protocol);
                    self.settings.plugins_enabled.retain(|p| *p != protocol);
                    picked.clear();
                    self.reload_plugins();
                }
            });
        });
        ui.data_mut(|d| {
            d.insert_temp(note_id, note);
            d.insert_temp(path_id, typed);
            d.insert_temp(pick_id, picked);
        });
    }

    fn page_snippets(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Snippets"));
        ui.label(crate::lang::tr(
            "Commands you use often. Pick one in the Snippets menu to type it into the \
             active terminal. Write a name like Linux/Disk usage to put it in a submenu. \
             They are saved as plain text: do not put passwords here.",
        ));
        ui.add_space(6.0);
        let sel_id = ui.make_persistent_id("snippet selected");
        let snippets = &mut self.settings.snippets;
        let mut sel: usize = ui.data(|d| d.get_temp(sel_id)).unwrap_or(0);
        sel = sel.min(snippets.len().saturating_sub(1));
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(230.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.set_width(218.0);
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if snippets.is_empty() {
                                ui.weak(crate::lang::tr("No snippets yet."));
                            }
                            for (i, snippet) in snippets.iter().enumerate() {
                                let name = if snippet.name.trim().is_empty() {
                                    "(no name)"
                                } else {
                                    snippet.name.as_str()
                                };
                                if ui.selectable_label(sel == i, name).clicked() {
                                    sel = i;
                                }
                            }
                        });
                });
                ui.horizontal(|ui| {
                    if ui.button(crate::lang::tr("Add")).clicked() {
                        snippets.push(crate::settings::Snippet {
                            name: "New snippet".into(),
                            ..Default::default()
                        });
                        sel = snippets.len() - 1;
                    }
                    let has = !snippets.is_empty();
                    if ui
                        .add_enabled(has, egui::Button::new(crate::lang::tr("Copy")))
                        .clicked()
                    {
                        let mut copy = snippets[sel].clone();
                        copy.name.push_str(" copy");
                        snippets.insert(sel + 1, copy);
                        sel += 1;
                    }
                    if ui
                        .add_enabled(has, egui::Button::new(crate::lang::tr("Delete")))
                        .clicked()
                    {
                        snippets.remove(sel);
                        sel = sel.saturating_sub(1);
                    }
                });
                ui.horizontal(|ui| {
                    let has = !snippets.is_empty();
                    if ui
                        .add_enabled(
                            has && sel > 0,
                            egui::Button::new(crate::lang::tr("Move up")),
                        )
                        .clicked()
                    {
                        snippets.swap(sel, sel - 1);
                        sel -= 1;
                    }
                    if ui
                        .add_enabled(
                            has && sel + 1 < snippets.len(),
                            egui::Button::new(crate::lang::tr("Move down")),
                        )
                        .clicked()
                    {
                        snippets.swap(sel, sel + 1);
                        sel += 1;
                    }
                });
            });
            ui.add_space(8.0);
            ui.vertical(|ui| {
                let Some(snippet) = snippets.get_mut(sel) else {
                    ui.weak(crate::lang::tr("Add a snippet to edit it here."));
                    return;
                };
                ui.label(crate::lang::tr("Name"));
                ui.add(
                    egui::TextEdit::singleline(&mut snippet.name)
                        .hint_text("Name, or Group/Name for a submenu")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                ui.label(crate::lang::tr("Command"));
                ui.add(
                    egui::TextEdit::multiline(&mut snippet.text)
                        .hint_text("What is typed into the terminal")
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(8)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                crate::menu::check(
                    ui,
                    &mut snippet.enter,
                    crate::lang::tr("Press Enter after the text"),
                );
                let lines = snippet.text.lines().count();
                ui.weak(match (lines, snippet.enter) {
                    (0, _) => "Nothing is sent yet.".to_string(),
                    (1, true) => "Sends 1 line and runs it.".to_string(),
                    (1, false) => "Types 1 line; you press Enter.".to_string(),
                    (n, true) => format!("Sends {n} lines and runs them."),
                    (n, false) => format!("Types {n} lines; you press Enter."),
                });
            });
        });
        ui.data_mut(|d| d.insert_temp(sel_id, sel));
    }

    fn page_icons(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Icons"));
        ui.label(crate::lang::tr(
            "Import icons to use for groups and menus: PNG, SVG or ICO pictures, a ZIP \
             of them, or a program or library with icons (shell32.dll, imageres.dll, \
             an .exe). Use Browse, drop files on this window, or type a path.",
        ));
        ui.add_space(6.0);
        ui.strong(crate::lang::tr(
            "Icon style (menus and the right-click menu)",
        ));
        let mut style_changed = false;
        ui.horizontal(|ui| {
            for (key, name) in crate::iconset::STYLES {
                style_changed |= ui
                    .radio_value(
                        &mut self.settings.icon_style,
                        (*key).to_string(),
                        crate::lang::tr(name),
                    )
                    .changed();
            }
        });
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Icon size"));
            for (key, name) in crate::iconset::SIZES {
                style_changed |= ui
                    .radio_value(
                        &mut self.settings.icon_size,
                        (*key).to_string(),
                        crate::lang::tr(name),
                    )
                    .changed();
            }
        });
        let (_, preview) = crate::iconset::sizes(&self.settings.icon_size);
        ui.horizontal(|ui| {
            for key in [
                "New Local Terminal",
                "Quick Connect…",
                "New Session…",
                "New Group…",
                "Copy",
                "Paste",
                "Reconnect",
                "Open SFTP",
                "Split Vertically",
                "Delete",
                "Lock tabterm",
                "Global Options…",
            ] {
                if let Some(img) = crate::iconset::picture(ui, &self.settings.icon_style, key, true)
                {
                    ui.add(img.fit_to_exact_size(egui::vec2(preview, preview)));
                }
            }
        });
        ui.weak(crate::lang::tr(
            "Tango icons are in the public domain. Glossy icons are drawn for tabterm.",
        ));
        if style_changed {
            self.save_settings();
        }
        ui.add_space(6.0);
        let dir = crate::icons::dir_of(&self.path);
        let note_id = ui.make_persistent_id("icons note");
        let path_id = ui.make_persistent_id("icons path");
        let mut note: String = ui.data(|d| d.get_temp(note_id)).unwrap_or_default();
        let mut typed: String = ui.data(|d| d.get_temp(path_id)).unwrap_or_default();

        let mut sources: Vec<std::path::PathBuf> = ui.ctx().input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut typed)
                    .hint_text("File or folder with icons")
                    .desired_width(330.0),
            );
            if ui.button(crate::lang::tr("Browse…")).clicked()
                && let Some(files) = rfd::FileDialog::new()
                    .add_filter(
                        "Icons, libraries and archives",
                        &[
                            "png", "svg", "ico", "zip", "dll", "exe", "icl", "ocx", "cpl",
                        ],
                    )
                    .pick_files()
            {
                sources.extend(files);
            }
            if ui.button(crate::lang::tr("Import")).clicked() && !typed.trim().is_empty() {
                sources.push(std::path::PathBuf::from(typed.trim()));
                typed.clear();
            }
        });
        let pick_id = ui.make_persistent_id("icons pick");
        let mut pick: Option<(u64, String, Vec<crate::icons::Picture>)> =
            ui.data(|d| d.get_temp(pick_id));
        for source in sources {
            if crate::icons::holds_icons(&source) {
                // A library has hundreds of icons: the user picks.
                note = match crate::icons::pictures(&source) {
                    Ok(all) => {
                        let seq = pick.as_ref().map_or(0, |p| p.0) + 1;
                        let name = source
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        note = format!("{} icons in {name}. Click one to import it.", all.len());
                        pick = Some((seq, name, all));
                        continue;
                    }
                    Err(e) => format!("{e:#}"),
                };
                continue;
            }
            note = match crate::icons::import(&dir, &source) {
                Ok(1) => "Imported 1 icon.".to_string(),
                Ok(n) => format!("Imported {n} icons."),
                Err(e) => format!("{e:#}"),
            };
        }
        let mut close_pick = false;
        if let Some((seq, name, all)) = &pick {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!("Icons in {name}"));
                    if ui.button(crate::lang::tr("Import all")).clicked() {
                        let n = all
                            .iter()
                            .filter(|p| crate::icons::save(&dir, p).is_ok())
                            .count();
                        note = format!("Imported {n} icons.");
                    }
                    if ui.button(crate::lang::tr("Close")).clicked() {
                        close_pick = true;
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("icons pick list")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                            for p in all {
                                let image = egui::Image::from_bytes(
                                    format!("bytes://tabterm-pick/{seq}/{}", p.name),
                                    p.data.clone(),
                                )
                                .fit_to_exact_size(egui::vec2(32.0, 32.0));
                                if ui
                                    .add(egui::Button::image(image))
                                    .on_hover_text(&p.name)
                                    .clicked()
                                {
                                    note = match crate::icons::save(&dir, p) {
                                        Ok(n) => format!("Imported {n}."),
                                        Err(e) => format!("{e:#}"),
                                    };
                                }
                            }
                        });
                    });
            });
        }
        if close_pick {
            pick = None;
        }
        ui.data_mut(|d| match pick {
            Some(p) => {
                d.insert_temp(pick_id, p);
            }
            None => {
                d.remove_temp::<(u64, String, Vec<crate::icons::Picture>)>(pick_id);
            }
        });
        if !note.is_empty() {
            ui.weak(&note);
        }
        ui.add_space(6.0);
        let icons = crate::icons::list(&dir);
        crate::menu::title(ui, crate::lang::tr("Icon for each entry"));
        ui.weak(crate::lang::tr(
            "An icon picked here wins over the style above. Import icons first to pick your own.",
        ));
        let mut changed = false;
        egui::ScrollArea::vertical()
            .id_salt("menu icons scroll")
            .max_height(260.0)
            .show(ui, |ui| {
                egui::Grid::new("menu icons")
                    .num_columns(3)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for item in crate::iconset::keys() {
                            ui.label(crate::lang::tr(item));
                            let current = self.settings.menu_icons.get(item).cloned();
                            match &current {
                                Some(file) if icons.contains(file) => {
                                    crate::icons::image(ui, &dir, file, 16.0)
                                }
                                _ => {
                                    if let Some(img) = crate::iconset::picture(
                                        ui,
                                        &self.settings.icon_style,
                                        item,
                                        true,
                                    ) {
                                        ui.add(img.fit_to_exact_size(egui::vec2(16.0, 16.0)));
                                    } else {
                                        ui.label("");
                                    }
                                }
                            }
                            egui::ComboBox::from_id_salt(("menu icon", item))
                                .width(180.0)
                                .selected_text(
                                    current
                                        .clone()
                                        .unwrap_or_else(|| crate::lang::tr("Style default")),
                                )
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            current.is_none(),
                                            crate::lang::tr("Style default"),
                                        )
                                        .clicked()
                                    {
                                        self.settings.menu_icons.remove(item);
                                        changed = true;
                                    }
                                    for name in &icons {
                                        let on = current.as_deref() == Some(name.as_str());
                                        if ui.selectable_label(on, name).clicked() {
                                            self.settings
                                                .menu_icons
                                                .insert(item.to_string(), name.clone());
                                            changed = true;
                                        }
                                    }
                                });
                            ui.end_row();
                        }
                    });
            });
        if ui
            .button(crate::lang::tr("Reset all to the style"))
            .clicked()
        {
            self.settings.menu_icons.clear();
            changed = true;
        }
        if changed {
            self.save_settings();
        }
        ui.add_space(6.0);
        crate::menu::title(ui, crate::lang::tr("Imported icons"));
        if icons.is_empty() {
            ui.weak(crate::lang::tr("No imported icons yet."));
        }
        let mut remove = None;
        egui::Grid::new("imported icons")
            .num_columns(3)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                for name in &icons {
                    crate::icons::image(ui, &dir, name, 28.0);
                    ui.label(name);
                    if ui.button(crate::lang::tr("Remove")).clicked() {
                        remove = Some(name.clone());
                    }
                    ui.end_row();
                }
            });
        if let Some(name) = remove {
            crate::icons::remove(&dir, &name);
            // A group that used it goes back to the default.
            self.store
                .icons
                .retain(|_, look| look.as_str() != format!("img:{name}"));
            self.save();
            note = format!("Removed {name}.");
        }
        ui.data_mut(|d| {
            d.insert_temp(note_id, note);
            d.insert_temp(path_id, typed);
        });
    }

    fn page_appearance(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Appearance"));
        let own = self.fonts_dir();
        self.fonts
            .get_or_insert_with(|| crate::fonts::SystemFonts::load(&own));
        let before = self.settings.clone();
        egui::Grid::new("look")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Terminal font"));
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
                ui.label("");
                ui.horizontal(|ui| {
                    let note_id = ui.make_persistent_id("font note");
                    if ui
                        .button(crate::lang::tr("Import font…"))
                        .on_hover_text(crate::lang::tr(
                            "Copies a .ttf, .otf or .ttc file; it is offered above.",
                        ))
                        .clicked()
                        && let Some(file) = rfd::FileDialog::new()
                            .set_title("Choose a font for the terminal")
                            .add_filter("Fonts", &["ttf", "otf", "ttc"])
                            .pick_file()
                    {
                        let old: Vec<String> =
                            self.fonts.iter().flat_map(|f| f.names().cloned()).collect();
                        let note = match crate::fonts::SystemFonts::import(&own, &file) {
                            Ok(name) => {
                                self.fonts = Some(crate::fonts::SystemFonts::load(&own));
                                let new = self
                                    .fonts
                                    .iter()
                                    .flat_map(|f| f.names().cloned())
                                    .find(|n| !old.contains(n));
                                match new {
                                    Some(family) => {
                                        self.settings.font = family.clone();
                                        format!("Imported {name}: {family}")
                                    }
                                    None => format!("Imported {name}."),
                                }
                            }
                            Err(e) => format!("{e:#}"),
                        };
                        ui.data_mut(|d| d.insert_temp(note_id, note));
                    }
                    if let Some(note) = ui.data(|d| d.get_temp::<String>(note_id)) {
                        ui.weak(note);
                    }
                });
                ui.end_row();
                ui.label(crate::lang::tr("Size"));
                ui.add(egui::Slider::new(&mut self.settings.font_size, 8.0..=32.0).step_by(1.0));
                ui.end_row();
                ui.label(crate::lang::tr("Interface text"));
                size_slider(ui, "ui size", &mut self.settings.ui_font_size)
                    .on_hover_text(crate::lang::tr("Menus, toolbar and dialogs"));
                ui.end_row();
                ui.label(crate::lang::tr("Session list text"));
                size_slider(ui, "list size", &mut self.settings.list_font_size);
                ui.end_row();
                ui.label(crate::lang::tr("Opacity"));
                ui.add(
                    egui::Slider::new(&mut self.settings.terminal_opacity, 20..=100).suffix(" %"),
                )
                .on_hover_text(crate::lang::tr(
                    "Below 100 % the terminal background lets the desktop show through. \
                     Needs a compositor (Windows has one; some Linux desktops do not).",
                ));
                ui.end_row();
                ui.label(crate::lang::tr("Colors"));
                egui::ComboBox::from_id_salt("scheme")
                    .width(250.0)
                    .selected_text(self.settings.scheme.as_str())
                    .show_ui(ui, |ui| {
                        for scheme in theme::all() {
                            ui.selectable_value(
                                &mut self.settings.scheme,
                                scheme.name.to_string(),
                                scheme.name,
                            );
                        }
                    });
                ui.end_row();
            });
        self.theme_files(ui);
        self.language_row(ui);
        self.tray_row(ui);
        ui.add_space(4.0);
        self.look_section(ui);

        let scheme = theme::find(&self.settings.scheme);
        let size = self.settings.font_size;
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(scheme.background)
            .corner_radius(6)
            .inner_margin(10)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let text = |s: &str, c| RichText::new(s).monospace().size(size).color(c);
                ui.label(text("user@server:~$ ls -l /var", scheme.foreground));
                ui.horizontal(|ui| {
                    for (i, word) in ["red", "green", "yellow", "blue"].iter().enumerate() {
                        ui.label(text(word, scheme.ansi(i + 1)));
                    }
                });
            });
        if self.settings.font != before.font {
            self.apply_font(ui.ctx());
        }
        if self.settings.ui_theme != before.ui_theme
            || self.settings.custom_accent != before.custom_accent
            || self.settings.custom_background != before.custom_background
            || self.settings.custom_panel != before.custom_panel
            || self.settings.frame_dark != before.frame_dark
            || self.settings.frame_light != before.frame_light
            || self.settings.widget_style != before.widget_style
            || self.settings.ui_font_size != before.ui_font_size
        {
            self.settings.dark_interface = theme::is_dark(
                &self.settings.ui_theme,
                &theme::CustomColors {
                    accent: self.settings.custom_accent.clone(),
                    background: self.settings.custom_background.clone(),
                    panel: self.settings.custom_panel.clone(),
                },
            );
            self.apply_theme(ui.ctx());
        }
    }

    /// Theme, frame style and widget style of the interface; each change
    /// shows at once.
    fn look_section(&mut self, ui: &mut egui::Ui) {
        let hex_button = |ui: &mut egui::Ui, text: &mut String| {
            let mut c = crate::tabcolor::parse(text).unwrap_or(egui::Color32::GRAY);
            if ui.color_edit_button_srgba(&mut c).changed() {
                *text = crate::tabcolor::hex(c);
            }
        };
        ui.add_space(8.0);
        ui.strong(crate::lang::tr("Interface theme"));
        egui::Grid::new("look theme")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Theme"));
                let name = theme::THEMES
                    .iter()
                    .find(|(k, _)| *k == self.settings.ui_theme)
                    .map_or("Dark", |(_, n)| *n);
                egui::ComboBox::from_id_salt("ui theme")
                    .width(200.0)
                    .selected_text(crate::lang::tr(name))
                    .show_ui(ui, |ui| {
                        for (key, name) in theme::THEMES {
                            ui.selectable_value(
                                &mut self.settings.ui_theme,
                                (*key).to_string(),
                                crate::lang::tr(name),
                            );
                        }
                    });
                ui.end_row();
                if self.settings.ui_theme == "custom" {
                    ui.label(crate::lang::tr("Accent color"));
                    hex_button(ui, &mut self.settings.custom_accent);
                    ui.end_row();
                    ui.label(crate::lang::tr("Background color"));
                    hex_button(ui, &mut self.settings.custom_background);
                    ui.end_row();
                    ui.label(crate::lang::tr("Panel color"));
                    hex_button(ui, &mut self.settings.custom_panel);
                    ui.end_row();
                }
                ui.label(crate::lang::tr("Widget style"));
                ui.horizontal(|ui| {
                    for (key, name) in theme::WIDGET_STYLES {
                        ui.radio_value(
                            &mut self.settings.widget_style,
                            (*key).to_string(),
                            crate::lang::tr(name),
                        );
                    }
                });
                ui.end_row();
            });
        ui.add_space(8.0);
        let dark = theme::is_dark(
            &self.settings.ui_theme,
            &theme::CustomColors {
                accent: self.settings.custom_accent.clone(),
                background: self.settings.custom_background.clone(),
                panel: self.settings.custom_panel.clone(),
            },
        );
        ui.strong(if dark {
            crate::lang::tr("Frame style (dark themes)")
        } else {
            crate::lang::tr("Frame style (light themes)")
        });
        let look = if dark {
            &mut self.settings.frame_dark
        } else {
            &mut self.settings.frame_light
        };
        egui::Grid::new("look frame")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Style"));
                egui::ComboBox::from_id_salt("frame style")
                    .width(260.0)
                    .selected_text(format!(
                        "{}. {}",
                        look.style,
                        crate::lang::tr(
                            theme::FRAME_STYLES[usize::from(look.style.clamp(1, 5)) - 1]
                        )
                    ))
                    .show_ui(ui, |ui| {
                        for (i, name) in theme::FRAME_STYLES.iter().enumerate() {
                            ui.selectable_value(
                                &mut look.style,
                                i as u8 + 1,
                                format!("{}. {}", i + 1, crate::lang::tr(name)),
                            );
                        }
                    });
                ui.end_row();
                ui.label(crate::lang::tr("Thickness"));
                ui.add(egui::Slider::new(&mut look.thickness, 0.0..=4.0).step_by(0.5));
                ui.end_row();
                ui.label(crate::lang::tr("Corner radius"));
                ui.add(egui::Slider::new(&mut look.radius, 0.0..=24.0).step_by(1.0));
                ui.end_row();
                ui.label(crate::lang::tr("Color"));
                ui.horizontal(|ui| {
                    let mut auto = look.color.is_empty();
                    if ui
                        .radio_value(&mut auto, true, crate::lang::tr("Automatic"))
                        .clicked()
                    {
                        look.color.clear();
                    }
                    if ui
                        .radio_value(&mut auto, false, crate::lang::tr("Custom"))
                        .clicked()
                        && look.color.is_empty()
                    {
                        look.color = "#3daee9".into();
                    }
                    if !look.color.is_empty() {
                        hex_button(ui, &mut look.color);
                    }
                });
                ui.end_row();
            });
        // A preview of the frame, on a card like the ones of the SFTP window.
        ui.add_space(6.0);
        let skin_fill = ui.visuals().window_fill;
        for active in [true, false] {
            theme::card(
                ui,
                Some(egui::Color32::from_rgb(0x3d, 0xae, 0xe9)),
                skin_fill,
                active,
                egui::Margin::symmetric(10, 6),
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(if active {
                        crate::lang::tr("Active panel")
                    } else {
                        crate::lang::tr("Other panel")
                    });
                },
            );
            ui.add_space(4.0);
        }
    }

    fn page_layout(&mut self, ui: &mut egui::Ui) {
        use crate::settings::Side;
        page_title(ui, &crate::lang::tr("Tabs and panels"));
        egui::Grid::new("layout")
            .num_columns(2)
            .spacing([12.0, 10.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Tab bar"));
                ui.horizontal(|ui| {
                    for side in Side::ALL {
                        ui.radio_value(
                            &mut self.settings.tab_bar,
                            side,
                            crate::lang::tr(side.name()),
                        );
                    }
                });
                ui.end_row();
                ui.label("");
                ui.weak(crate::lang::tr(
                    "Left and right show the tabs as a list; drag its edge to make it wider.",
                ));
                ui.end_row();
                ui.label(crate::lang::tr("Session Manager"));
                ui.horizontal(|ui| {
                    ui.radio_value(
                        &mut self.settings.manager_right,
                        false,
                        crate::lang::tr("Left"),
                    );
                    ui.radio_value(
                        &mut self.settings.manager_right,
                        true,
                        crate::lang::tr("Right"),
                    );
                });
                ui.end_row();
                ui.label("");
                crate::menu::check(
                    ui,
                    &mut self.settings.sidebar_pinned,
                    crate::lang::tr("Pin Session Manager"),
                );
                ui.end_row();
            });
        ui.add_space(10.0);
        crate::menu::title(ui, crate::lang::tr("Tabs"));
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Tab size"));
            let mut percent = (self.settings.tab_size * 100.0).round();
            ui.spacing_mut().slider_width = 260.0;
            if ui
                .add(
                    egui::Slider::new(&mut percent, 70.0..=180.0)
                        .suffix(" %")
                        .fixed_decimals(0),
                )
                .changed()
            {
                self.settings.tab_size = percent / 100.0;
            }
            if ui.small_button(crate::lang::tr("Reset")).clicked() {
                self.settings.tab_size = 1.0;
            }
        });
        {
            let (label, hint) = (
                "Tab color",
                "Tabs with no color of their own. Off keeps them plain.",
            );
            let text = &mut self.settings.tab_color;
            let mut on = crate::tabcolor::parse(text).is_some();
            let mut color =
                crate::tabcolor::parse(text).unwrap_or(egui::Color32::from_rgb(0x3b, 0x82, 0xf6));
            ui.horizontal(|ui| {
                ui.label(crate::lang::tr(label));
                let was = on;
                crate::menu::check(ui, &mut on, crate::lang::tr("Own"));
                let changed = ui.color_edit_button_srgba(&mut color).changed();
                if changed || on != was {
                    *text = if on {
                        crate::tabcolor::hex(color)
                    } else {
                        String::new()
                    };
                }
                ui.weak(crate::lang::tr(hint));
            });
        }
    }

    /// The icon in the Windows tray (the choices only matter there).
    fn tray_row(&mut self, ui: &mut egui::Ui) {
        if !cfg!(windows) {
            return;
        }
        ui.add_space(10.0);
        crate::menu::title(ui, crate::lang::tr("System tray"));
        crate::menu::check(
            ui,
            &mut self.settings.tray_minimize,
            crate::lang::tr("Minimize to the tray (the taskbar button goes away)"),
        );
        crate::menu::check(
            ui,
            &mut self.settings.tray_close,
            crate::lang::tr("The close button hides the window in the tray"),
        );
        ui.weak(crate::lang::tr(
            "Connections keep running while the window is hidden. Click the tray icon to show it again; Quit in its menu really closes tabterm.",
        ));
    }

    /// The interface language, and the folder for language files.
    fn language_row(&mut self, ui: &mut egui::Ui) {
        let dir = crate::lang::dir_of(&self.path);
        let note_id = ui.make_persistent_id("language note");
        let languages = crate::lang::available(&dir);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Language"));
            let shown = languages
                .iter()
                .find(|(code, _)| *code == self.settings.language)
                .map_or(self.settings.language.as_str(), |(_, name)| name.as_str());
            let mut chosen = None;
            egui::ComboBox::from_id_salt("language")
                .width(200.0)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (code, name) in &languages {
                        if ui
                            .selectable_label(*code == self.settings.language, name)
                            .clicked()
                        {
                            chosen = Some(code.clone());
                        }
                    }
                });
            if let Some(code) = chosen {
                let problem = crate::lang::select(&code, &dir);
                self.settings.language = code;
                ui.data_mut(|d| d.insert_temp(note_id, problem.unwrap_or_default()));
            }
        });
        ui.horizontal(|ui| {
            ui.weak(format!(
                "{}: {}",
                crate::lang::tr("Language files"),
                dir.display()
            ));
            if ui.small_button(crate::lang::tr("Copy path")).clicked() {
                ui.ctx().copy_text(dir.display().to_string());
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button(crate::lang::tr("New language file"))
                .on_hover_text(crate::lang::tr(
                    "Saves lang/new.toml with every text of the program; write the translations after the = signs, rename the file to a short code and choose it here.",
                ))
                .clicked()
            {
                let file = dir.join("new.toml");
                let note = if file.exists() {
                    format!("{} exists already.", file.display())
                } else if let Err(e) = std::fs::create_dir_all(&dir)
                    .and_then(|()| std::fs::write(&file, crate::lang::template()))
                {
                    format!("{e}")
                } else {
                    format!("Saved {}", file.display())
                };
                ui.data_mut(|d| d.insert_temp(note_id, note));
            }
            if ui.button(crate::lang::tr("Reload language")).clicked() {
                let problem = crate::lang::select(&self.settings.language, &dir);
                ui.data_mut(|d| d.insert_temp(note_id, problem.unwrap_or_default()));
            }
        });
        if let Some(note) = ui.data(|d| d.get_temp::<String>(note_id)) {
            ui.weak(note);
        }
    }

    /// Where the custom themes live, and the buttons to start and reload one.
    fn theme_files(&mut self, ui: &mut egui::Ui) {
        let dir = theme::dir_of(&self.path);
        let note_id = ui.make_persistent_id("theme note");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Custom themes:"));
            ui.weak(dir.display().to_string());
            if ui.small_button(crate::lang::tr("Copy path")).clicked() {
                ui.ctx().copy_text(dir.display().to_string());
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button(crate::lang::tr("New theme file from these colors"))
                .on_hover_text(crate::lang::tr(
                    "Saves the colors shown below as a file you can edit.",
                ))
                .clicked()
            {
                let name = format!("My {}", self.settings.scheme);
                let file = dir.join(format!("{}.toml", name.replace(' ', "-").to_lowercase()));
                let text = theme::template(theme::find(&self.settings.scheme), &name);
                let note = if file.exists() {
                    format!("{} exists already.", file.display())
                } else if let Err(e) =
                    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, text))
                {
                    format!("{e}")
                } else {
                    theme::load_custom(&dir);
                    format!("Saved {}", file.display())
                };
                ui.data_mut(|d| d.insert_temp(note_id, note));
            }
            if ui.button(crate::lang::tr("Reload themes")).clicked() {
                let problems = theme::load_custom(&dir);
                let note = if problems.is_empty() {
                    "Themes reloaded.".to_string()
                } else {
                    problems.join("  ")
                };
                ui.data_mut(|d| d.insert_temp(note_id, note));
            }
        });
        if let Some(note) = ui.data(|d| d.get_temp::<String>(note_id)) {
            ui.weak(note);
        }
    }

    fn page_files(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Files (SFTP)"));
        ui.label(crate::lang::tr(
            "Program that opens a file when you double-click it (or press F4) in the SFTP \
             window, for example Notepad++. tabterm downloads the file to a private \
             temporary folder, starts the program, and uploads the file again every \
             time you save it. Leave empty to use the built-in editor.",
        ));
        ui.add_space(6.0);
        let before = self.settings.clone();
        egui::Grid::new("files editor")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Editor program"));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.settings.sftp_editor)
                            .hint_text(r"C:\Program Files\Notepad++\notepad++.exe")
                            .desired_width(330.0),
                    );
                    if ui.button(crate::lang::tr("Browse…")).clicked()
                        && let Some(file) = rfd::FileDialog::new()
                            .set_title("Choose the editor program")
                            .pick_file()
                    {
                        self.settings.sftp_editor = file.display().to_string();
                    }
                });
                ui.end_row();
                ui.label(crate::lang::tr("File types"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.sftp_editor_extensions)
                        .hint_text("txt, conf, log, sh   (empty: every file)")
                        .desired_width(330.0),
                );
                ui.end_row();
                ui.label(crate::lang::tr("sftp-server (sudo)"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.settings.sftp_server_path)
                        .hint_text("empty: look in the usual places")
                        .desired_width(330.0),
                );
                ui.end_row();
            });
        ui.add_space(4.0);
        ui.weak(crate::lang::tr(
            "\"Use sudo\" in the Remote menu (also offered when the server says permission \
             denied) runs the file server of the remote side through sudo, as root. The \
             path above is where that program is on the server; empty tries the usual ones.",
        ));
        ui.add_space(4.0);
        ui.weak(
            crate::lang::tr("Other files, and \"Edit in built-in editor\" in the right-click menu, use the \
             editor of tabterm. The right-click menu also has \"Open with…\" for a one-off program."),
        );
        if self.settings != before {
            self.save_settings();
        }
    }

    fn page_ssh(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("SSH2 Options"));
        let changed = crate::menu::check(
            ui,
            &mut self.settings.legacy_ssh,
            crate::lang::tr("Connect to old SSH servers (all sessions)"),
        )
        .changed();
        ui.add_space(4.0);
        ui.weak(crate::lang::tr(
            "Adds old key exchange (diffie-hellman-group1/14/exchange-sha1), CBC and 3DES \
             ciphers, ssh-rsa and ssh-dss host keys and hmac-sha1/md5. They stay behind \
             the modern ones and are less secure: use it for old switches, routers and \
             servers.",
        ));
        ui.weak(crate::lang::tr(
            "A single session can also enable this in its properties.",
        ));
        ui.weak(crate::lang::tr(
            "SSH protocol 1 is not supported by OpenSSH any more.",
        ));
        ui.add_space(8.0);
        crate::menu::title(ui, crate::lang::tr("Known servers (known_hosts)"));
        ui.horizontal(|ui| {
            let path = crate::ssh::known_hosts_path();
            ui.label(egui::RichText::new(&path).monospace());
            if ui.button(crate::lang::tr("Copy path")).clicked() {
                ui.ctx().copy_text(path);
            }
        });
        ui.weak(crate::lang::tr(
            "OpenSSH keeps the keys of the servers you trusted here. If a server was \
             reinstalled, remove its line (ssh-keygen -R <host>). A session can use \
             another file: Extra SSH options > UserKnownHostsFile=...",
        ));
        ui.add_space(10.0);
        crate::menu::title(ui, crate::lang::tr("Default login"));
        let mut changed = changed;
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("User name when none is given"));
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.settings.default_user)
                        .desired_width(160.0),
                )
                .changed();
        });
        ui.weak(crate::lang::tr(
            "Used by sessions with an empty user name (and a KeePass entry without one) and by \
             Quick Connect targets without user@. Empty: the user of this computer.",
        ));
        ui.add_space(10.0);
        crate::menu::title(ui, crate::lang::tr("Quick Connect history"));
        changed |= crate::menu::check(
            ui,
            &mut self.settings.quick_history_on,
            crate::lang::tr("Remember the last 50 Quick Connect targets"),
        )
        .changed();
        changed |= crate::menu::check(
            ui,
            &mut self.settings.quick_history_group,
            crate::lang::tr("Also save each target as a session in the History group"),
        )
        .changed();
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} {}",
                self.settings.quick_history.len(),
                crate::lang::tr("saved")
            ));
            if ui.button(crate::lang::tr("Clear history")).clicked() {
                self.settings.quick_history.clear();
                changed = true;
            }
        });
        ui.weak(crate::lang::tr(
            "The History group holds only host, port and user, never passwords; delete sessions there any time. The list is part of the settings export.",
        ));
        ui.add_space(10.0);
        crate::menu::title(ui, crate::lang::tr("Terminal type (TERM)"));
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Sent to the server as"));
            egui::ComboBox::from_id_salt("term_type")
                .selected_text(self.settings.term_type.clone())
                .show_ui(ui, |ui| {
                    for t in [
                        "xterm-256color",
                        "xterm",
                        "xterm-color",
                        "screen-256color",
                        "tmux-256color",
                        "linux",
                        "vt220",
                        "vt100",
                        "ansi",
                    ] {
                        changed |= ui
                            .selectable_value(&mut self.settings.term_type, t.to_string(), t)
                            .changed();
                    }
                });
            changed |= ui
                .add(egui::TextEdit::singleline(&mut self.settings.term_type).desired_width(140.0))
                .changed();
        });
        ui.weak(crate::lang::tr(
            "Applies to new tabs. Old switches and routers may need vt100 or xterm. Use a \
             name the server knows.",
        ));
        ui.add_space(10.0);
        crate::menu::title(ui, crate::lang::tr("Keeping connections alive"));
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Send a keep-alive every"));
            changed |= ui
                .add(
                    egui::DragValue::new(&mut self.settings.keepalive)
                        .range(0..=600)
                        .suffix(" s"),
                )
                .changed();
            ui.label(crate::lang::tr("(0 = off)"));
        });
        if ui
            .button(crate::lang::tr("Reset to default (30 s)"))
            .clicked()
        {
            self.settings.keepalive = 30;
            changed = true;
        }
        ui.weak(crate::lang::tr(
            "Firewalls and bank networks drop idle connections. A probe now and then keeps \
             them open, and ends a dead one after four missed probes.",
        ));
        changed |= crate::menu::check(
            ui,
            &mut self.settings.auto_reconnect,
            crate::lang::tr("Connect again when a connection that worked is lost"),
        )
        .changed();
        ui.weak(crate::lang::tr(
            "Up to 5 tries, 5 seconds apart, for tabs that were connected for at least 20 \
             seconds. A login script runs again. For a shell that survives a lost \
             connection, run tmux or screen on the server.",
        ));
        ui.add_space(10.0);
        crate::menu::title(ui, crate::lang::tr("Anti-idle"));
        ui.weak(crate::lang::tr(
            "For servers and gateways that close a quiet session (for example a PAM \
             gateway's session timeout). Switch it on per session, in its properties. \
             Check that your organisation allows it.",
        ));
        ui.label(crate::lang::tr("Send after"));
        ui.spacing_mut().slider_width = (ui.available_width() - 150.0).clamp(200.0, 520.0);
        changed |= ui
            .add(
                egui::Slider::new(&mut self.settings.anti_idle_secs, 10..=900)
                    .clamping(egui::SliderClamping::Never)
                    .custom_formatter(|n, _| format!("{n} s quiet"))
                    .custom_parser(|text| {
                        text.trim()
                            .trim_end_matches("quiet")
                            .trim()
                            .trim_end_matches('s')
                            .trim()
                            .parse::<f64>()
                            .ok()
                    }),
            )
            .on_hover_text(crate::lang::tr(
                "Quiet means nothing was typed or sent in the tab.",
            ))
            .changed();
        ui.horizontal(|ui| {
            ui.label(crate::lang::tr("Send"));
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.settings.anti_idle_text)
                        .desired_width(160.0),
                )
                .on_hover_text(crate::lang::tr(
                    "\\0 is an invisible NUL character. Also: \\e \\r \\n \\b \\t \\xNN",
                ))
                .changed();
            if ui.button(crate::lang::tr("Default")).clicked() {
                self.settings.anti_idle_text = "\\0".into();
                changed = true;
            }
        });
        if changed {
            self.save_settings();
        }
    }

    fn page_proxies(
        &mut self,
        ui: &mut egui::Ui,
        edit: &mut Option<ProxyEdit>,
        selected: &mut Option<usize>,
    ) {
        page_title(ui, &crate::lang::tr("Proxies"));
        ui.label(crate::lang::tr(
            "A session can connect through a proxy server: choose it in the session \
             properties. HTTP (CONNECT), SOCKS 5 and SOCKS 4/4a are supported.",
        ));
        ui.add_space(6.0);
        if let Some(form) = edit {
            if !self.proxy_form(ui, form) {
                *edit = None;
            }
            return;
        }
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_height(120.0);
            ui.set_width(ui.available_width());
            if self.settings.proxies.is_empty() {
                ui.weak(crate::lang::tr("No proxies yet."));
            }
            egui::Grid::new("proxy list")
                .num_columns(3)
                .striped(true)
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    if !self.settings.proxies.is_empty() {
                        ui.weak(crate::lang::tr("Name"));
                        ui.weak(crate::lang::tr("Type"));
                        ui.weak(crate::lang::tr("Server"));
                        ui.end_row();
                    }
                    for (i, proxy) in self.settings.proxies.iter().enumerate() {
                        if ui
                            .selectable_label(*selected == Some(i), &proxy.name)
                            .clicked()
                        {
                            *selected = Some(i);
                        }
                        ui.label(proxy.kinds_label());
                        ui.label(format!("{}:{}", proxy.host, proxy.port));
                        ui.end_row();
                    }
                });
        });
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Add…")).clicked() {
                *edit = Some(ProxyEdit {
                    index: None,
                    draft: Proxy::default(),
                    port: Proxy::default().port.to_string(),
                    search: String::new(),
                    error: String::new(),
                });
            }
            let current = selected.filter(|&i| i < self.settings.proxies.len());
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new(crate::lang::tr("Edit…")),
                )
                .clicked()
                && let Some(i) = current
            {
                let draft = self.settings.proxies[i].clone();
                *edit = Some(ProxyEdit {
                    index: Some(i),
                    port: draft.port.to_string(),
                    draft,
                    search: String::new(),
                    error: String::new(),
                });
            }
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new(crate::lang::tr("Delete")),
                )
                .clicked()
                && let Some(i) = current
            {
                let gone = self.settings.proxies.remove(i).name;
                // Sessions must not keep pointing at a proxy that is gone.
                for session in &mut self.store.sessions {
                    if session.proxy == gone {
                        session.proxy.clear();
                    }
                }
                self.save();
                self.save_settings();
                *selected = None;
            }
        });
    }

    /// The form of one proxy. Returns false when it is finished.
    fn proxy_form(&mut self, ui: &mut egui::Ui, form: &mut ProxyEdit) -> bool {
        let mut keep = true;
        ui.label(
            RichText::new(if form.index.is_some() {
                "Edit Proxy"
            } else {
                "New Proxy"
            })
            .strong(),
        );
        ui.add_space(4.0);
        egui::Grid::new("proxy form")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Name"));
                ui.add(egui::TextEdit::singleline(&mut form.draft.name).desired_width(280.0));
                ui.end_row();
                ui.label(crate::lang::tr("Type"));
                ui.vertical(|ui| {
                    let mut chosen = form.draft.kinds();
                    let before = chosen.clone();
                    for kind in ProxyKind::ALL {
                        let mut on = chosen.contains(&kind);
                        if crate::menu::check(ui, &mut on, kind.label()).changed() {
                            if on {
                                chosen.push(kind);
                            } else if chosen.len() > 1 {
                                chosen.retain(|k| *k != kind);
                            }
                        }
                    }
                    if chosen != before {
                        form.draft.set_kinds(&chosen);
                        if matches!(form.port.as_str(), "8080" | "1080") {
                            form.port = form.draft.kind.default_port().to_string();
                        }
                    }
                    ui.weak(crate::lang::tr(
                        "With several types, they are tried one after another.",
                    ));
                });
                ui.end_row();
                ui.label(crate::lang::tr("Host"));
                ui.add(egui::TextEdit::singleline(&mut form.draft.host).desired_width(280.0));
                ui.end_row();
                ui.label(crate::lang::tr("Port"));
                ui.add(egui::TextEdit::singleline(&mut form.port).desired_width(80.0));
                ui.end_row();
                ui.label(crate::lang::tr("User"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.draft.user)
                        .hint_text("none")
                        .desired_width(280.0),
                );
                ui.end_row();
            });
        if !form.draft.user.is_empty() {
            self.proxy_password_picker(ui, form);
        }
        note(ui, &form.error, true);
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Save")).clicked() {
                let mut draft = form.draft.clone();
                draft.name = draft.name.trim().to_string();
                draft.host = draft.host.trim().to_string();
                draft.user = draft.user.trim().to_string();
                if draft.user.is_empty() {
                    draft.keepass_entry.clear();
                }
                let taken = self
                    .settings
                    .proxies
                    .iter()
                    .enumerate()
                    .any(|(i, p)| p.name == draft.name && Some(i) != form.index);
                match form.port.trim().parse::<u16>() {
                    _ if draft.name.is_empty() => form.error = "Enter a name.".into(),
                    _ if taken => form.error = "A proxy with this name exists.".into(),
                    Ok(port) if port > 0 => {
                        draft.port = port;
                        match crate::proxy::command(&draft) {
                            Ok(_) => {
                                match form.index {
                                    Some(i) if i < self.settings.proxies.len() => {
                                        let old = self.settings.proxies[i].name.clone();
                                        for s in &mut self.store.sessions {
                                            if s.proxy == old {
                                                s.proxy.clone_from(&draft.name);
                                            }
                                        }
                                        self.save();
                                        self.settings.proxies[i] = draft;
                                    }
                                    _ => self.settings.proxies.push(draft),
                                }
                                self.save_settings();
                                keep = false;
                            }
                            Err(e) => form.error = format!("{e:#}"),
                        }
                    }
                    _ => form.error = "Port must be 1-65535".into(),
                }
            }
            if ui.button(crate::lang::tr("Cancel")).clicked() {
                keep = false;
            }
        });
        keep
    }

    fn proxy_password_picker(&mut self, ui: &mut egui::Ui, form: &mut ProxyEdit) {
        let Some(keepass) = &self.keepass else {
            ui.weak(crate::lang::tr(
                "To use a saved password for the proxy, unlock the KeePass database \
                 (Credentials). Otherwise tabterm cannot supply it.",
            ));
            return;
        };
        let entries = keepass.entries();
        let describe = |title: &str, user: &str| {
            if user.is_empty() {
                title.to_string()
            } else {
                format!("{title} ({user})")
            }
        };
        let current = entries
            .iter()
            .find(|e| e.id == form.draft.keepass_entry)
            .map(|e| describe(&e.title, &e.user))
            .unwrap_or_else(|| "None".into());
        egui::Grid::new("proxy password")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Find"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.search)
                        .hint_text("narrows the list below")
                        .desired_width(280.0),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Password"));
                egui::ComboBox::from_id_salt("proxy entry")
                    .width(280.0)
                    .truncate()
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut form.draft.keepass_entry,
                            String::new(),
                            crate::lang::tr("None"),
                        );
                        let wanted = form.search.to_lowercase();
                        for entry in &entries {
                            let text = describe(&entry.title, &entry.user);
                            if text.to_lowercase().contains(&wanted) {
                                ui.selectable_value(
                                    &mut form.draft.keepass_entry,
                                    entry.id.clone(),
                                    text,
                                );
                            }
                        }
                    });
                ui.end_row();
            });
        ui.weak(crate::lang::tr(
            "The proxy password is taken from this KeePass entry.",
        ));
    }

    /// The gateway plugins that are installed and switched on.
    fn gateway_plugins(&self) -> Vec<&crate::plugin::Plugin> {
        self.plugins
            .iter()
            .filter(|p| {
                p.is_gateway() && self.settings.plugins_enabled.contains(&p.manifest.protocol)
            })
            .collect()
    }

    /// The name of the gateway page in the tree; none without a gateway plugin.
    fn gateway_label(&self) -> Option<String> {
        match self.gateway_plugins().as_slice() {
            [] => None,
            [one] => Some(one.label().to_string()),
            _ => Some("Gateways".to_string()),
        }
    }

    fn page_gateways(
        &mut self,
        ui: &mut egui::Ui,
        edit: &mut Option<GatewayEdit>,
        selected: &mut Option<usize>,
    ) {
        let title = self.gateway_label().unwrap_or_else(|| "Gateways".into());
        page_title(ui, &title);
        let plugins: Vec<(String, String)> = self
            .gateway_plugins()
            .iter()
            .map(|p| (p.manifest.protocol.clone(), p.label().to_string()))
            .collect();
        if plugins.is_empty() {
            ui.label(crate::lang::tr(
                "No gateway plugin is installed and switched on (Options > Plugins).",
            ));
            return;
        }
        ui.label(crate::lang::tr(
            "A gateway is a bastion server that you log in to first. A session goes \
             through it when you choose it in the session properties. The login is kept \
             in KeePass: change the password there once and all sessions follow.",
        ));
        ui.add_space(6.0);
        if let Some(form) = edit {
            if !self.gateway_form(ui, form, &plugins) {
                *edit = None;
            }
            return;
        }
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_height(120.0);
            ui.set_width(ui.available_width());
            if self.settings.gateways.is_empty() {
                ui.weak(crate::lang::tr("No servers yet."));
            }
            egui::Grid::new("gateway list")
                .num_columns(3)
                .striped(true)
                .spacing([14.0, 4.0])
                .show(ui, |ui| {
                    if !self.settings.gateways.is_empty() {
                        ui.weak(crate::lang::tr("Name"));
                        ui.weak(crate::lang::tr("Type"));
                        ui.weak(crate::lang::tr("Server"));
                        ui.end_row();
                    }
                    for (i, gateway) in self.settings.gateways.iter().enumerate() {
                        if ui
                            .selectable_label(*selected == Some(i), &gateway.name)
                            .clicked()
                        {
                            *selected = Some(i);
                        }
                        let kind = plugins
                            .iter()
                            .find(|(id, _)| *id == gateway.plugin)
                            .map_or(gateway.plugin.as_str(), |(_, l)| l.as_str());
                        ui.label(kind);
                        ui.label(format!("{}:{}", gateway.host, gateway.port));
                        ui.end_row();
                    }
                });
        });
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Add…")).clicked() {
                let draft = Gateway {
                    plugin: plugins[0].0.clone(),
                    ..Gateway::default()
                };
                *edit = Some(GatewayEdit {
                    index: None,
                    port: draft.port.to_string(),
                    sftp_port: draft.sftp_port.to_string(),
                    draft,
                    password: Zeroizing::default(),
                    otp_key: Zeroizing::default(),
                    search: String::new(),
                    error: String::new(),
                });
            }
            let current = selected.filter(|&i| i < self.settings.gateways.len());
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new(crate::lang::tr("Edit…")),
                )
                .clicked()
                && let Some(i) = current
            {
                let draft = self.settings.gateways[i].clone();
                *edit = Some(GatewayEdit {
                    index: Some(i),
                    port: draft.port.to_string(),
                    sftp_port: draft.sftp_port.to_string(),
                    draft,
                    password: Zeroizing::default(),
                    otp_key: Zeroizing::default(),
                    search: String::new(),
                    error: String::new(),
                });
            }
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new(crate::lang::tr("Delete")),
                )
                .clicked()
                && let Some(i) = current
            {
                let gone = self.settings.gateways.remove(i).name;
                // Sessions must not go on to connect to a gateway that is gone.
                for session in &mut self.store.sessions {
                    if session.gateway == gone {
                        session.gateway.clear();
                    }
                }
                self.save();
                self.save_settings();
                *selected = None;
            }
        });
    }

    /// The form of one gateway. Returns false when it is finished.
    fn gateway_form(
        &mut self,
        ui: &mut egui::Ui,
        form: &mut GatewayEdit,
        plugins: &[(String, String)],
    ) -> bool {
        let mut keep = true;
        ui.label(
            RichText::new(if form.index.is_some() {
                "Edit Server"
            } else {
                "New Server"
            })
            .strong(),
        );
        ui.add_space(4.0);
        egui::Grid::new("gateway form")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Name"));
                ui.add(egui::TextEdit::singleline(&mut form.draft.name).desired_width(280.0));
                ui.end_row();
                if plugins.len() > 1 {
                    ui.label(crate::lang::tr("Type"));
                    let shown = plugins
                        .iter()
                        .find(|(id, _)| *id == form.draft.plugin)
                        .map_or("", |(_, l)| l.as_str());
                    egui::ComboBox::from_id_salt("gateway type")
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for (id, label) in plugins {
                                ui.selectable_value(&mut form.draft.plugin, id.clone(), label);
                            }
                        });
                    ui.end_row();
                }
                ui.label(crate::lang::tr("Address"));
                ui.add(egui::TextEdit::singleline(&mut form.draft.host).desired_width(280.0));
                ui.end_row();
                ui.label(crate::lang::tr("Port"));
                ui.add(egui::TextEdit::singleline(&mut form.port).desired_width(80.0));
                ui.end_row();
                ui.label(crate::lang::tr("Login"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.draft.user)
                        .hint_text("or the user of the KeePass entry")
                        .desired_width(280.0),
                );
                ui.end_row();
            });
        match &self.keepass {
            None => {
                ui.weak(crate::lang::tr(
                    "Unlock the KeePass database (Credentials) to choose or save the \
                     password of this server.",
                ));
            }
            Some(keepass) => {
                let entries = keepass.entries();
                let writable = keepass.writable();
                egui::Grid::new("gateway password")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(crate::lang::tr("Find"));
                        ui.add(
                            egui::TextEdit::singleline(&mut form.search)
                                .hint_text("narrows the lists")
                                .desired_width(280.0),
                        );
                        ui.end_row();
                        ui.label(crate::lang::tr("KeePass entry"));
                        entry_picker(
                            ui,
                            "gateway entry",
                            &entries,
                            &mut form.draft.keepass_entry,
                            &form.search,
                            "None",
                        );
                        ui.end_row();
                        ui.label(crate::lang::tr("Password"));
                        ui.add_enabled(
                            writable,
                            egui::TextEdit::singleline(&mut *form.password)
                                .password(true)
                                .hint_text(if form.draft.keepass_entry.is_empty() {
                                    "type to save it"
                                } else {
                                    "leave empty to keep it"
                                })
                                .desired_width(280.0),
                        );
                        ui.end_row();
                    });
            }
        }
        crate::menu::check(
            ui,
            &mut form.draft.totp,
            crate::lang::tr("2FA: type the one-time code from the KeePass entry (TOTP)"),
        )
        .on_hover_text(crate::lang::tr(
            "Add the secret to the entry as a custom field named TimeOtp-Secret-Base32. \
             The server asks for a code at login; tabterm answers it.",
        ));
        if form.draft.totp {
            crate::dialogs::otp_key_ui(ui, &mut form.otp_key);
        }
        ui.add_space(6.0);
        crate::menu::title(ui, crate::lang::tr("Files (SFTP)"));
        ui.weak(
            "Files may use another address, port and login. Leave empty to use the \
             address and the entry above. In the login, {user} is the user of the \
             session and {target} its host.",
        );
        egui::Grid::new("gateway sftp")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Address"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.draft.sftp_host)
                        .hint_text("same as above")
                        .desired_width(280.0),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Port"));
                ui.add(egui::TextEdit::singleline(&mut form.sftp_port).desired_width(80.0));
                ui.end_row();
                ui.label(crate::lang::tr("Login"));
                ui.add(
                    egui::TextEdit::singleline(&mut form.draft.sftp_user)
                        .hint_text("the user of the session")
                        .desired_width(280.0),
                );
                ui.end_row();
                if let Some(keepass) = &self.keepass {
                    let entries = keepass.entries();
                    ui.label(crate::lang::tr("KeePass entry"));
                    entry_picker(
                        ui,
                        "gateway sftp entry",
                        &entries,
                        &mut form.draft.sftp_entry,
                        &form.search,
                        "Same as the server",
                    );
                    ui.end_row();
                }
            });
        note(ui, &form.error, true);
        ui.horizontal(|ui| {
            if ui.button(crate::lang::tr("Save")).clicked() {
                self.save_gateway(form);
                if form.error.is_empty() {
                    keep = false;
                }
            }
            if ui.button(crate::lang::tr("Cancel")).clicked() {
                keep = false;
            }
        });
        keep
    }

    /// Checks the form, saves a new password into KeePass and the gateway into
    /// the settings. Leaves `form.error` empty when it worked.
    fn save_gateway(&mut self, form: &mut GatewayEdit) {
        form.error.clear();
        let mut draft = form.draft.clone();
        draft.name = draft.name.trim().to_string();
        draft.host = draft.host.trim().to_string();
        draft.user = draft.user.trim().to_string();
        draft.sftp_host = draft.sftp_host.trim().to_string();
        draft.sftp_user = draft.sftp_user.trim().to_string();
        let taken = self
            .settings
            .gateways
            .iter()
            .enumerate()
            .any(|(i, g)| g.name == draft.name && Some(i) != form.index);
        let ports = (
            form.port.trim().parse::<u16>(),
            form.sftp_port.trim().parse::<u16>(),
        );
        let problem = if draft.name.is_empty() {
            Some("Enter a name.".to_string())
        } else if taken {
            Some("A server with this name exists.".to_string())
        } else if draft.host.is_empty() {
            Some("Enter the address.".to_string())
        } else if crate::plugin::check_value("The address", &draft.host).is_err()
            || (!draft.sftp_host.is_empty()
                && crate::plugin::check_value("The files address", &draft.sftp_host).is_err())
        {
            Some("The address has characters that are not allowed.".to_string())
        } else if draft.user.chars().any(char::is_control)
            || draft.sftp_user.chars().any(char::is_control)
        {
            Some("The login has characters that are not allowed.".to_string())
        } else {
            match ports {
                (Ok(a), Ok(b)) if a > 0 && b > 0 => {
                    draft.port = a;
                    draft.sftp_port = b;
                    None
                }
                _ => Some("Ports must be 1-65535.".to_string()),
            }
        };
        if let Some(problem) = problem {
            form.error = problem;
            return;
        }
        if !form.password.is_empty() {
            let tag = self.settings.keepass_tag.trim().to_string();
            let Some(keepass) = self.keepass.as_mut() else {
                form.error = "Unlock the KeePass database to save the password.".into();
                return;
            };
            let url = format!("ssh://{}:{}", draft.host, draft.port);
            match keepass.store(
                &draft.keepass_entry,
                &draft.name,
                &draft.user,
                &url,
                &form.password,
                &tag,
            ) {
                Ok(id) => draft.keepass_entry = id,
                Err(e) => {
                    form.error = format!("{e:#}");
                    return;
                }
            }
            form.password = Zeroizing::default();
        }
        if let Err(e) = self.save_otp(&draft.keepass_entry, &form.otp_key) {
            form.error = format!("{e:#}");
            return;
        }
        form.otp_key = Zeroizing::default();
        match form.index {
            Some(i) if i < self.settings.gateways.len() => {
                let old = self.settings.gateways[i].name.clone();
                for s in &mut self.store.sessions {
                    if s.gateway == old {
                        s.gateway.clone_from(&draft.name);
                    }
                }
                self.save();
                self.settings.gateways[i] = draft;
            }
            _ => self.settings.gateways.push(draft),
        }
        self.save_settings();
    }

    fn page_updates(&mut self, ui: &mut egui::Ui) {
        page_title(ui, &crate::lang::tr("Check for Updates"));
        ui.label(format!("Installed version: {}", env!("CARGO_PKG_VERSION")));
        ui.add_space(6.0);
        if crate::menu::check(
            ui,
            &mut self.settings.check_updates,
            crate::lang::tr("Look for a new version when tabterm starts"),
        )
        .changed()
        {
            self.save_settings();
        }
        ui.weak(crate::lang::tr(
            "This asks github.com for the latest release and nothing else is sent. \
             Nothing is downloaded or installed automatically.",
        ));
        ui.add_space(6.0);
        let busy = self.update_busy();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new(crate::lang::tr("Check now")))
                .clicked()
            {
                self.start_update_check(ui.ctx());
            }
            if busy {
                ui.spinner();
            }
        });
        let text = self.update_status();
        if !text.is_empty() {
            ui.add_space(4.0);
            ui.label(text);
        }
        if let Some(release) = self.update_available.clone()
            && ui.link("Open the download page").clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(release.url));
        }
    }
}
