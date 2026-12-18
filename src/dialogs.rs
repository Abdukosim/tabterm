//! Modal dialogs.

use eframe::egui::{self, Key, ViewportCommand};
use zeroize::Zeroizing;

use crate::app::{Action, App};
use crate::config::{Session, normalize_folder};
use crate::icons::{self, Glyph, Look};
use crate::keystore::KeePass;
use crate::options::OptionsState;
use crate::{ssh, view};

#[allow(clippy::large_enum_variant)]
pub enum Dialog {
    Edit {
        /// `None` for a new session.
        index: Option<usize>,
        draft: Session,
        port: String,
        error: String,
        /// A password to save into KeePass.
        new_password: Zeroizing<String>,
        /// A one-time code key to save into the KeePass entry.
        otp_key: Zeroizing<String>,
        database_password: Zeroizing<String>,
        search: String,
        /// The page of the form: 0 General, 1 SFTP, 2 Advanced.
        tab: u8,
    },
    /// Gives every session of a group the same KeePass login (and, if wanted,
    /// the same login script), so a changed password is changed in one place.
    /// Sends every session of a group through one gateway (or none).
    GroupGateway {
        folder: String,
        gateway: String,
    },
    GroupLogin {
        folder: String,
        entry: String,
        search: String,
        /// `keep`, empty for none, or the protocol id of a login script.
        script: String,
        /// Empty the user name too, so that the entry's one is used.
        clear_user: bool,
    },
    /// Asks for the values of a login script (for example the address and
    /// password of the machine behind a bastion host) before connecting.
    Script {
        session: Session,
        /// Protocol id of the login-script plugin.
        plugin: String,
        values: Vec<Zeroizing<String>>,
        /// More sessions to connect after this one.
        then: Vec<Session>,
        error: String,
    },
    /// Asks for the database before connecting.
    Unlock {
        password: Zeroizing<String>,
        error: String,
        then: Option<Box<Action>>,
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
    CloseTabs(Vec<u64>),
    Paste {
        tab: u64,
        text: String,
    },
    /// The colours of a tab, a session or a group.
    Color {
        target: crate::app::ColorTarget,
        style: crate::config::TabStyle,
        /// What the groups give when a field is empty.
        inherited: crate::config::TabStyle,
    },
    /// The name and colour of a tab group.
    TabGroup {
        group: u64,
        name: String,
        color: egui::Color32,
    },
    /// A new name for a tab.
    Rename {
        tab: u64,
        text: String,
    },
    Options(Box<OptionsState>),
    Quit,
    Message(String),
    /// What a connection printed while it was made.
    Log {
        title: String,
        text: String,
    },
    About,
}

impl Dialog {
    pub fn edit(index: Option<usize>, draft: Session) -> Self {
        Self::Edit {
            tab: 0,
            index,
            port: draft.port.to_string(),
            draft,
            error: String::new(),
            new_password: Zeroizing::default(),
            otp_key: Zeroizing::default(),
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
}

pub const MIN_PASSWORD: usize = 8;

/// Width of the label column of the session form, so all fields line up.
const LABEL_W: f32 = 130.0;

/// A label in a fixed-width cell, for rows that are not in a grid.
fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(LABEL_W, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(LABEL_W, 20.0));
            ui.label(crate::lang::tr(text));
        },
    );
}

/// A labelled drop-down that stores the key of the chosen option.
fn choice_row(
    ui: &mut egui::Ui,
    salt: &str,
    label: &str,
    value: &mut String,
    options: &[(&str, &str)],
) {
    ui.horizontal(|ui| {
        field_label(ui, label);
        let shown = options
            .iter()
            .find(|(k, _)| *k == value.as_str())
            .map_or("Default (global)", |(_, n)| *n);
        egui::ComboBox::from_id_salt(salt)
            .width(270.0)
            .selected_text(crate::lang::tr(shown))
            .show_ui(ui, |ui| {
                for (k, n) in options {
                    ui.selectable_value(value, (*k).to_string(), crate::lang::tr(n));
                }
            });
    });
}

pub fn secret(ui: &mut egui::Ui, label: &str, value: &mut String) {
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
        let folders = self.store.all_folders();
        // The default modal frame uses the narrow menu margin; dialogs need air.
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(egui::Margin::same(14));
        let modal = egui::Modal::new(egui::Id::unique("dialog"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(if matches!(dialog, Dialog::Options(_)) {
                    930.0
                } else if matches!(dialog, Dialog::Edit { .. }) {
                    720.0
                } else if matches!(dialog, Dialog::Color { .. }) {
                    540.0
                } else {
                    390.0
                });
                match &mut dialog {
                    Dialog::Edit {
                        index,
                        draft,
                        port,
                        error,
                        new_password,
                        otp_key,
                        database_password,
                        search,
                        tab,
                    } => {
                        ui.heading(if index.is_some() {
                            "Session Properties"
                        } else {
                            "New Session"
                        });
                        let max_height = (ui.ctx().content_rect().height() - 190.0).clamp(300.0, 600.0);
                        // The same height on every tab, so the window stays where it is.
                        let fixed = draft.is_ssh();
                        egui::ScrollArea::vertical()
                            .max_height(max_height)
                            .min_scrolled_height(if fixed { max_height } else { 0.0 })
                            .auto_shrink([false, !fixed])
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                            .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            field_label(ui, "Protocol");
                            let shown = if draft.is_ssh() {
                                "SSH".to_string()
                            } else if draft.is_serial() {
                                "Serial".to_string()
                            } else if draft.is_local() {
                                "Local shell".to_string()
                            } else {
                                self.plugins
                                    .iter()
                                    .find(|p| p.manifest.protocol == draft.protocol)
                                    .map_or(draft.protocol.clone(), |p| p.label().to_string())
                            };
                            egui::ComboBox::from_id_salt("session protocol")
                                .width(270.0)
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut draft.protocol, String::new(), crate::lang::tr("SSH"));
                                    ui.selectable_value(
                                        &mut draft.protocol,
                                        "serial".into(),
                                        "Serial",
                                    );
                                    ui.selectable_value(
                                        &mut draft.protocol,
                                        "local".into(),
                                        "Local shell",
                                    );
                                    for plugin in self.plugins.iter().filter(|p| {
                                        self.settings.plugins_enabled.contains(&p.manifest.protocol)
                                            && p.adds_protocol()
                                    }) {
                                        ui.selectable_value(
                                            &mut draft.protocol,
                                            plugin.manifest.protocol.clone(),
                                            plugin.label(),
                                        );
                                    }
                                });
                        });
let (ssh, serial, local) =
                            (draft.is_ssh(), draft.is_serial(), draft.is_local());
                        let mut browse_key = false;
                        // Other protocols have no SFTP and Advanced pages.
                        if !ssh && (*tab == 1 || *tab == 2) {
                            *tab = 0;
                        }
                        let tab_now = *tab;
                        let pages: &[(u8, &str)] = if ssh {
                            &[(0, "General"), (1, "SFTP"), (2, "Advanced"), (3, "Colors")]
                        } else {
                            &[(0, "General"), (3, "Colors")]
                        };
                        ui.horizontal(|ui| {
                            for (i, name) in pages {
                                if ui
                                    .selectable_label(*tab == *i, crate::lang::tr(name))
                                    .clicked()
                                {
                                    *tab = *i;
                                }
                            }
                        });
                        ui.separator();
                        if tab_now == 3 {
                            let inherited = self.store.group_style(&normalize_folder(&draft.folder));
                            ui.label(crate::lang::tr(
                                "Own colors for this host, so that its tabs are not mistaken for another server's.",
                            ));
                            ui.add_space(4.0);
                            crate::tabcolor::editor(
                                ui,
                                "session",
                                &mut draft.style,
                                &inherited,
                                &self.settings.scheme,
                            );
                            if ui.button(crate::lang::tr("Reset")).clicked() {
                                draft.style = crate::config::TabStyle::default();
                            }
                        } else if tab_now == 0 {
                        egui::Grid::new("edit").num_columns(2).min_col_width(LABEL_W).show(ui, |ui| {
                            for (label, value, hint, show) in [
                                ("Name", &mut draft.name, "same as host", true),
                                ("Group", &mut draft.folder, "e.g. Office/Linux", true),
                                ("Host", &mut draft.host, "", !serial && !local),
                                ("Port", &mut *port, "22", !serial && !local),
                                ("User", &mut draft.user, "", !serial && !local),
                                ("Command", &mut draft.command, "default shell", local),
                            ] {
                                if !show {
                                    continue;
                                }
                                ui.label(label);
                                if label == "Key file" {
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(value)
                                                .hint_text(hint)
                                                .desired_width(192.0),
                                        );
                                        if ui.button(crate::lang::tr("Browse…")).clicked() {
                                            browse_key = true;
                                        }
                                    });
                                } else if label == "Group" {
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(value)
                                                .hint_text(hint)
                                                .desired_width(216.0),
                                        );
                                        egui::ComboBox::from_id_salt("session group")
                                            .selected_text("Pick")
                                            .width(46.0)
                                            .show_ui(ui, |ui| {
                                                if folders.is_empty() {
                                                    ui.weak(crate::lang::tr("No groups yet"));
                                                }
                                                for folder in &folders {
                                                    if ui.selectable_label(false, folder).clicked() {
                                                        *value = folder.clone();
                                                    }
                                                }
                                            });
                                    });
                                } else {
                                    ui.add(
                                        egui::TextEdit::singleline(value)
                                            .hint_text(hint)
                                            .desired_width(270.0),
                                    );
                                }
                                ui.end_row();
                            }
                        });

                        if ssh {
                            ui.add_space(4.0);
                            self.password_section(
                                ui,
                                draft,
                                new_password,
                                database_password,
                                search,
                                error,
                            );
                            ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    field_label(ui, "Key file");
                                    ui.add(
                                        egui::TextEdit::singleline(&mut draft.identity_file)
                                            .hint_text("OpenSSH private key")
                                            .desired_width(270.0),
                                    );
                                    if ui.button(crate::lang::tr("Browse…")).clicked() {
                                        browse_key = true;
                                    }
                                });
                        }
                        if browse_key && let Some(file) = pick_key_file() {
                            draft.identity_file = file;
                        }
                        if ssh && is_putty_key(&draft.identity_file) {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                "This is a PuTTY .ppk key. OpenSSH cannot read it: in PuTTYgen \
                             choose Conversions > Export OpenSSH key, then pick that file.",
                            );
                        }
                        if serial {
                            self.serial_fields(ui, draft);
                        }
                        let scripts: Vec<(String, String)> = self
                            .plugins
                            .iter()
                            .filter(|p| {
                                p.is_login_script()
                                    && self.settings.plugins_enabled.contains(&p.manifest.protocol)
                            })
                            .map(|p| (p.manifest.protocol.clone(), p.label().to_string()))
                            .collect();
                        if ssh && draft.gateway.is_empty() && !scripts.is_empty() {
                            ui.horizontal(|ui| {
                                field_label(ui, "After login");
                                let shown = scripts
                                    .iter()
                                    .find(|(id, _)| *id == draft.login_script)
                                    .map_or("Nothing", |(_, label)| label.as_str());
                                egui::ComboBox::from_id_salt("session login script")
                                    .width(270.0)
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut draft.login_script,
                                            String::new(),
                                            "Nothing",
                                        );
                                        for (id, label) in &scripts {
                                            ui.selectable_value(
                                                &mut draft.login_script,
                                                id.clone(),
                                                label,
                                            );
                                        }
                                    });
                            });
                            self.script_settings(ui, draft);
                        }

                        if ssh {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.strong(crate::lang::tr("Options"));
{

                            ui.checkbox(
                                &mut draft.legacy_algorithms,
                                crate::lang::tr("Allow legacy algorithms (old switches, less secure)"),
                            );
                            if draft.is_ssh() {
                                ui.checkbox(
                                    &mut draft.totp,
                                    crate::lang::tr("2FA: answer a one-time code prompt (TOTP)"),
                                )
                                .on_hover_text(
                                    crate::lang::tr("Needs the KeePass entry of this session to have a custom \
                                     field TimeOtp-Secret-Base32. Works for servers that ask \
                                     \"Verification code:\" (Google Authenticator PAM)."),
                                );
                                if draft.totp {
                                    otp_key_ui(ui, otp_key);
                                }
                            }

                            if draft.is_ssh() || draft.is_serial() {
                                ui.checkbox(
                                    &mut draft.anti_idle,
                                    crate::lang::tr("Anti-idle: send a character now and then"),
                                )
                                .on_hover_text(
                                    crate::lang::tr("Keeps a server or gateway from closing the session after a \
                                     quiet time. What is sent, and how often, is set under \
                                     Options > Connection. Your organisation's rules may forbid it."),
                                );
                            }
                                ui.checkbox(
                                    &mut draft.x11,
                                    crate::lang::tr("Forward X11 (run graphical programs through X.Org)"),
                                )
                                .on_hover_text(
                                    crate::lang::tr("Needs an X server on this computer: Linux has one; on Windows \
                                     install VcXsrv or X410 and start it first."),
                                );
                                ui.add_enabled(
                                    draft.x11,
                                    egui::Checkbox::new(
                                        &mut draft.x11_trusted,
                                        "Trusted forwarding (ssh -Y)",
                                    ),
                                );
                            }

                        }
                        } else if tab_now == 1 {
                        if draft.is_ssh() {
                                ui.add_space(6.0);
                                ui.separator();
                                ui.strong(crate::lang::tr("SFTP"));
                                ui.horizontal(|ui| {
                                    field_label(ui, "Server system");
                                    let shown = crate::config::SERVER_SYSTEMS
                                        .iter()
                                        .find(|(key, _, _)| *key == draft.server_os)
                                        .map(|(_, name, _)| *name)
                                        .unwrap_or(match draft.server_os.as_str() {
                                            "custom" => "Custom path",
                                            _ => "Default",
                                        });
                                    egui::ComboBox::from_id_salt("server os")
                                        .selected_text(crate::lang::tr(shown))
                                        .width(270.0)
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut draft.server_os,
                                                String::new(),
                                                crate::lang::tr("Default"),
                                            );
                                            for (n, (key, name, _)) in
                                                crate::config::SERVER_SYSTEMS.iter().enumerate()
                                            {
                                                if n == 0 {
                                                    ui.separator();
                                                    ui.weak(crate::lang::tr("Linux"));
                                                } else if n == crate::config::LINUX_SYSTEMS {
                                                    ui.separator();
                                                    ui.weak(crate::lang::tr("Unix"));
                                                }
                                                ui.selectable_value(
                                                    &mut draft.server_os,
                                                    (*key).to_string(),
                                                    *name,
                                                );
                                            }
                                            ui.separator();
                                            ui.selectable_value(
                                                &mut draft.server_os,
                                                "custom".to_string(),
                                                crate::lang::tr("Custom path"),
                                            );
                                        });
                                });
                                if draft.server_os == "custom" {
                                    ui.horizontal(|ui| {
                                        field_label(ui, "sftp-server");
                                        ui.add(
                                            egui::TextEdit::singleline(&mut draft.sftp_server)
                                                .hint_text("/usr/lib/openssh/sftp-server")
                                                .desired_width(270.0),
                                        );
                                    });
                                } else if let Some((_, _, path)) = crate::config::SERVER_SYSTEMS
                                    .iter()
                                    .find(|(key, _, _)| *key == draft.server_os)
                                {
                                    ui.weak(format!("sftp-server: {path}"));
                                }
                                ui.horizontal(|ui| {
                                    field_label(ui, "Open SFTP");
                                    let shown = match draft.sftp_mode.as_str() {
                                        "sudo" => "With sudo",
                                        "plain" => "Without sudo",
                                        _ => "Normal",
                                    };
                                    egui::ComboBox::from_id_salt("sftp mode")
                                        .width(270.0)
                                        .selected_text(crate::lang::tr(shown))
                                        .show_ui(ui, |ui| {
                                            for (key, name) in [
                                                ("", "Normal"),
                                                ("sudo", "With sudo"),
                                                ("plain", "Without sudo"),
                                            ] {
                                                ui.selectable_value(
                                                    &mut draft.sftp_mode,
                                                    key.to_string(),
                                                    crate::lang::tr(name),
                                                );
                                            }
                                        });
                                });
                                ui.weak(crate::lang::tr(
                                    "Normal: sudo is offered when the server refuses access. With sudo: the sudo password is asked when the SFTP window opens. Without sudo: sudo is never offered by itself (Remote > Use sudo… still works).",
                                ));
                                ui.weak(crate::lang::tr(
                                    "Where sftp-server is on this server, for \"Use sudo\" in the SFTP window. Default: the path under Options > Files (SFTP), or the usual places.",
                                ));
                                ui.add_space(6.0);
                                ui.separator();
                            }

                        } else {
                        let _ = &folders;
                        ui.horizontal(|ui| {
                            field_label(ui, "SSH version");
                            egui::ComboBox::from_id_salt("ssh protocol version")
                                .width(270.0)
                                .selected_text("2")
                                .show_ui(ui, |ui| {
                                    let _ = ui.selectable_label(true, "2");
                                    ui.add_enabled(
                                        false,
                                        egui::Button::selectable(false, "1"),
                                    )
                                    .on_disabled_hover_text(crate::lang::tr(
                                        "OpenSSH has not supported protocol 1 since version 7.6.",
                                    ));
                                });
                        });
                        ui.add_space(4.0);
                        ui.strong(crate::lang::tr("Connection"));
                        ui.horizontal(|ui| {
                            field_label(ui, "Jump host");
                            ui.add(
                                egui::TextEdit::singleline(&mut draft.jump_host)
                                    .hint_text("user@bastion:22")
                                    .desired_width(270.0),
                            );
                        });
                        let gateways: Vec<String> = self
                            .settings
                            .gateways
                            .iter()
                            .filter(|g| {
                                self.plugins.iter().any(|p| {
                                    p.is_gateway()
                                        && p.manifest.protocol == g.plugin
                                        && self.settings.plugins_enabled.contains(&g.plugin)
                                })
                            })
                            .map(|g| g.name.clone())
                            .collect();
                        if ssh && (!gateways.is_empty() || !draft.gateway.is_empty()) {
                            ui.horizontal(|ui| {
                                field_label(ui, "Through");
                                egui::ComboBox::from_id_salt("through gateway")
                                    .width(270.0)
                                    .selected_text(if draft.gateway.is_empty() {
                                        "Nothing (direct)"
                                    } else {
                                        draft.gateway.as_str()
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut draft.gateway,
                                            String::new(),
                                            "Nothing (direct)",
                                        );
                                        for name in &gateways {
                                            ui.selectable_value(
                                                &mut draft.gateway,
                                                name.clone(),
                                                name,
                                            );
                                        }
                                    });
                            });
                            if !draft.gateway.is_empty() {
                                ui.weak(
                                    crate::lang::tr("Host, User and the password below belong to the machine \
                                     itself; the server is set in Options > Connection."),
                                );
                            }
                        }
                        if ssh {
                            ui.horizontal(|ui| {
                                field_label(ui, "Proxy");
                                let shown = if draft.proxy.is_empty() {
                                    "None"
                                } else {
                                    draft.proxy.as_str()
                                };
                                egui::ComboBox::from_id_salt("session proxy")
                                    .width(270.0)
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut draft.proxy,
                                            String::new(),
                                            "None",
                                        );
                                        for proxy in &self.settings.proxies {
                                            ui.selectable_value(
                                                &mut draft.proxy,
                                                proxy.name.clone(),
                                                &proxy.name,
                                            );
                                        }
                                    });
                            });
                            }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.strong(crate::lang::tr("Terminal (empty = the global setting)"));
                        let mut terms = vec![("", "Default (global)")];
                        terms.extend(crate::config::TERM_TYPES.iter().map(|t| (*t, *t)));
                        choice_row(ui, "host term", "TERM type", &mut draft.term_type, &terms);
                        choice_row(
                            ui,
                            "host backspace",
                            "Backspace",
                            &mut draft.key_backspace,
                            &[
                                ("", "Default (global)"),
                                ("del", "127 (Delete)"),
                                ("ctrl_h", "Ctrl-H (8)"),
                            ],
                        );
                        choice_row(
                            ui,
                            "host home end",
                            "Home and End",
                            &mut draft.key_home_end,
                            &[
                                ("", "Default (global)"),
                                ("std", "Standard (ESC [ H / F)"),
                                ("rxvt", "rxvt (ESC [ 1 ~ / 4 ~)"),
                            ],
                        );
                        let mut functions = vec![("", "Default (global)")];
                        functions.extend(
                            crate::keys::FunctionKeys::ALL.iter().map(|(f, n)| (f.key(), *n)),
                        );
                        choice_row(
                            ui,
                            "host function keys",
                            "Function keys",
                            &mut draft.key_function,
                            &functions,
                        );
                        ui.add_space(6.0);
                        ui.separator();
                        if draft.is_ssh() {
                                ui.label(crate::lang::tr("Extra SSH options"));
                                egui::ComboBox::from_id_salt("ssh presets")
                                    .selected_text("Choose from the list…")
                                    .width(300.0)
                                    .show_ui(ui, |ui| {
                                        for (label, line) in crate::ssh::PRESETS {
                                            let mut on =
                                                crate::ssh::has_line(&draft.ssh_options, line);
                                            if ui.checkbox(&mut on, label).changed() {
                                                crate::ssh::set_line(
                                                    &mut draft.ssh_options,
                                                    line,
                                                    on,
                                                );
                                            }
                                        }
                                    });
                                ui.weak(crate::lang::tr("Or write your own lines, one Name=Value each:"));
                                ui.add(
                                    egui::TextEdit::multiline(&mut draft.ssh_options)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_rows(2)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("KexAlgorithms=+diffie-hellman-group1-sha1"),
                                )
                                .on_hover_text(
                                    crate::lang::tr("Passed to ssh as -o options, for old or unusual servers. \
                                     Options that run programs (ProxyCommand, LocalCommand, ...) \
                                     are refused."),
                                );
                            }

                        }
                            });
                        ui.separator();
                        if !error.is_empty() {
                            ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                        }
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Save")).clicked() {
                                let mut s = draft.clone();
                                s.host = s.host.trim().into();
                                s.user = s.user.trim().into();
                                s.jump_host = s.jump_host.trim().into();
                                s.folder = normalize_folder(&s.folder);
                                s.name = s.name.trim().into();
                                if s.name.is_empty() {
                                    s.name = s.host.clone();
                                }
                                if s.is_serial() && s.name.is_empty() {
                                    s.name = s.serial_port.clone();
                                }
                                if s.is_local() && s.name.is_empty() {
                                    s.name = "Local".into();
                                }
                                if port.trim().is_empty() && (s.is_serial() || s.is_local()) {
                                    *port = "0".into();
                                }
                                match port.trim().parse::<u16>() {
                                    Ok(p) if p > 0 || s.is_serial() || s.is_local() => {
                                        if s.is_ssh() || !s.is_serial() && !s.is_local() {
                                            s.port = p;
                                        }
                                        let checked = s.check().and_then(|_| {
                                            if s.is_ssh() {
                                                self.save_password(&mut s, new_password)
                                                    .and_then(|()| {
                                                        self.save_otp(&s.keepass_entry, otp_key)
                                                    })
                                            } else {
                                                Ok(())
                                            }
                                        });
                                        match checked {
                                            Ok(()) => {
                                                draft.keepass_entry.clone_from(&s.keepass_entry);
                                                crate::audit::log(
                                                    if index.is_some() { "session changed" } else { "session added" },
                                                    &format!("{} ({}@{})", s.name, s.user, s.host),
                                                );
                                                match *index {
                                                    Some(i) if i < self.store.sessions.len() => {
                                                        let old = self.store.sessions[i].clone();
                                                        self.session_changed(&old, &s);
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
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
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
                        ui.label(crate::lang::tr("Name (use / for subgroups)"));
                        let field = ui.text_edit_singleline(name);
                        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if ui.memory(|m| m.focused().is_none()) && !enter {
                            field.request_focus();
                        }
                        let mut look = Look::parse(icon);
                        let icon_dir = icons::dir_of(&self.path);
                        ui.label(crate::lang::tr("Icon"));
                        ui.horizontal_wrapped(|ui| {
                            let color = match look.glyph {
                                Glyph::Char(_) => look.color,
                                Glyph::Image(_) => Look::default().color,
                            };
                            for choice in icons::GLYPHS {
                                let chosen = look.glyph == Glyph::Char((*choice).to_string());
                                let text = egui::RichText::new(*choice).size(20.0).color(color);
                                if ui.add(egui::Button::selectable(chosen, text)).clicked() {
                                    look.glyph = Glyph::Char((*choice).to_string());
                                    look.color = color;
                                }
                            }
                        });
                        ui.label(crate::lang::tr("Color"));
                        ui.horizontal_wrapped(|ui| {
                            for (label, color) in icons::COLORS {
                                let chosen =
                                    look.color == *color && matches!(look.glyph, Glyph::Char(_));
                                let (rect, response) = ui.allocate_exact_size(
                                    egui::vec2(22.0, 22.0),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(rect.shrink(2.0), 3.0, *color);
                                if chosen {
                                    ui.painter().rect_stroke(
                                        rect,
                                        3.0,
                                        egui::Stroke::new(2.0, ui.visuals().text_color()),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if response.on_hover_text(*label).clicked() {
                                    look.color = *color;
                                    if matches!(look.glyph, Glyph::Image(_)) {
                                        look.glyph = Look::default().glyph;
                                    }
                                }
                            }
                        });
                        let imported = icons::list(&icon_dir);
                        if imported.is_empty() {
                            ui.weak(crate::lang::tr("Your own PNG or SVG icons: Options > Icons."));
                        } else {
                            ui.label(crate::lang::tr("Imported"));
                            ui.horizontal_wrapped(|ui| {
                                for name in &imported {
                                    let chosen = look.glyph == Glyph::Image(name.clone());
                                    let picture = egui::Image::new(format!(
                                        "file://{}",
                                        icon_dir.join(name).display()
                                    ))
                                    .fit_to_exact_size(egui::vec2(22.0, 22.0));
                                    let button = egui::Button::image(picture).selected(chosen);
                                    if ui.add(button).on_hover_text(name).clicked() {
                                        look.glyph = Glyph::Image(name.clone());
                                    }
                                }
                            });
                        }
                        *icon = look.to_text();
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Save")).clicked() || enter {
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
                                    if Look::parse(icon) == Look::default() {
                                        self.store.icons.remove(&new);
                                    } else {
                                        self.store.icons.insert(new, icon.clone());
                                    }
                                    self.save();
                                    keep = false;
                                }
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::QuickConnect { target, error } => {
                        ui.heading(crate::lang::tr("Quick Connect"));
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
                        // History: click fills the field, double-click connects.
                        let mut pick: Option<(String, bool)> = None;
                        let mut remove: Option<usize> = None;
                        let mut clear = false;
                        if self.settings.quick_history_on && !self.settings.quick_history.is_empty() {
                            ui.add_space(4.0);
                            ui.strong(crate::lang::tr("Recent"));
                            egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                                for (i, entry) in self.settings.quick_history.iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        let r = ui.selectable_label(entry == target.as_str(), entry);
                                        if r.double_clicked() {
                                            pick = Some((entry.clone(), true));
                                        } else if r.clicked() {
                                            pick = Some((entry.clone(), false));
                                        }
                                        if ui
                                            .add(egui::Button::new("×").frame(false).small())
                                            .on_hover_text(crate::lang::tr("Remove from history"))
                                            .clicked()
                                        {
                                            remove = Some(i);
                                        }
                                    });
                                }
                            });
                            if ui.small_button(crate::lang::tr("Clear history")).clicked() {
                                clear = true;
                            }
                        }
                        if let Some(i) = remove {
                            self.settings.quick_history.remove(i);
                            self.save_settings();
                        }
                        if clear {
                            self.settings.quick_history.clear();
                            self.save_settings();
                        }
                        let mut go = enter;
                        if let Some((text, now)) = pick {
                            *target = text;
                            go |= now;
                        }
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Connect")).clicked() || go {
                                match ssh::parse_target(target).filter(|s| ssh::args(s).is_ok()) {
                                    Some(s) => {
                                        self.quick_used(target, &s);
                                        self.connect(s, ui.ctx());
                                        keep = false;
                                    }
                                    None => *error = true,
                                }
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::DeleteSessions(indices) => {
                        match indices.as_slice() {
                            [i] => {
                                let name = self.store.sessions.get(*i).map(|s| s.name.as_str());
                                ui.label(format!(
                                    "Delete session \"{}\"?",
                                    name.unwrap_or_default()
                                ));
                            }
                            many => {
                                ui.label(format!("Delete {} sessions?", many.len()));
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Delete")).clicked() {
                                indices.sort_unstable();
                                // From the end so the earlier indices stay valid.
                                for &i in indices.iter().rev() {
                                    if i >= self.store.sessions.len() {
                                        continue;
                                    }
                                    // Keep the group even if it is now empty.
                                    let gone = self.store.sessions.remove(i);
                                    crate::audit::log(
                                        "session deleted",
                                        &format!("{} ({}@{})", gone.name, gone.user, gone.host),
                                    );
                                    let folder = gone.folder;
                                    if !folder.is_empty() && !self.store.folders.contains(&folder) {
                                        self.store.folders.push(folder);
                                    }
                                }
                                self.clear_selection();
                                self.save();
                                keep = false;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::CloseTab(id) => {
                        ui.label(crate::lang::tr("The tab is still connected or transferring. Close it?"));
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Close Tab")).clicked() {
                                self.close_tab(*id);
                                keep = false;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::CloseTabs(ids) => {
                        ui.label(format!(
                            "{} tabs will be closed and some are still connected. Close them?",
                            ids.len()
                        ));
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Close Tabs")).clicked() {
                                for id in ids.clone() {
                                    self.close_tab(id);
                                }
                                keep = false;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Paste { tab, text } => {
                        ui.heading(format!("Paste {} lines?", text.trim_end().lines().count()));
                        egui::ScrollArea::vertical()
                            .max_height(180.0)
                            .show(ui, |ui| ui.monospace(text.as_str()));
                        ui.weak(crate::lang::tr("Enter pastes, Esc cancels."));
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.horizontal(|ui| {
                            let paste = ui.button(crate::lang::tr("Paste"));
                            paste.request_focus();
                            if paste.clicked() || enter {
                                if let Some(t) = self
                                    .tabs
                                    .iter()
                                    .find(|t| t.id == *tab)
                                    .and_then(|t| t.content.terminal())
                                {
                                    view::paste(t, text, self.settings.plain_paste, self.settings.paste_delay_ms);
                                }
                                keep = false;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked()
                                || ui.input(|i| i.key_pressed(egui::Key::Escape))
                            {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Color {
                        target,
                        style,
                        inherited,
                    } => {
                        let what = match target {
                            crate::app::ColorTarget::Group(folder) => {
                                format!("{}: {folder}", crate::lang::tr("Group"))
                            }
                            crate::app::ColorTarget::Session(i) => self
                                .store
                                .sessions
                                .get(*i)
                                .map(|s| s.name.clone())
                                .unwrap_or_default(),
                            crate::app::ColorTarget::Tab(id) => self
                                .tabs
                                .iter()
                                .find(|t| t.id == *id)
                                .map(|t| t.session.name.clone())
                                .unwrap_or_default(),
                        };
                        ui.heading(crate::lang::tr("Set Color"));
                        ui.label(what);
                        ui.add_space(4.0);
                        crate::tabcolor::editor(ui, "dialog", style, inherited, &self.settings.scheme);
                        ui.add_space(4.0);
                        ui.weak(crate::lang::tr(match target {
                            crate::app::ColorTarget::Group(_) => {
                                "Sessions of the group take these colors unless they have their own."
                            }
                            _ => "Saved with the session: its tabs get these colors every time.",
                        }));
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("OK")).clicked() {
                                let target = target.clone();
                                let style = style.clone();
                                self.set_style(&target, style);
                                keep = false;
                            }
                            if ui.button(crate::lang::tr("Reset")).clicked() {
                                *style = crate::config::TabStyle::default();
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Rename { tab, text } => {
                        ui.heading(crate::lang::tr("Rename Tab"));
                        let edit = ui.add(
                            egui::TextEdit::singleline(text)
                                .hint_text("New name")
                                .desired_width(260.0),
                        );
                        if !edit.has_focus() && !edit.lost_focus() {
                            edit.request_focus();
                        }
                        let enter =
                            edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.weak(crate::lang::tr("Empty: use the name of the session again."));
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("OK")).clicked() || enter {
                                let name = text.trim().to_string();
                                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == *tab) {
                                    t.custom = (!name.is_empty()).then_some(name);
                                }
                                keep = false;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::TabGroup { group, name, color } => {
                        ui.heading(crate::lang::tr("Tab Group"));
                        let edit = ui.add(
                            egui::TextEdit::singleline(name)
                                .hint_text(crate::lang::tr("Name of the group"))
                                .desired_width(260.0),
                        );
                        // Only at first: later the colour fields take the focus.
                        let first = ui.make_persistent_id("tab group name focus");
                        if !ui.data(|d| d.get_temp::<bool>(first).unwrap_or(false)) {
                            edit.request_focus();
                            ui.data_mut(|d| d.insert_temp(first, true));
                        }
                        let enter =
                            edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        ui.add_space(4.0);
                        if let Some(chosen) = crate::app::color_dots(ui, *color) {
                            *color = chosen;
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("OK")).clicked() || enter {
                                if let Some(g) =
                                    self.tab_groups.iter_mut().find(|g| g.id == *group)
                                {
                                    let text = name.trim();
                                    if !text.is_empty() {
                                        g.name = text.to_string();
                                    }
                                    g.color = *color;
                                }
                                keep = false;
                                ui.data_mut(|d| d.remove_temp::<bool>(first));
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                                ui.data_mut(|d| d.remove_temp::<bool>(first));
                            }
                        });
                    }
                    Dialog::Quit => {
                        let n = self.tabs.iter().filter(|t| t.needs_confirm()).count();
                        ui.label(format!("{n} tab(s) still connected. Exit anyway?"));
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Exit")).clicked() {
                                quit = true;
                                keep = false;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Log { title, text } => {
                        ui.strong(format!("Connection log: {title}"));
                        ui.weak(crate::lang::tr("Passwords are not written here."));
                        egui::ScrollArea::both()
                            .max_height(380.0)
                            .max_width(640.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut text.as_str())
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY)
                                        .desired_rows(16),
                                );
                            });
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Copy")).clicked() {
                                ui.ctx().copy_text(text.clone());
                            }
                            if ui.button(crate::lang::tr("Close")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Message(text) => {
                        ui.label(text.as_str());
                        if ui.button(crate::lang::tr("OK")).clicked() {
                            keep = false;
                        }
                    }
                    Dialog::GroupGateway { folder, gateway } => {
                        let count = self
                            .store
                            .sessions
                            .iter()
                            .filter(|s| in_group(&s.folder, folder) && s.is_ssh())
                            .count();
                        ui.heading(crate::lang::tr("Gateway for the whole group"));
                        ui.label(format!(
                            "Sends all {count} SSH session(s) in \"{folder}\" and its subgroups \
                             through one server, or connects them directly."
                        ));
                        let names: Vec<String> = self
                            .settings
                            .gateways
                            .iter()
                            .map(|g| g.name.clone())
                            .collect();
                        ui.horizontal(|ui| {
                            ui.label(crate::lang::tr("Through"));
                            egui::ComboBox::from_id_salt("group gateway")
                                .selected_text(if gateway.is_empty() {
                                    "Nothing (direct)"
                                } else {
                                    gateway.as_str()
                                })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(gateway, String::new(), crate::lang::tr("Nothing (direct)"));
                                    for name in &names {
                                        ui.selectable_value(gateway, name.clone(), name);
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Apply")).clicked() {
                                let folder = folder.clone();
                                for s in &mut self.store.sessions {
                                    if s.is_ssh() && in_group(&s.folder, &folder) {
                                        s.gateway.clone_from(gateway);
                                    }
                                }
                                self.save();
                                keep = false;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::GroupLogin {
                        folder,
                        entry,
                        search,
                        script,
                        clear_user,
                    } => {
                        let count = self
                            .store
                            .sessions
                            .iter()
                            .filter(|s| in_group(&s.folder, folder))
                            .count();
                        ui.heading(crate::lang::tr("Login for the whole group"));
                        ui.label(format!(
                            "Sets the KeePass entry of all {count} SSH session(s) in \"{folder}\" \
                             and its subgroups. Change the password of that entry once, and \
                             every one of them uses it."
                        ));
                        ui.add_space(4.0);
                        let entries = self
                            .keepass
                            .as_ref()
                            .map(|k| k.entries())
                            .unwrap_or_default();
                        let describe = |e: &crate::keystore::Found| {
                            if e.user.is_empty() {
                                e.title.clone()
                            } else {
                                format!("{} ({})", e.title, e.user)
                            }
                        };
                        let shown = entries
                            .iter()
                            .find(|e| e.id == *entry)
                            .map_or("Choose an entry".to_string(), describe);
                        egui::Grid::new("group login")
                            .num_columns(2)
                            .show(ui, |ui| {
                                ui.label(crate::lang::tr("Find"));
                                ui.add(
                                    egui::TextEdit::singleline(search)
                                        .hint_text("narrows the list below")
                                        .desired_width(270.0),
                                );
                                ui.end_row();
                                ui.label(crate::lang::tr("Entry"));
                                egui::ComboBox::from_id_salt("group login entry")
                                    .width(270.0)
                                    .truncate()
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        let wanted = search.to_lowercase();
                                        for e in &entries {
                                            let text = describe(e);
                                            if text.to_lowercase().contains(&wanted) {
                                                ui.selectable_value(entry, e.id.clone(), text);
                                            }
                                        }
                                    });
                                ui.end_row();
                                let scripts: Vec<(String, String)> = self
                                    .plugins
                                    .iter()
                                    .filter(|p| p.is_login_script())
                                    .map(|p| (p.manifest.protocol.clone(), p.label().to_string()))
                                    .collect();
                                if !scripts.is_empty() {
                                    ui.label(crate::lang::tr("After login"));
                                    let now = match script.as_str() {
                                        "keep" => "Keep as it is".to_string(),
                                        "" => "Nothing".to_string(),
                                        id => scripts
                                            .iter()
                                            .find(|(p, _)| p == id)
                                            .map_or(id.to_string(), |(_, l)| l.clone()),
                                    };
                                    egui::ComboBox::from_id_salt("group login script")
                                        .width(270.0)
                                        .selected_text(now)
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                script,
                                                "keep".to_string(),
                                                "Keep as it is",
                                            );
                                            ui.selectable_value(script, String::new(), crate::lang::tr("Nothing"));
                                            for (id, label) in &scripts {
                                                ui.selectable_value(script, id.clone(), label);
                                            }
                                        });
                                    ui.end_row();
                                }
                            });
                        ui.checkbox(
                            clear_user,
                            crate::lang::tr("Use the user name of the entry (empty the session's)"),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    !entry.is_empty() && count > 0,
                                    egui::Button::new(crate::lang::tr("Apply")),
                                )
                                .clicked()
                            {
                                for s in self
                                    .store
                                    .sessions
                                    .iter_mut()
                                    .filter(|s| s.is_ssh() && in_group(&s.folder, folder))
                                {
                                    s.keepass_entry.clone_from(entry);
                                    if *clear_user {
                                        s.user.clear();
                                    }
                                    if script != "keep" {
                                        s.login_script.clone_from(script);
                                    }
                                }
                                self.save();
                                keep = false;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Script {
                        session,
                        plugin,
                        values,
                        then,
                        error,
                    } => {
                        let found = self
                            .plugins
                            .iter()
                            .find(|p| p.manifest.protocol == *plugin)
                            .cloned();
                        let Some(found) = found else {
                            keep = false;
                            return;
                        };
                        ui.heading(found.manifest.name.as_str());
                        ui.label(format!("Connecting to {}", session.name));
                        let mut enter = false;
                        let active: Vec<bool> = (0..values.len())
                            .map(|i| found.field_active(i, values))
                            .collect();
                        egui::Grid::new("script values")
                            .num_columns(2)
                            .show(ui, |ui| {
                                for (i, field) in found.manifest.fields.iter().enumerate() {
                                    if !active[i] {
                                        continue;
                                    }
                                    ui.label(field.label_or_id());
                                    if !field.options.is_empty() {
                                        egui::ComboBox::from_id_salt(("script option", i))
                                            .selected_text(values[i].as_str())
                                            .show_ui(ui, |ui| {
                                                for option in &field.options {
                                                    ui.selectable_value(
                                                        &mut *values[i],
                                                        option.clone(),
                                                        option,
                                                    );
                                                }
                                            });
                                        ui.end_row();
                                        continue;
                                    }
                                    let edit = ui.add(
                                        egui::TextEdit::singleline(&mut *values[i])
                                            .password(field.secret)
                                            .desired_width(240.0),
                                    );
                                    if i == 0 && ui.memory(|m| m.focused().is_none()) {
                                        edit.request_focus();
                                    }
                                    enter |= edit.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter));
                                    ui.end_row();
                                }
                            });
                        if !error.is_empty() {
                            ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                        }
                        ui.horizontal(|ui| {
                            if ui.button(crate::lang::tr("Connect")).clicked() || enter {
                                match found.script(values) {
                                    Ok(script) => {
                                        for (field, value) in
                                            found.manifest.fields.iter().zip(values.iter())
                                        {
                                            if !field.secret {
                                                self.script_last.insert(
                                                    format!("{plugin}/{}", field.id),
                                                    value.to_string(),
                                                );
                                            }
                                        }
                                        self.pending_script = Some(script);
                                        keep = false;
                                        self.connect(session.clone(), ui.ctx());
                                        self.pending_script = None;
                                        let rest = std::mem::take(then);
                                        if !rest.is_empty() {
                                            self.run_now(Action::Connect(rest), ui.ctx());
                                        }
                                    }
                                    Err(e) => *error = format!("{e:#}"),
                                }
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
                                keep = false;
                            }
                        });
                    }
                    Dialog::Unlock {
                        password,
                        error,
                        then,
                    } => {
                        ui.heading(crate::lang::tr("Unlock KeePass"));
                        ui.label(self.settings.keepass_database.as_str());
                        ui.label(crate::lang::tr("Database password"));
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
                            if ui.button(crate::lang::tr("Unlock")).clicked() || enter {
                                let path = std::path::Path::new(&self.settings.keepass_database);
                                let key_file = &self.settings.keepass_key_file;
                                match KeePass::open(path, password, key_file) {
                                    Ok(keepass) => {
                                        self.keepass = Some(keepass);
                                        self.keepass_unlocked();
                                        go = true;
                                    }
                                    Err(e) => {
                                        *error = format!("{e:#}");
                                        *password = Zeroizing::default();
                                    }
                                }
                            }
                            if ui.button(crate::lang::tr("Connect without it")).clicked() {
                                go = true;
                            }
                            if ui.button(crate::lang::tr("Cancel")).clicked() {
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
                    Dialog::Options(state) => {
                        keep = self.options_ui(ui, state);
                    }
                    Dialog::About => {
                        ui.heading(concat!("tabterm ", env!("CARGO_PKG_VERSION")));
                        ui.label(crate::lang::tr("Tabbed SSH session manager. MIT OR Apache-2.0."));
                        ui.label(
                            crate::lang::tr("No telemetry. Passwords are saved only in your KeePass database."),
                        );
                        ui.label(format!("Sessions file: {}", self.path.display()));
                        if ui.button(crate::lang::tr("OK")).clicked() {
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
        if keep && self.dialog.is_none() && self.screen_lock.is_none() {
            self.dialog = Some(dialog);
        }
        if self.dialog.is_none() {
            // Give the keyboard back to the terminal.
            self.focus_terminal = true;
            ctx.request_repaint();
        }
    }

    /// Saves a one-time code key typed in a form into a KeePass entry.
    pub fn save_otp(&mut self, entry: &str, key: &str) -> anyhow::Result<()> {
        if key.trim().is_empty() {
            return Ok(());
        }
        let key = crate::totp::Import::parse(key).map_err(|e| anyhow::anyhow!(e))?;
        if entry.is_empty() {
            anyhow::bail!("Choose a KeePass entry (or type a password to make one) for the key.");
        }
        self.keepass
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("Unlock the KeePass database first."))?
            .set_otp(entry, &key)
    }

    /// Saves a newly typed password and links the session to it.
    fn save_password(&mut self, session: &mut Session, password: &str) -> anyhow::Result<()> {
        if password.is_empty() {
            return Ok(());
        }
        let tag = self.settings.keepass_tag.trim().to_string();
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
            &tag,
        )?;
        Ok(())
    }

    /// Port, speed and framing of a serial session.
    /// The settings of the login script chosen for a session, shown under
    /// "After login": the values to type and the KeePass entry for the login.
    fn script_settings(&self, ui: &mut egui::Ui, draft: &mut Session) {
        let Some(plugin) = self
            .plugins
            .iter()
            .find(|p| p.manifest.protocol == draft.login_script && p.is_login_script())
        else {
            return;
        };
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(format!("{} settings", plugin.label()));
            // The values as they stand, to tell which fields apply.
            let mut now: Vec<Zeroizing<String>> = plugin
                .manifest
                .fields
                .iter()
                .map(|f| {
                    let saved = draft.script_values.get(&f.id).cloned();
                    Zeroizing::new(if f.options.is_empty() {
                        saved.unwrap_or_else(|| f.default.clone())
                    } else {
                        saved
                            .filter(|v| f.options.contains(v))
                            .or_else(|| Some(f.default.clone()).filter(|d| f.options.contains(d)))
                            .or_else(|| f.options.first().cloned())
                            .unwrap_or_default()
                    })
                })
                .collect();
            let mut keepass_used = false;
            egui::Grid::new("script settings")
                .num_columns(2)
                .show(ui, |ui| {
                    for (i, f) in plugin.manifest.fields.iter().enumerate() {
                        if !plugin.field_active(i, &now) {
                            continue;
                        }
                        if f.source.starts_with("keepass-") {
                            keepass_used = true;
                            continue;
                        }
                        if f.secret {
                            continue;
                        }
                        ui.label(f.label_or_id());
                        let mut value = now[i].to_string();
                        let changed = if f.options.is_empty() {
                            ui.add(egui::TextEdit::singleline(&mut value).desired_width(240.0))
                                .changed()
                        } else {
                            let before = value.clone();
                            egui::ComboBox::from_id_salt(("script option", i))
                                .selected_text(value.as_str())
                                .show_ui(ui, |ui| {
                                    for option in &f.options {
                                        ui.selectable_value(&mut value, option.clone(), option);
                                    }
                                });
                            value != before
                        };
                        if changed {
                            draft.script_values.insert(f.id.clone(), value.clone());
                            *now[i] = value;
                        }
                        ui.end_row();
                    }
                    if keepass_used {
                        ui.label(crate::lang::tr("Login"));
                        match &self.keepass {
                            Some(keepass) => {
                                let entries = keepass.entries();
                                let shown = if draft.script_entry.is_empty() {
                                    "Choose a login".to_string()
                                } else {
                                    entries
                                        .iter()
                                        .find(|e| e.id == draft.script_entry)
                                        .map_or("Missing entry".to_string(), |e| {
                                            format!("{} ({})", e.title, e.user)
                                        })
                                };
                                egui::ComboBox::from_id_salt("script entry")
                                    .width(240.0)
                                    .truncate()
                                    .selected_text(shown)
                                    .show_ui(ui, |ui| {
                                        let key = egui::Id::NULL.with("script entry filter");
                                        let mut filter: String = ui
                                            .data_mut(|d| d.get_temp::<String>(key))
                                            .unwrap_or_default();
                                        ui.add(
                                            egui::TextEdit::singleline(&mut filter)
                                                .hint_text("find")
                                                .desired_width(220.0),
                                        );
                                        let wanted = filter.to_lowercase();
                                        ui.data_mut(|d| d.insert_temp(key, filter));
                                        ui.selectable_value(
                                            &mut draft.script_entry,
                                            String::new(),
                                            "None",
                                        );
                                        for e in &entries {
                                            let text = format!("{} ({})", e.title, e.user);
                                            if text.to_lowercase().contains(&wanted) {
                                                ui.selectable_value(
                                                    &mut draft.script_entry,
                                                    e.id.clone(),
                                                    text,
                                                );
                                            }
                                        }
                                    });
                            }
                            None => {
                                ui.weak(crate::lang::tr("Unlock KeePass below to choose it."));
                            }
                        }
                        ui.end_row();
                    }
                });
            if keepass_used {
                ui.weak(crate::lang::tr(
                    "The user name and password come from this KeePass entry when \
                     connecting. Change the password there once.",
                ));
            }
        });
    }

    fn serial_fields(&mut self, ui: &mut egui::Ui, draft: &mut Session) {
        egui::Grid::new("serial fields")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Port"));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.serial_port)
                            .hint_text(if cfg!(windows) {
                                "COM3"
                            } else {
                                "/dev/ttyUSB0"
                            })
                            .desired_width(170.0),
                    );
                    egui::ComboBox::from_id_salt("serial ports")
                        .selected_text("Found")
                        .width(80.0)
                        .show_ui(ui, |ui| {
                            let ports = crate::serial::ports();
                            if ports.is_empty() {
                                ui.weak(crate::lang::tr("No ports found"));
                            }
                            for port in ports {
                                ui.selectable_value(&mut draft.serial_port, port.clone(), port);
                            }
                        });
                });
                ui.end_row();
                ui.label(crate::lang::tr("Speed (baud)"));
                ui.horizontal(|ui| {
                    // Any speed can be typed; the list holds the usual ones.
                    let mut text = draft.baud.to_string();
                    let edit = ui.add(egui::TextEdit::singleline(&mut text).desired_width(90.0));
                    if edit.changed() {
                        let digits: String = text.chars().filter(char::is_ascii_digit).collect();
                        draft.baud = digits.parse().unwrap_or(0).min(10_000_000);
                    }
                    egui::ComboBox::from_id_salt("serial baud")
                        .selected_text("List")
                        .width(46.0)
                        .show_ui(ui, |ui| {
                            for baud in crate::serial::BAUDS {
                                ui.selectable_value(&mut draft.baud, *baud, baud.to_string());
                            }
                        });
                });
                ui.end_row();
                ui.label(crate::lang::tr("Data bits"));
                egui::ComboBox::from_id_salt("serial data")
                    .selected_text(draft.data_bits.to_string())
                    .show_ui(ui, |ui| {
                        for bits in 5..=8u8 {
                            ui.selectable_value(&mut draft.data_bits, bits, bits.to_string());
                        }
                    });
                ui.end_row();
                ui.label(crate::lang::tr("Parity"));
                egui::ComboBox::from_id_salt("serial parity")
                    .selected_text(draft.parity.clone())
                    .show_ui(ui, |ui| {
                        for p in crate::serial::PARITIES {
                            ui.selectable_value(&mut draft.parity, (*p).to_string(), *p);
                        }
                    });
                ui.end_row();
                ui.label(crate::lang::tr("Stop bits"));
                egui::ComboBox::from_id_salt("serial stop")
                    .selected_text(draft.stop_bits.to_string())
                    .show_ui(ui, |ui| {
                        for bits in 1..=2u8 {
                            ui.selectable_value(&mut draft.stop_bits, bits, bits.to_string());
                        }
                    });
                ui.end_row();
                ui.label(crate::lang::tr("Flow control"));
                egui::ComboBox::from_id_salt("serial flow")
                    .selected_text(draft.flow.clone())
                    .show_ui(ui, |ui| {
                        for f in crate::serial::FLOWS {
                            ui.selectable_value(&mut draft.flow, (*f).to_string(), *f);
                        }
                    });
                ui.end_row();
            });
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
        ui.strong(crate::lang::tr("Password (KeePass)"));
        if self.settings.keepass_database.is_empty() {
            ui.weak(crate::lang::tr(
                "To save passwords, choose a database in Options > Global > Credentials.",
            ));
            return;
        }
        let Some(keepass) = &self.keepass else {
            if !draft.keepass_entry.is_empty() {
                ui.label(crate::lang::tr(
                    "A saved password is linked to this session.",
                ));
            }
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut **database_password)
                        .password(true)
                        .hint_text("database password")
                        .desired_width(200.0),
                );
                if ui.button(crate::lang::tr("Unlock")).clicked() {
                    let path = std::path::Path::new(&self.settings.keepass_database);
                    let key_file = &self.settings.keepass_key_file;
                    match KeePass::open(path, database_password, key_file) {
                        Ok(keepass) => {
                            self.keepass = Some(keepass);
                            self.keepass_unlocked();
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
        egui::Grid::new("entry")
            .num_columns(2)
            .min_col_width(LABEL_W)
            .show(ui, |ui| {
                ui.label(crate::lang::tr("Find"));
                ui.add(
                    egui::TextEdit::singleline(search)
                        .hint_text("narrows the list below")
                        .desired_width(270.0),
                );
                ui.end_row();
                ui.label(crate::lang::tr("Entry"));
                egui::ComboBox::from_id_salt("keepass entry")
                    .width(270.0)
                    .truncate()
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut draft.keepass_entry,
                            String::new(),
                            crate::lang::tr("None"),
                        );
                        let wanted = search.to_lowercase();
                        for entry in &entries {
                            let text = describe(&entry.title, &entry.user, &entry.group);
                            if text.to_lowercase().contains(&wanted)
                                && ui
                                    .selectable_value(
                                        &mut draft.keepass_entry,
                                        entry.id.clone(),
                                        text,
                                    )
                                    .clicked()
                                && draft.user.is_empty()
                            {
                                draft.user.clone_from(&entry.user);
                            }
                        }
                    });
                ui.end_row();
                ui.label(crate::lang::tr("Password"));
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
            ui.weak(crate::lang::tr(
                "KDBX 3: entries can be used. To save here, change the format to KDBX 4.",
            ));
        }
        if !draft.keepass_entry.is_empty() && !new_password.is_empty() {
            ui.weak(crate::lang::tr(
                "Replaces the password of that entry; the old one goes to its history.",
            ));
        }
    }
}

/// Whether a session's group is `folder` or inside it.
fn in_group(session_folder: &str, folder: &str) -> bool {
    session_folder == folder
        || session_folder
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// A PuTTY private key (.ppk); the system OpenSSH cannot use it.
fn is_putty_key(path: &str) -> bool {
    std::path::Path::new(path.trim())
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ppk"))
}

/// Lets the user pick a private key file; starts in `~/.ssh` when it exists.
fn pick_key_file() -> Option<String> {
    let mut dialog = rfd::FileDialog::new().set_title("Choose an OpenSSH private key");
    if let Some(dirs) = directories::UserDirs::new() {
        let ssh = dirs.home_dir().join(".ssh");
        dialog = dialog.set_directory(if ssh.is_dir() {
            ssh
        } else {
            dirs.home_dir().to_path_buf()
        });
    }
    dialog.pick_file().map(|p| p.to_string_lossy().into_owned())
}

/// A field for a one-time code key (base32 or an `otpauth://` link), with the
/// kind it was recognised as and the code it gives now.
pub fn otp_key_ui(ui: &mut egui::Ui, key: &mut Zeroizing<String>) {
    ui.horizontal(|ui| {
        ui.label(crate::lang::tr("2FA key"));
        ui.add(
            egui::TextEdit::singleline(&mut **key)
                .password(true)
                .hint_text("paste the key, or leave empty to keep the saved one")
                .desired_width(300.0),
        );
    });
    if key.trim().is_empty() {
        return;
    }
    match crate::totp::Import::parse(key) {
        Ok(parsed) => {
            let code = parsed.code_now().map(|c| c.to_string()).unwrap_or_default();
            ui.weak(format!("{}. Code now: {code}", parsed.describe()));
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
        Err(e) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
    }
}
