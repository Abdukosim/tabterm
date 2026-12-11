//! Main window: state, menu, toolbar, tabs and the unlock screen.

use std::collections::BTreeSet;
use std::path::PathBuf;

use eframe::egui::{self, Color32, Key, Modifiers, Sense, ViewportCommand};
use zeroize::Zeroizing;

use crate::config::{Loaded, Session, Store};
use crate::dialogs::Dialog;
use crate::fonts::SystemFonts;
use crate::keystore::KeePass;
use crate::offer::Offer;
use crate::settings::Settings;
use crate::sftp_view::{SftpView, ViewEvent};
use crate::terminal::Terminal;
use crate::theme;
use crate::vault::{Envelope, Vault};
use crate::view::{self, ViewState};
use crate::{putty, ssh};

pub enum Content {
    Shell {
        terminal: Result<Terminal, String>,
        view: ViewState,
        /// The saved password, while `ssh` may still ask for it.
        _offer: Option<Offer>,
    },
    Files(Box<SftpView>),
}

pub struct Tab {
    pub id: u64,
    pub session: Session,
    pub content: Content,
}

const GREEN: Color32 = Color32::from_rgb(0x3f, 0xb9, 0x50);
const RED: Color32 = Color32::from_rgb(0xe0, 0x4b, 0x4b);

impl Tab {
    /// Closing it would interrupt something.
    pub fn is_running(&self) -> bool {
        match &self.content {
            Content::Shell { terminal, .. } => terminal.as_ref().is_ok_and(Terminal::is_running),
            Content::Files(files) => files.is_transferring(),
        }
    }

    fn is_dropped(&self) -> bool {
        match &self.content {
            Content::Shell { .. } => !self.is_running(),
            Content::Files(files) => !files.is_alive(),
        }
    }

    fn title(&self) -> String {
        match self.content {
            Content::Shell { .. } => self.session.name.clone(),
            Content::Files(_) => format!("SFTP: {}", self.session.name),
        }
    }

    fn status(&self) -> (Color32, String) {
        match &self.content {
            Content::Shell { terminal, .. } => match terminal {
                Ok(t) => match t.exit_code() {
                    // `ssh` is running; it may still be asking for a password.
                    None => (GREEN, "Running".into()),
                    Some(0) => (Color32::GRAY, "Disconnected".into()),
                    Some(code) => (RED, format!("Disconnected (exit code {code})")),
                },
                Err(_) => (RED, "Failed".into()),
            },
            Content::Files(files) => {
                if !files.is_alive() {
                    (RED, "Disconnected".into())
                } else if files.is_connected() {
                    (GREEN, "SFTP connected".into())
                } else {
                    (Color32::GRAY, "SFTP connecting…".into())
                }
            }
        }
    }
}

pub enum Action {
    Connect(Vec<Session>),
    Files(Session),
    New(String),
    Edit(usize),
    Duplicate(usize),
    Delete(Vec<usize>),
    /// Sessions to move into the folder `String` (`""` is the root).
    Move(Vec<usize>, String),
    /// New folder under a parent, optionally taking sessions with it.
    NewFolder(String, Vec<usize>),
    EditFolder(String),
    DeleteFolder(String),
    QuickConnect,
    Import,
    CloseTab(u64),
    Reconnect,
    Disconnect,
    Appearance,
    MasterPassword,
    KeePassSettings,
    SshOptions,
    LockKeePass,
    About,
    Quit,
}

struct Locked {
    envelope: Envelope,
    password: Zeroizing<String>,
    error: String,
}

pub struct App {
    pub store: Store,
    pub path: PathBuf,
    /// Set when a master password is in use.
    pub vault: Option<Vault>,
    locked: Option<Locked>,
    /// The password database, while unlocked.
    pub keepass: Option<KeePass>,
    /// Saving is disabled if the file exists but could not be read.
    read_only: bool,
    pub settings: Settings,
    pub settings_path: PathBuf,
    pub fonts: Option<SystemFonts>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    next_id: u64,
    pub selected: BTreeSet<usize>,
    /// Start of a Shift+click range.
    pub anchor: Option<usize>,
    /// Sessions in the order they are shown in the tree.
    pub order: Vec<usize>,
    pub filter: String,
    show_manager: bool,
    /// Unpinned Session Manager is showing over the terminal.
    sidebar_open: bool,
    overlay_id: egui::Id,
    /// The "Enter host" box of the toolbar.
    quick_host: String,
    pub dialog: Option<Dialog>,
    pub focus_terminal: bool,
    pub quit_confirmed: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Ctrl+Minus and friends belong to the remote shell.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let path = Store::default_path();
        let settings_path = Settings::path_for(&path);
        let mut app = Self {
            store: Store::default(),
            vault: None,
            locked: None,
            keepass: None,
            read_only: false,
            settings: Settings::load(&settings_path),
            settings_path,
            fonts: None,
            tabs: Vec::new(),
            active: 0,
            next_id: 0,
            selected: BTreeSet::new(),
            anchor: None,
            order: Vec::new(),
            filter: String::new(),
            show_manager: true,
            sidebar_open: false,
            overlay_id: egui::Id::unique("sessions overlay"),
            quick_host: String::new(),
            dialog: None,
            focus_terminal: false,
            quit_confirmed: false,
            path,
        };
        match Store::load(&app.path) {
            Ok(Loaded::Plain(store)) => app.store = store,
            Ok(Loaded::Locked(envelope)) => {
                app.locked = Some(Locked {
                    envelope,
                    password: Zeroizing::default(),
                    error: String::new(),
                });
            }
            Err(e) => {
                app.read_only = true;
                app.dialog = Some(Dialog::Message(format!(
                    "{e:#}\n\nChanges will not be saved until the file is fixed."
                )));
            }
        }
        app.apply_theme(&cc.egui_ctx);
        if !app.settings.font.is_empty() {
            app.apply_font(&cc.egui_ctx);
        }
        app
    }

    pub fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_theme(if self.settings.dark_interface {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::Light
        });
        // Flat, compact controls like a desktop application.
        ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = egui::vec2(6.0, 4.0);
            style.spacing.button_padding = egui::vec2(6.0, 3.0);
            style.spacing.menu_margin = egui::Margin::symmetric(4, 4);
            let radius = egui::CornerRadius::same(2);
            let widgets = &mut style.visuals.widgets;
            for w in [
                &mut widgets.inactive,
                &mut widgets.hovered,
                &mut widgets.active,
                &mut widgets.open,
            ] {
                w.corner_radius = radius;
            }
            style.visuals.menu_corner_radius = radius;
            style.visuals.window_corner_radius = egui::CornerRadius::same(4);
        });
    }

    pub fn apply_font(&mut self, ctx: &egui::Context) {
        self.fonts
            .get_or_insert_with(SystemFonts::load)
            .apply(ctx, &self.settings.font);
    }

    pub fn save(&mut self) {
        if self.read_only {
            return;
        }
        if let Err(e) = self.store.save(&self.path, self.vault.as_ref()) {
            self.dialog = Some(Dialog::Message(format!("Cannot save: {e:#}")));
        }
    }

    pub fn can_save(&self) -> bool {
        !self.read_only
    }

    pub fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.settings_path) {
            self.dialog = Some(Dialog::Message(format!("Cannot save settings: {e:#}")));
        }
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// The saved password of a session, ready for `ssh` to collect.
    fn offer(&mut self, session: &Session) -> Option<Offer> {
        if session.keepass_entry.is_empty() {
            return None;
        }
        let keepass = self.keepass.as_mut()?;
        // Pick up a password changed in KeePassXC; else use what we have.
        let _ = keepass.refresh();
        let Some(password) = keepass.password(&session.keepass_entry) else {
            self.dialog = Some(Dialog::Message(format!(
                "The KeePass entry of \"{}\" no longer exists. Choose another \
                 one in the session properties.",
                session.name
            )));
            return None;
        };
        Offer::new(session, password).ok()
    }

    fn needs_unlock<'a>(&self, mut sessions: impl Iterator<Item = &'a Session>) -> bool {
        self.keepass.is_none()
            && !self.settings.keepass_database.is_empty()
            && sessions.any(|s| !s.keepass_entry.is_empty())
    }

    /// The session as `ssh` should see it, with the program wide options.
    fn effective(&self, session: &Session) -> Session {
        let mut session = session.clone();
        session.legacy_algorithms |= self.settings.legacy_ssh;
        session
    }

    fn shell(&mut self, session: &Session, ctx: &egui::Context) -> Content {
        let offer = self.offer(session);
        let session = &self.effective(session);
        let envs = offer.as_ref().map_or(&[][..], Offer::envs);
        let terminal = ssh::args(session)
            .and_then(|args| Terminal::spawn("ssh", &args, envs, ctx.clone()))
            .map_err(|e| format!("{e:#}"));
        Content::Shell {
            terminal,
            view: ViewState::default(),
            _offer: offer,
        }
    }

    fn files(&mut self, session: &Session, ctx: &egui::Context) -> Content {
        let offer = self.offer(session);
        let session = self.effective(session);
        Content::Files(Box::new(SftpView::open(&session, offer, ctx)))
    }

    fn add_tab(&mut self, session: Session, content: Content) {
        self.next_id += 1;
        self.tabs.push(Tab {
            id: self.next_id,
            session,
            content,
        });
        self.active = self.tabs.len() - 1;
        self.focus_terminal = true;
    }

    pub fn connect(&mut self, session: Session, ctx: &egui::Context) {
        let content = self.shell(&session, ctx);
        self.add_tab(session, content);
    }

    pub fn close_tab(&mut self, id: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            self.tabs.remove(i);
            if self.active > i || self.active >= self.tabs.len() {
                self.active = self.active.saturating_sub(1);
            }
            self.focus_terminal = true;
        }
    }

    /// Runs an action, first asking for the password database if it needs it.
    fn run(&mut self, action: Action, ctx: &egui::Context) {
        let locked = match &action {
            Action::Connect(sessions) => self.needs_unlock(sessions.iter()),
            Action::Files(session) => self.needs_unlock(std::iter::once(session)),
            Action::Reconnect => {
                self.needs_unlock(self.tabs.get(self.active).map(|t| &t.session).into_iter())
            }
            _ => false,
        };
        if locked {
            self.dialog = Some(Dialog::unlock(action));
        } else {
            self.run_now(action, ctx);
        }
    }

    pub fn run_now(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Connect(sessions) => {
                for session in sessions {
                    self.connect(session, ctx);
                }
            }
            Action::Files(session) => {
                let files = self.files(&session, ctx);
                self.add_tab(session, files);
            }
            Action::New(folder) => {
                let draft = Session {
                    folder,
                    ..Default::default()
                };
                self.dialog = Some(Dialog::edit(None, draft));
            }
            Action::Edit(i) => {
                if let Some(s) = self.store.sessions.get(i) {
                    self.dialog = Some(Dialog::edit(Some(i), s.clone()));
                }
            }
            Action::Duplicate(i) => {
                if let Some(s) = self.store.sessions.get(i) {
                    let mut copy = s.clone();
                    copy.name.push_str(" (copy)");
                    // A copy is usually edited into another server, which
                    // must not receive this one's password by accident.
                    copy.keepass_entry.clear();
                    self.dialog = Some(Dialog::edit(None, copy));
                }
            }
            Action::Delete(indices) => self.dialog = Some(Dialog::DeleteSessions(indices)),
            Action::Move(indices, folder) => {
                self.store.move_sessions(&indices, &folder);
                self.save();
            }
            Action::NewFolder(parent, members) => {
                let name = if parent.is_empty() {
                    parent
                } else {
                    format!("{parent}/")
                };
                self.dialog = Some(Dialog::Folder {
                    old: None,
                    name,
                    icon: String::new(),
                    members,
                });
            }
            Action::EditFolder(folder) => {
                self.dialog = Some(Dialog::Folder {
                    icon: self.store.icons.get(&folder).cloned().unwrap_or_default(),
                    name: folder.clone(),
                    old: Some(folder),
                    members: Vec::new(),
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
                        self.clear_selection();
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
                let Some(tab) = self.tabs.get(self.active) else {
                    return;
                };
                let (id, session) = (tab.id, tab.session.clone());
                let content = match tab.content {
                    Content::Shell { .. } => self.shell(&session, ctx),
                    Content::Files(_) => self.files(&session, ctx),
                };
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.content = content;
                    self.focus_terminal = true;
                }
            }
            Action::Disconnect => match self.tabs.get_mut(self.active).map(|t| &mut t.content) {
                Some(Content::Shell {
                    terminal: Ok(t), ..
                }) => t.kill(),
                Some(Content::Files(files)) => files.disconnect(),
                _ => {}
            },
            Action::Appearance => {
                self.fonts.get_or_insert_with(SystemFonts::load);
                self.dialog = Some(Dialog::Appearance);
            }
            Action::MasterPassword => self.dialog = Some(Dialog::password()),
            Action::KeePassSettings => {
                self.dialog = Some(Dialog::keepass(self));
            }
            Action::LockKeePass => self.keepass = None,
            Action::SshOptions => self.dialog = Some(Dialog::SshOptions),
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
                if ui.button("New Group…").clicked() {
                    actions.push(Action::NewFolder(String::new(), Vec::new()));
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
                if ui
                    .checkbox(&mut self.settings.sidebar_pinned, "Pin Session Manager")
                    .changed()
                {
                    self.sidebar_open = false;
                    self.save_settings();
                }
                ui.separator();
                let mut step = 0.0;
                if ui.button("Larger Font").clicked() {
                    step = 1.0;
                }
                if ui.button("Smaller Font").clicked() {
                    step = -1.0;
                }
                if step != 0.0 {
                    self.settings.font_size = (self.settings.font_size + step).clamp(8.0, 32.0);
                    self.save_settings();
                }
            });
            ui.menu_button("Options", |ui| {
                if ui.button("Font and Colors…").clicked() {
                    actions.push(Action::Appearance);
                }
                if ui.button("SSH Options…").clicked() {
                    actions.push(Action::SshOptions);
                }
                if ui.button("Master Password…").clicked() {
                    actions.push(Action::MasterPassword);
                }
                ui.separator();
                if ui.button("KeePass Database…").clicked() {
                    actions.push(Action::KeePassSettings);
                }
                let unlocked = self.keepass.is_some();
                if ui
                    .add_enabled(unlocked, egui::Button::new("Lock KeePass"))
                    .clicked()
                {
                    actions.push(Action::LockKeePass);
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
        // Flat icon buttons; the tooltip names the command.
        fn tool(ui: &mut egui::Ui, icon: &str, tip: &str, enabled: bool) -> bool {
            let text = egui::RichText::new(icon).size(16.0);
            let button = egui::Button::new(text)
                .frame(false)
                .min_size(egui::vec2(26.0, 24.0));
            ui.add_enabled(enabled, button).on_hover_text(tip).clicked()
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let selected: Vec<Session> = self
                .selected
                .iter()
                .filter_map(|&i| self.store.sessions.get(i).cloned())
                .collect();
            let tab = self.tabs.get(self.active);
            // Only for a dropped session, so a live one is not killed by accident.
            let dropped = tab.is_some_and(Tab::is_dropped);
            let alive = tab.is_some_and(|t| !t.is_dropped());
            // The active tab wins over the selection in the tree.
            let target = tab
                .map(|t| t.session.clone())
                .or_else(|| selected.first().cloned());

            if tool(ui, "⚡", "Quick Connect…", true) {
                actions.push(Action::QuickConnect);
            }
            if tool(ui, "▶", "Connect selected session", !selected.is_empty()) {
                actions.push(Action::Connect(selected.clone()));
            }
            if tool(ui, "⟳", "Reconnect", dropped) {
                actions.push(Action::Reconnect);
            }
            if tool(ui, "⏹", "Disconnect", alive) {
                actions.push(Action::Disconnect);
            }
            ui.separator();
            if tool(ui, "📁", "Open SFTP", target.is_some())
                && let Some(session) = target
            {
                actions.push(Action::Files(session));
            }
            if tool(ui, "🔧", "SSH Options", true) {
                actions.push(Action::SshOptions);
            }
            if tool(ui, "⚙", "Font and Colors", true) {
                actions.push(Action::Appearance);
            }
            ui.add_space(8.0);
            let host = ui.add(
                egui::TextEdit::singleline(&mut self.quick_host)
                    .hint_text("Enter host: [user@]host[:port]")
                    .desired_width(240.0),
            );
            if host.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let text = std::mem::take(&mut self.quick_host);
                match ssh::parse_target(&text).filter(|s| ssh::args(s).is_ok()) {
                    Some(session) => actions.push(Action::Connect(vec![session])),
                    None if text.trim().is_empty() => {}
                    None => self.dialog = Some(Dialog::Message(format!("Invalid host: {text}"))),
                }
            }
        });
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::ScrollArea::horizontal()
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 1.0;
                    let visuals = ui.visuals().clone();
                    for (i, tab) in self.tabs.iter().enumerate() {
                        let current = i == self.active;
                        // The current tab shares the colour of the terminal's
                        // frame; the others sink into the bar.
                        let fill = if current {
                            visuals.panel_fill
                        } else {
                            visuals.faint_bg_color
                        };
                        let frame = egui::Frame::new()
                            .fill(fill)
                            .corner_radius(egui::CornerRadius {
                                nw: 3,
                                ne: 3,
                                sw: 0,
                                se: 0,
                            })
                            .inner_margin(egui::Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let (dot, _) =
                                    ui.allocate_exact_size(egui::vec2(8.0, 16.0), Sense::hover());
                                ui.painter()
                                    .circle_filled(dot.center(), 3.5, tab.status().0);
                                let mut text = egui::RichText::new(tab.title());
                                if current {
                                    text = text.strong();
                                }
                                let title = ui.add(
                                    egui::Label::new(text)
                                        .selectable(false)
                                        .sense(Sense::click()),
                                );
                                let close = ui.add(
                                    egui::Button::new(egui::RichText::new("×").size(14.0))
                                        .frame(false)
                                        .small(),
                                );
                                (title, close)
                            });
                        let (title, close) = frame.inner;
                        if current {
                            let rect = frame.response.rect;
                            ui.painter().hline(
                                rect.x_range(),
                                rect.top() + 1.0,
                                egui::Stroke::new(2.0, visuals.selection.bg_fill),
                            );
                        }
                        if title.clicked() || frame.response.interact(Sense::click()).clicked() {
                            self.active = i;
                            self.focus_terminal = true;
                        }
                        if title.middle_clicked() || close.clicked() {
                            actions.push(Action::CloseTab(tab.id));
                        }
                    }
                    if ui
                        .add(egui::Button::new("+").frame(false))
                        .on_hover_text("Quick Connect")
                        .clicked()
                    {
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
            ui.label(tab.status().1);
            ui.separator();
            let s = &tab.session;
            let at = if s.user.is_empty() { "" } else { "@" };
            ui.label(format!("{}{at}{}:{}", s.user, s.host, s.port));
            if s.legacy_algorithms || self.settings.legacy_ssh {
                ui.separator();
                ui.label("legacy algorithms");
            }
            if let Content::Shell {
                terminal: Ok(t), ..
            } = &tab.content
            {
                let size = t.size();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("xterm-256color");
                    ui.separator();
                    ui.label(format!("{} Rows, {} Cols", size.rows, size.cols));
                });
            }
        });
    }

    /// The title bar of the Session Manager with its pin and close buttons.
    fn manager_title(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong("Session Manager");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new("×").frame(false).small())
                    .on_hover_text("Hide (View > Session Manager)")
                    .clicked()
                {
                    self.show_manager = false;
                    self.sidebar_open = false;
                }
                let pinned = self.settings.sidebar_pinned;
                let (icon, tip) = if pinned {
                    ("📌", "Unpin: hide at the left edge")
                } else {
                    ("📍", "Pin: keep it open")
                };
                if ui
                    .add(egui::Button::new(icon).frame(false).small())
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.settings.sidebar_pinned = !pinned;
                    self.sidebar_open = false;
                    self.save_settings();
                }
            });
        });
        ui.separator();
    }

    /// The thin strip that stands for an unpinned Session Manager.
    fn rail(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let response = ui.interact(rect, ui.scope_id().with("rail"), Sense::click());
        let visuals = ui.visuals();
        let color = if response.hovered() || self.sidebar_open {
            visuals.strong_text_color()
        } else {
            visuals.text_color()
        };
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, 0.0, visuals.widgets.hovered.weak_bg_fill);
        }
        let galley = ui.painter().layout_no_wrap(
            "Session Manager".into(),
            egui::FontId::proportional(13.0),
            color,
        );
        // Text reads from the bottom up.
        let pos = egui::pos2(
            rect.center().x - galley.size().y / 2.0,
            rect.top() + 12.0 + galley.size().x,
        );
        ui.painter().add(
            egui::epaint::TextShape::new(pos, galley, color)
                .with_angle(-std::f32::consts::FRAC_PI_2),
        );
        if response.on_hover_text("Show the Session Manager").clicked() {
            self.sidebar_open = !self.sidebar_open;
        }
    }

    fn central(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let blocked = self.dialog.is_some();
        let grab = !blocked && std::mem::take(&mut self.focus_terminal);
        let scheme = theme::find(&self.settings.scheme);
        let font_size = self.settings.font_size;
        // Everything except a terminal sits on the ordinary panel colour.
        let shell = matches!(
            self.tabs.get(self.active).map(|t| &t.content),
            Some(Content::Shell {
                terminal: Ok(_),
                ..
            })
        );
        if !shell {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            ui.centered_and_justified(|ui| {
                ui.weak("Double-click a session, or use Quick Connect.");
            });
            return;
        };
        let id = tab.id;
        match &mut tab.content {
            Content::Shell {
                terminal: Ok(terminal),
                view: state,
                ..
            } => {
                // Separate widget ids keep keyboard focus per tab.
                let output = ui
                    .push_id(id, |ui| {
                        view::show(ui, terminal, state, font_size, scheme, grab, blocked)
                    })
                    .inner;
                if let Some(text) = output.confirm_paste {
                    self.dialog = Some(Dialog::Paste { tab: id, text });
                }
            }
            Content::Shell {
                terminal: Err(error),
                ..
            } => {
                ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                ui.label("tabterm uses the system OpenSSH client (`ssh`).");
            }
            Content::Files(files) => {
                let event = ui.push_id(id, |ui| files.show(ui, !blocked)).inner;
                if let Some(ViewEvent::Terminal) = event {
                    actions.push(Action::Connect(vec![tab.session.clone()]));
                }
            }
        }
    }

    fn unlock_screen(&mut self, ui: &mut egui::Ui) {
        let Some(locked) = &mut self.locked else {
            return;
        };
        let mut unlocked = None;
        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() / 3.0);
                ui.heading("tabterm is locked");
                ui.label("Enter the master password.");
                let field = ui.add(
                    egui::TextEdit::singleline(&mut *locked.password)
                        .password(true)
                        .desired_width(260.0),
                );
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if ui.memory(|m| m.focused().is_none()) && !enter {
                    field.request_focus();
                }
                if !locked.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &locked.error);
                }
                if ui.button("Unlock").clicked() || enter {
                    match Store::unlock(&locked.envelope, &locked.password) {
                        Ok(result) => unlocked = Some(result),
                        Err(e) => {
                            locked.error = format!("{e}");
                            locked.password = Zeroizing::default();
                        }
                    }
                }
            });
        });
        if let Some((store, vault)) = unlocked {
            self.store = store;
            self.vault = Some(vault);
            self.locked = None;
            ui.ctx().request_repaint();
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
        if self.locked.is_some() {
            self.unlock_screen(ui);
            return;
        }
        let mut actions = Vec::new();

        // Background tabs must keep receiving transfer results.
        for tab in &mut self.tabs {
            if let Content::Files(files) = &mut tab.content {
                files.poll();
            }
        }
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
        });
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.add_space(1.0);
            self.toolbar(ui, &mut actions);
            ui.add_space(1.0);
        });
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if self.show_manager && self.settings.sidebar_pinned {
            egui::Panel::left("sessions")
                .resizable(true)
                .default_size(240.0)
                .size_range(160.0..=480.0)
                .show(ui, |ui| {
                    self.manager_title(ui);
                    self.manager(ui, &mut actions);
                });
        } else if self.show_manager {
            egui::Panel::left("rail")
                .exact_size(22.0)
                .resizable(false)
                .show(ui, |ui| self.rail(ui));
        }
        if !self.tabs.is_empty() {
            egui::Panel::top("tabs")
                .frame(
                    egui::Frame::new()
                        .fill(ui.visuals().extreme_bg_color)
                        .inner_margin(egui::Margin {
                            left: 4,
                            right: 4,
                            top: 3,
                            bottom: 0,
                        }),
                )
                .show(ui, |ui| self.tab_bar(ui, &mut actions));
        }
        let central = egui::CentralPanel::no_frame()
            .show(ui, |ui| self.central(ui, &mut actions))
            .response
            .rect;

        // An unpinned Session Manager slides over the terminal.
        if self.show_manager && !self.settings.sidebar_pinned && self.sidebar_open {
            let area = egui::Area::new(self.overlay_id)
                .order(egui::Order::Foreground)
                .fixed_pos(central.left_top())
                .show(&ctx, |ui| {
                    egui::Frame::new()
                        .fill(ui.visuals().panel_fill)
                        .stroke(ui.visuals().window_stroke)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_width(250.0);
                            ui.set_height(central.height() - 14.0);
                            self.manager_title(ui);
                            self.manager(ui, &mut actions);
                        });
                });
            // A click outside, or Escape, folds it away again.
            let outside = ctx.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| !area.response.rect.contains(p))
            });
            let rail_click = ctx.input(|i| {
                i.pointer
                    .interact_pos()
                    .is_some_and(|p| p.x < central.left())
            });
            if self.dialog.is_none()
                && ((outside && !rail_click) || ctx.input(|i| i.key_pressed(Key::Escape)))
            {
                self.sidebar_open = false;
            }
            if actions
                .iter()
                .any(|a| matches!(a, Action::Connect(_) | Action::Files(_)))
            {
                self.sidebar_open = false;
            }
        }

        for action in actions {
            self.run(action, &ctx);
        }
        self.dialogs(&ctx);
    }
}
