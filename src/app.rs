//! Main window: state, menu, toolbar, tabs and the unlock screen.

use std::collections::BTreeSet;
use std::path::PathBuf;

use eframe::egui::{self, Color32, Key, Modifiers, Sense, ViewportCommand};
use zeroize::Zeroizing;

use crate::config::{Loaded, Session, Store, TabStyle};
use crate::dialogs::Dialog;
use crate::fonts::SystemFonts;
use crate::keybind;
use crate::keystore::KeePass;
use crate::offer::Offer;
use crate::options::{OptionsState, Page};
use crate::panes::{Dir, Pane, Panes};
use crate::sessionlog::LogConfig;
use crate::settings::{Gateway, Settings, Side};
use crate::sftp_view::{SftpView, ViewEvent};
use crate::tabgroups::{Before, GroupCmd, Slot, TabGroup};
use crate::terminal::Terminal;
use crate::theme;
use crate::update::Release;
use crate::vault::{Envelope, Vault};
use crate::view::{self, ViewState};
use crate::{proxy, putty, ssh};

pub enum Content {
    Shell {
        terminal: Result<Terminal, String>,
        view: ViewState,
        /// The saved password, while `ssh` may still ask for it.
        _offer: Option<Offer>,
    },
    Files(Box<SftpView>),
    /// A shell that was split into several panes.
    Split(Box<Panes>),
}

impl Content {
    /// The terminal that takes the keyboard.
    pub fn terminal(&self) -> Option<&Terminal> {
        match self {
            Content::Shell { terminal, .. } => terminal.as_ref().ok(),
            Content::Split(p) => p.focused().and_then(|p| p.terminal.as_ref().ok()),
            Content::Files(_) => None,
        }
    }
}

fn terminal_status(terminal: &Result<Terminal, String>) -> (Color32, String) {
    match terminal {
        Ok(t) => match t.exit_code() {
            // `ssh` is running; it may still be asking for a password.
            None => (GREEN, "Running".into()),
            Some(0) => (Color32::GRAY, "Disconnected".into()),
            Some(code) => (RED, format!("Disconnected (exit code {code})")),
        },
        Err(_) => (RED, "Failed".into()),
    }
}

pub struct Tab {
    pub id: u64,
    pub session: Session,
    pub content: Content,
    /// Tells apart tabs of the same session: 1, 2, 3, ...
    pub number: u32,
    /// A name the user gave the tab.
    pub custom: Option<String>,
    /// Automatic reconnects done since the connection last held.
    pub retries: u32,
    /// When the next automatic reconnect is due.
    pub retry_at: Option<std::time::Instant>,
    /// The tab group it belongs to.
    pub group: Option<u64>,
}

/// The name a tab has before it is numbered.
fn tab_title(session: &Session, content: &Content) -> String {
    match content {
        Content::Shell { .. } | Content::Split(_) => session.name.clone(),
        Content::Files(_) => format!("SFTP: {}", session.name),
    }
}

/// What a tab is connected to, for its tooltip.
fn session_detail(s: &Session) -> String {
    if s.is_local() {
        "Local terminal".into()
    } else if s.is_serial() {
        format!("{} {} baud", s.serial_port, s.baud)
    } else if s.user.is_empty() {
        format!("{}:{}", s.host, s.port)
    } else {
        format!("{}@{}:{}", s.user, s.host, s.port)
    }
}

/// Cuts a long name for the tab; the tooltip has all of it.
fn shorten(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut cut: String = text.chars().take(max - 1).collect();
        cut.push('…');
        cut
    }
}

const GREEN: Color32 = Color32::from_rgb(0x3f, 0xb9, 0x50);
const RED: Color32 = Color32::from_rgb(0xe0, 0x4b, 0x4b);

/// The program of a local terminal when none is set.
fn default_shell() -> String {
    if cfg!(windows) {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into())
    }
}

/// A session that is not saved: a terminal on this computer.
fn local_session() -> Session {
    Session {
        name: "Local".into(),
        protocol: "local".into(),
        ..Default::default()
    }
}

impl Tab {
    /// Closing it would interrupt something.
    pub fn is_running(&self) -> bool {
        match &self.content {
            Content::Shell { terminal, .. } => terminal.as_ref().is_ok_and(Terminal::is_running),
            Content::Split(p) => p.any_running(),
            Content::Files(files) => files.is_transferring(),
        }
    }

    /// Closing it would interrupt something the user started. A local shell
    /// waiting at its prompt does not count.
    pub fn needs_confirm(&self) -> bool {
        match &self.content {
            Content::Shell {
                terminal: Ok(t), ..
            } if self.session.is_local() => t.is_running() && t.has_child_process(),
            _ => self.is_running(),
        }
    }

    fn is_dropped(&self) -> bool {
        match &self.content {
            Content::Shell { .. } => !self.is_running(),
            Content::Split(_) => !self.is_running(),
            Content::Files(files) => !files.is_alive(),
        }
    }

    fn title(&self) -> String {
        self.custom
            .clone()
            .unwrap_or_else(|| tab_title(&self.session, &self.content))
    }

    fn status(&self) -> (Color32, String) {
        if let Some(at) = self.retry_at {
            let secs = at
                .saturating_duration_since(std::time::Instant::now())
                .as_secs()
                + 1;
            return (
                Color32::from_rgb(230, 170, 40),
                format!(
                    "Connection lost, trying again in {secs} s ({}/{AUTO_TRIES})",
                    self.retries + 1
                ),
            );
        }
        match &self.content {
            Content::Shell { terminal, .. } => terminal_status(terminal),
            Content::Split(p) => p
                .focused()
                .map_or((RED, "Failed".into()), |p| terminal_status(&p.terminal)),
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

/// Turns `\0 \e \r \n \b \t \\ \xNN` of a setting into bytes.
pub fn unescape(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next() {
            Some('0') => out.push(0),
            Some('e') => out.push(0x1b),
            Some('r') => out.push(b'\r'),
            Some('n') => out.push(b'\n'),
            Some('b') => out.push(8),
            Some('t') => out.push(b'\t'),
            Some('\\') => out.push(b'\\'),
            Some('x') => {
                let hex: String = (0..2)
                    .filter_map(|_| chars.next_if(char::is_ascii_hexdigit))
                    .collect();
                if let Ok(b) = u8::from_str_radix(&hex, 16) {
                    out.push(b);
                }
            }
            Some(other) => {
                out.push(b'\\');
                let mut buf = [0u8; 4];
                out.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
            }
            None => out.push(b'\\'),
        }
    }
    out
}

/// How often a lost connection is tried again, and how long to wait between.
const AUTO_TRIES: u32 = 5;
const AUTO_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
/// A connection that held this long was really lost, not refused.
const AUTO_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(20);

/// Commands for the panes of the active tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaneCmd {
    /// `true`: side by side; `false`: one above the other.
    Split(bool),
    Go(Dir),
    Next,
    Close,
    Zoom,
}

#[derive(Default)]
pub struct ScreenLock {
    password: Zeroizing<String>,
    error: String,
}

/// A padlock button; drawn, because no font is sure to have one.
fn lock_button(ui: &mut egui::Ui, size: f32, color: Color32, tip: &str, enabled: bool) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size + 6.0, size + 6.0), Sense::click());
    let response = response.on_hover_text(crate::lang::tr(tip));
    let color = if enabled {
        color
    } else {
        color.gamma_multiply(0.4)
    };
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let c = rect.center();
    let u = size / 20.0;
    let body =
        egui::Rect::from_center_size(c + egui::vec2(0.0, 3.0 * u), egui::vec2(12.0 * u, 9.0 * u));
    let stroke = egui::Stroke::new(1.8 * u.max(0.8), color);
    // The shackle: two posts and an arch.
    let (left, right, top) = (
        body.left() + 2.5 * u,
        body.right() - 2.5 * u,
        body.top() - 5.0 * u,
    );
    let mid = (left + right) / 2.0;
    let radius = (right - left) / 2.0;
    let mut points = vec![egui::pos2(left, body.top()), egui::pos2(left, top + radius)];
    for step in 0..=12 {
        let a = std::f32::consts::PI * (1.0 + step as f32 / 12.0);
        points.push(egui::pos2(
            mid + radius * a.cos(),
            top + radius + radius * a.sin(),
        ));
    }
    points.push(egui::pos2(right, body.top()));
    painter.add(egui::Shape::line(points, stroke));
    painter.rect_filled(body, 2.0, color);
    painter.circle_filled(body.center(), 1.4 * u, ui.visuals().panel_fill);
    response.clicked()
}

#[allow(clippy::large_enum_variant)]
pub enum Action {
    /// Hide everything behind the master password.
    Lock,
    Pane(PaneCmd),
    Connect(Vec<Session>),
    Files(Session),
    /// Serve the files of the active SFTP tab through sudo (or not), then
    /// send the request that was refused.
    SftpSudo(
        Option<zeroize::Zeroizing<String>>,
        Option<crate::transfer::Request>,
    ),
    New(String),
    Edit(usize),
    Duplicate(usize),
    Delete(Vec<usize>),
    /// Sessions to move into the folder `String` (`""` is the root).
    Move(Vec<usize>, String),
    /// New folder under a parent, optionally taking sessions with it.
    NewFolder(String, Vec<usize>),
    EditFolder(String),
    /// One KeePass login for all sessions of a group.
    GroupLogin(String),
    GroupGateway(String),
    DeleteFolder(String),
    QuickConnect,
    Import,
    LocalTerminal,
    ImportSshConfig,
    Snippet(usize),
    CloseTab(u64),
    CloseTabs(Vec<u64>),
    Reconnect,
    /// Asks for a new name for a tab.
    Rename(u64),
    /// Opens the properties of the session of a tab.
    SessionSettings(u64),
    /// Shows what the active tab printed while connecting.
    ShowLog(u64),
    /// Asks for the colours of a tab, a session or a group.
    SetColor(ColorTarget),
    /// Makes, changes or drops a tab group, or moves a tab.
    TabGroup(GroupCmd),
    /// Moves the tab bar to a side of the window.
    TabBar(Side),
    /// Puts the Session Manager on the right (or the left) side.
    ManagerRight(bool),
    Disconnect,
    Options(Page),
    LockKeePass,
    About,
    Quit,
}

/// What is carried while a tab is dragged: its id.
struct DraggedTab(u64);

/// The ready colours as a row of dots, then a picker and a `#rrggbb` field
/// for any other colour; gives the colour that was chosen.
pub fn color_dots(ui: &mut egui::Ui, current: Color32) -> Option<Color32> {
    let mut chosen = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (name, color) in crate::icons::COLORS {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
            ui.painter().circle_filled(rect.center(), 6.5, *color);
            if *color == current || response.hovered() {
                ui.painter().circle_stroke(
                    rect.center(),
                    7.5,
                    egui::Stroke::new(1.5, ui.visuals().text_color()),
                );
            }
            if response.on_hover_text(crate::lang::tr(name)).clicked() {
                chosen = Some(*color);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label(crate::lang::tr("Custom"));
        let mut picked = current;
        if egui::color_picker::color_edit_button_srgba(
            ui,
            &mut picked,
            egui::color_picker::Alpha::Opaque,
        )
        .changed()
        {
            chosen = Some(picked);
        }
        // The text being typed is kept until it reads as a colour.
        let id = ui.make_persistent_id("custom hex");
        let shown = crate::tabcolor::hex(current);
        let mut text = ui
            .data(|d| d.get_temp::<(String, String)>(id))
            .filter(|(from, _)| *from == shown)
            .map_or_else(|| shown.clone(), |(_, text)| text);
        let edit = ui.add(
            egui::TextEdit::singleline(&mut text)
                .desired_width(70.0)
                .char_limit(7)
                .hint_text("#rrggbb"),
        );
        if edit.changed() {
            let typed = if text.starts_with('#') {
                text.clone()
            } else {
                format!("#{text}")
            };
            if let Some(color) = crate::tabcolor::parse(&typed) {
                chosen = Some(color);
            }
        }
        ui.data_mut(|d| d.insert_temp(id, (shown, text)));
    });
    chosen
}

/// An entry of the tab bar.
enum TabItem {
    Tab(usize),
    /// The label of a tab group: its id and how many tabs it has.
    Group(u64, usize),
}

/// What a "Set Color" dialog changes.
#[derive(Clone, Debug)]
pub enum ColorTarget {
    /// The session of an open tab (saved into it when it is a saved session).
    Tab(u64),
    Session(usize),
    Group(String),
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
    /// The master password, kept while the program runs so that it can also
    /// open the KeePass database.
    pub master: Option<Zeroizing<String>>,
    master_tried: bool,
    locked: Option<Locked>,
    /// Set while the screen is locked (see `lock_screen`).
    pub screen_lock: Option<ScreenLock>,
    last_input: std::time::Instant,
    /// The password database, while unlocked.
    pub keepass: Option<KeePass>,
    /// Saving is disabled if the file exists but could not be read.
    read_only: bool,
    pub settings: Settings,
    pub settings_path: PathBuf,
    pub plugins: Vec<crate::plugin::Plugin>,
    pub plugin_problems: Vec<String>,
    /// The login script for the tab that is about to be opened.
    pub pending_script: Option<crate::script::LoginScript>,
    /// Values typed for login scripts earlier in this run (no secrets).
    pub script_last: std::collections::HashMap<String, String>,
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
    /// The "Enter host" box of the toolbar.
    quick_host: String,
    pub dialog: Option<Dialog>,
    /// A running check for a newer version.
    update_rx: Option<std::sync::mpsc::Receiver<Result<Option<Release>, String>>>,
    update_last: std::time::Instant,
    update_note: String,
    pub update_available: Option<Release>,
    update_hidden: bool,
    /// Highlighted suggestion under "Enter host".
    quick_sel: Option<usize>,
    quick_rect: Option<egui::Rect>,
    host_id: egui::Id,
    suggest_id: egui::Id,
    pub focus_terminal: bool,
    /// Set after the pane prefix key (like Ctrl+B of tmux): the next key is a command.
    pub prefix_until: Option<std::time::Instant>,
    pub quit_confirmed: bool,
    /// The icon in the Windows tray.
    tray: Option<crate::tray::Tray>,
    /// "Quit" of the tray menu was chosen: the window really closes.
    quit_from_tray: bool,
    /// The groups of tabs, in no particular order (the tabs give it).
    pub tab_groups: Vec<TabGroup>,
    /// The group whose tabs are being picked with the mouse.
    picking: Option<u64>,
    next_group: u64,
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
            master: None,
            master_tried: false,
            locked: None,
            screen_lock: None,
            last_input: std::time::Instant::now(),
            keepass: None,
            read_only: false,
            settings: Settings::load(&settings_path),
            settings_path,
            plugins: Vec::new(),
            plugin_problems: Vec::new(),
            pending_script: None,
            script_last: std::collections::HashMap::new(),
            fonts: None,
            tabs: Vec::new(),
            active: 0,
            next_id: 0,
            selected: BTreeSet::new(),
            anchor: None,
            order: Vec::new(),
            filter: String::new(),
            show_manager: true,
            quick_host: String::new(),
            dialog: None,
            update_rx: None,
            update_last: std::time::Instant::now(),
            update_note: String::new(),
            update_available: None,
            update_hidden: false,
            quick_sel: None,
            quick_rect: None,
            host_id: egui::Id::unique("enter host"),
            suggest_id: egui::Id::unique("host suggestions"),
            focus_terminal: false,
            prefix_until: None,
            quit_confirmed: false,
            tray: None,
            quit_from_tray: false,
            tab_groups: Vec::new(),
            picking: None,
            next_group: 0,
            path,
        };
        app.reload_plugins();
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
        if app.settings.check_updates {
            app.start_update_check(&cc.egui_ctx);
        }
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let _ = theme::load_custom(&theme::dir_of(&app.path));
        let _ = crate::lang::select(&app.settings.language, &crate::lang::dir_of(&app.path));
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(win) = handle.as_raw()
                && let Some((rgba, size)) = crate::tray::icon_rgba()
            {
                app.tray = crate::tray::start(&cc.egui_ctx, win.hwnd.get(), rgba, size);
            }
        }
        app.apply_theme(&cc.egui_ctx);
        app.apply_font(&cc.egui_ctx);
        // The list of installed fonts is only needed in the options.
        app.fonts = None;
        app
    }

    pub fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_theme(if self.settings.dark_interface {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::Light
        });
        let size = self.settings.ui_font_size.clamp(8.0, 32.0);
        ctx.all_styles_mut(|style| {
            let dark = style.visuals.dark_mode;
            theme::style_interface(style, dark, size);
        });
    }

    /// The fonts the user imported.
    pub fn fonts_dir(&self) -> std::path::PathBuf {
        self.path.with_file_name("fonts")
    }

    pub fn apply_font(&mut self, ctx: &egui::Context) {
        let own = self.fonts_dir();
        self.fonts
            .get_or_insert_with(|| SystemFonts::load(&own))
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

    /// Opens the database quietly after the master password was entered: with
    /// the database password kept in the encrypted file, else with the master
    /// password itself.
    fn open_keepass_with_master(&mut self) {
        if self.keepass.is_some()
            || self.master_tried
            || !self.settings.master_opens_keepass
            || self.settings.keepass_database.is_empty()
        {
            return;
        }
        let Some(master) = &self.master else {
            return;
        };
        self.master_tried = true;
        let path = std::path::Path::new(&self.settings.keepass_database);
        if !path.is_file() {
            return;
        }
        let key_file = &self.settings.keepass_key_file;
        let remembered = Zeroizing::new(self.store.keepass_password.clone());
        let opened = (!remembered.is_empty())
            .then(|| KeePass::open(path, &remembered, key_file).ok())
            .flatten()
            .or_else(|| KeePass::open(path, master, key_file).ok());
        if let Some(keepass) = opened {
            self.keepass = Some(keepass);
        }
    }

    /// Keeps the database password in the encrypted sessions file (or forgets
    /// it). Only possible with a master password.
    pub fn remember_keepass_password(&mut self, on: bool) {
        let password = match (&self.keepass, on, self.vault.is_some()) {
            (Some(keepass), true, true) => keepass.database_password().to_string(),
            _ => String::new(),
        };
        if self.store.keepass_password != password {
            self.store.keepass_password = password;
            self.save();
        }
    }

    /// After a manual unlock: a remembered password follows a changed one.
    pub fn keepass_unlocked(&mut self) {
        crate::audit::log("keepass unlocked", "");
        if self.settings.master_opens_keepass && self.vault.is_some() {
            self.remember_keepass_password(true);
        }
    }

    pub fn update_busy(&self) -> bool {
        self.update_rx.is_some()
    }

    /// What the last check found, for the options page.
    pub fn update_status(&self) -> String {
        match &self.update_available {
            Some(r) => format!("Version {} is available.", r.version),
            None => self.update_note.clone(),
        }
    }

    /// Sends the anti-idle character to the tabs that ask for it.
    fn anti_idle(&mut self, ctx: &egui::Context) {
        let wait = std::time::Duration::from_secs(u64::from(self.settings.anti_idle_secs.max(5)));
        let bytes = unescape(&self.settings.anti_idle_text);
        let mut any = false;
        for tab in &self.tabs {
            if !tab.session.anti_idle {
                continue;
            }
            let Content::Shell {
                terminal: Ok(t), ..
            } = &tab.content
            else {
                continue;
            };
            if t.is_running() {
                any = true;
                if t.quiet_for() >= wait && !bytes.is_empty() {
                    t.send(bytes.clone());
                }
            }
        }
        if any {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    /// Connects a tab again when its ssh was cut off (exit code 255).
    fn auto_reconnect(&mut self, ctx: &egui::Context) {
        if !self.settings.auto_reconnect {
            return;
        }
        let now = std::time::Instant::now();
        let mut due = None;
        let mut waiting = false;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let Content::Shell {
                terminal: Ok(t), ..
            } = &tab.content
            else {
                tab.retry_at = None;
                continue;
            };
            if !tab.session.is_ssh() {
                continue;
            }
            let ended = t.ended_by_server();
            match t.exit_code() {
                None if ended => match tab.retry_at {
                    None if tab.retries < AUTO_TRIES => {
                        tab.retry_at = Some(now + AUTO_WAIT);
                        waiting = true;
                    }
                    Some(at) if at <= now => due = due.or(Some(i)),
                    Some(_) => waiting = true,
                    None => {}
                },
                None => {
                    if t.age() > std::time::Duration::from_secs(60) {
                        tab.retries = 0;
                    }
                    tab.retry_at = None;
                }
                Some(255) => match tab.retry_at {
                    None if tab.retries < AUTO_TRIES
                        && (t.age() >= AUTO_MIN_AGE || tab.retries > 0) =>
                    {
                        tab.retry_at = Some(now + AUTO_WAIT);
                        waiting = true;
                    }
                    Some(at) if at <= now => due = due.or(Some(i)),
                    Some(_) => waiting = true,
                    None => {}
                },
                Some(_) => tab.retry_at = None,
            }
        }
        if waiting {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
        let Some(i) = due else {
            return;
        };
        let locked = self.needs_unlock(std::iter::once(&self.tabs[i].session));
        if self.dialog.is_some() || locked {
            // Nobody can answer a question now: ask again a little later.
            self.tabs[i].retry_at = Some(now + AUTO_WAIT);
            return;
        }
        self.tabs[i].retries += 1;
        self.tabs[i].retry_at = None;
        let before = self.active;
        self.active = i;
        self.run_now(Action::Reconnect, ctx);
        self.active = before.min(self.tabs.len().saturating_sub(1));
    }

    pub fn start_update_check(&mut self, ctx: &egui::Context) {
        if self.update_rx.is_none() {
            self.update_rx = Some(crate::update::check(ctx.clone()));
            self.update_last = std::time::Instant::now();
            self.update_note.clear();
        }
    }

    fn poll_update(&mut self) {
        let Some(rx) = &self.update_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(result) => {
                self.update_rx = None;
                match result {
                    Ok(Some(release)) => {
                        self.update_hidden = false;
                        self.update_available = Some(release);
                    }
                    Ok(None) => {
                        self.update_note = format!(
                            "tabterm {} is the latest version.",
                            env!("CARGO_PKG_VERSION")
                        );
                    }
                    // A silent check shows nothing on screen, but Options →
                    // Updates tells why it failed.
                    Err(e) => self.update_note = format!("The check failed. {e}"),
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.update_rx = None,
        }
    }

    /// A strip under the toolbar when a new version exists.
    fn update_banner(&mut self, ui: &mut egui::Ui) {
        let Some(release) = self.update_available.clone() else {
            return;
        };
        if self.update_hidden {
            return;
        }
        let accent = ui.visuals().selection.bg_fill;
        egui::Panel::top("update")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill.lerp_to_gamma(accent, 0.18))
                    .inner_margin(egui::Margin::symmetric(10, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "A new version of tabterm is available: {} (you have {}).",
                        release.version,
                        env!("CARGO_PKG_VERSION")
                    ));
                    if ui.link("Open download page").clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(release.url));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(egui::Button::new("×").frame(false)).clicked() {
                            self.update_hidden = true;
                        }
                    });
                });
            });
    }

    pub fn lock_keepass(&mut self) {
        crate::audit::log("keepass locked", "");
        self.keepass = None;
        // Locked on purpose: do not open it again by itself.
        self.master_tried = true;
    }

    /// Takes the new master password (or none) for later use.
    pub fn set_master(&mut self, password: Option<&str>) {
        crate::audit::log(
            "master password",
            if password.is_some() { "set" } else { "removed" },
        );
        self.master = password.map(|p| Zeroizing::new(p.to_string()));
        if password.is_none() {
            self.store.keepass_password.clear();
        }
        self.master_tried = false;
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    /// The saved passwords of a session (and of its proxy), ready for the
    /// helpers of `ssh` to collect.
    fn offer(&mut self, session: &Session) -> Option<Offer> {
        let proxy = proxy::find(&self.settings.proxies, session).ok().flatten();
        let proxy_entry = proxy
            .filter(|p| !p.user.is_empty())
            .map(|p| p.keepass_entry.clone())
            .unwrap_or_default();
        if session.keepass_entry.is_empty() && proxy_entry.is_empty() {
            return None;
        }
        let keepass = self.keepass.as_mut()?;
        // Pick up a password changed in KeePassXC; else use what we have.
        let _ = keepass.refresh();
        let otp = if session.totp && !session.keepass_entry.is_empty() {
            keepass.otp(&session.keepass_entry)
        } else {
            None
        };
        let mut get = |id: &str, what: &str| -> Option<Zeroizing<String>> {
            if id.is_empty() {
                return None;
            }
            let found = keepass.password(id);
            if found.is_none() {
                self.dialog = Some(Dialog::Message(format!(
                    "The KeePass entry of {what} no longer exists. Choose another one."
                )));
            }
            found
        };
        let password = get(&session.keepass_entry, &format!("\"{}\"", session.name));
        let proxy_password = get(&proxy_entry, "the proxy");
        Offer::new(session, password, proxy_password, otp).ok()
    }

    fn needs_unlock<'a>(&self, mut sessions: impl Iterator<Item = &'a Session>) -> bool {
        self.keepass.is_none()
            && !self.settings.keepass_database.is_empty()
            && sessions.any(|s| {
                !s.keepass_entry.is_empty()
                    || (!s.script_entry.is_empty() && !s.login_script.is_empty())
                    || self.gateway_needs_keepass(s)
                    || proxy::find(&self.settings.proxies, s)
                        .ok()
                        .flatten()
                        .is_some_and(|p| !p.user.is_empty() && !p.keepass_entry.is_empty())
            })
    }

    /// A session that names a gateway that cannot be used (removed, or its
    /// plugin is missing or off). Says so, and the session must not connect
    /// directly instead.
    fn gateway_missing(&mut self, session: &Session) -> bool {
        if session.gateway.is_empty() || !session.is_ssh() || self.gateway_of(session).is_some() {
            return false;
        }
        self.dialog = Some(Dialog::Message(format!(
            "\"{}\" goes through the gateway \"{}\", which is not available: it was \
             removed, or its plugin is missing or switched off (Options > Plugins).",
            session.name, session.gateway
        )));
        true
    }

    /// Whether the gateway of a session has a login kept in KeePass.
    fn gateway_needs_keepass(&self, session: &Session) -> bool {
        !session.gateway.is_empty()
            && self
                .settings
                .gateways
                .iter()
                .any(|g| g.name == session.gateway && !g.keepass_entry.is_empty())
    }

    /// The gateway of an SSH session and its plugin, when both exist and the
    /// plugin is switched on.
    fn gateway_of(&self, session: &Session) -> Option<(Gateway, crate::plugin::Plugin)> {
        if !session.is_ssh() || session.gateway.is_empty() {
            return None;
        }
        let gateway = self
            .settings
            .gateways
            .iter()
            .find(|g| g.name == session.gateway)?;
        let plugin = self
            .plugins
            .iter()
            .find(|p| p.manifest.protocol == gateway.plugin && p.is_gateway())
            .filter(|p| self.settings.plugins_enabled.contains(&p.manifest.protocol))?;
        Some((gateway.clone(), plugin.clone()))
    }

    /// The session as it is reached: through its gateway, when it has one.
    fn routed(&self, session: &Session) -> Session {
        let Some((gateway, _)) = self.gateway_of(session) else {
            return session.clone();
        };
        let mut routed = session.clone();
        routed.host = gateway.host;
        routed.port = gateway.port;
        routed.user = gateway.user;
        routed.keepass_entry = gateway.keepass_entry;
        routed.identity_file.clear();
        routed.jump_host.clear();
        routed.login_script.clear();
        routed.gateway.clear();
        routed.totp = gateway.totp;
        routed
    }

    /// The session for the file window: the gateway has its own address.
    fn routed_files(&self, session: &Session) -> Session {
        let Some((gateway, _)) = self.gateway_of(session) else {
            return session.clone();
        };
        let user = self.effective(session).map_or(String::new(), |s| s.user);
        let mut routed = self.routed(session);
        if !gateway.sftp_host.trim().is_empty() {
            routed.host = gateway.sftp_host;
        }
        routed.port = gateway.sftp_port;
        if !gateway.sftp_entry.is_empty() {
            routed.keepass_entry = gateway.sftp_entry;
        }
        routed.user = if gateway.sftp_user.trim().is_empty() {
            user
        } else {
            gateway
                .sftp_user
                .replace("{user}", &user)
                .replace("{target}", &session.host)
        };
        routed
    }

    /// The session as `ssh` should see it, with the program wide options.
    fn effective(&self, session: &Session) -> Result<Session, String> {
        let mut session = session.clone();
        // A shared login: the user name comes from the KeePass entry.
        if session.user.trim().is_empty()
            && !session.keepass_entry.is_empty()
            && let Some(keepass) = &self.keepass
            && let Some(found) = keepass
                .entries()
                .into_iter()
                .find(|e| e.id == session.keepass_entry)
        {
            session.user = found.user;
        }
        if session.user.trim().is_empty() && !self.settings.default_user.trim().is_empty() {
            session.user = self.settings.default_user.trim().to_string();
        }
        session.legacy_algorithms |= self.settings.legacy_ssh;
        session.keepalive = self.settings.keepalive;
        let proxy = proxy::find(&self.settings.proxies, &session).map_err(|e| format!("{e:#}"))?;
        if let Some(proxy) = proxy {
            session.proxy_command = proxy::command(proxy).map_err(|e| format!("{e:#}"))?;
        }
        Ok(session)
    }

    fn pane_command(&mut self, cmd: PaneCmd, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if matches!(tab.content, Content::Files(_)) {
            return;
        }
        let (id, session) = (tab.id, tab.session.clone());
        match cmd {
            PaneCmd::Split(side_by_side) => {
                // The new pane starts the same session again, like a new tmux shell.
                let Content::Shell {
                    terminal,
                    view,
                    _offer,
                } = self.shell(&session, ctx)
                else {
                    return;
                };
                let pane = Pane {
                    id: 0,
                    terminal,
                    view,
                    offer: _offer,
                };
                let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
                    return;
                };
                if matches!(tab.content, Content::Shell { .. }) {
                    let old = std::mem::replace(
                        &mut tab.content,
                        Content::Shell {
                            terminal: Err(String::new()),
                            view: ViewState::default(),
                            _offer: None,
                        },
                    );
                    if let Content::Shell {
                        terminal,
                        view,
                        _offer,
                    } = old
                    {
                        tab.content = Content::Split(Box::new(Panes::new(Pane {
                            id: 0,
                            terminal,
                            view,
                            offer: _offer,
                        })));
                    }
                }
                if let Content::Split(panes) = &mut tab.content {
                    panes.split(side_by_side, pane);
                }
            }
            PaneCmd::Close => {
                let closed = match &mut self.tabs[self.active].content {
                    Content::Split(panes) => panes.close_focused(),
                    _ => false,
                };
                if !closed {
                    self.run_now(Action::CloseTab(id), ctx);
                }
            }
            PaneCmd::Go(dir) => {
                if let Content::Split(panes) = &mut self.tabs[self.active].content {
                    panes.go(dir);
                }
            }
            PaneCmd::Next => {
                if let Content::Split(panes) = &mut self.tabs[self.active].content {
                    panes.next();
                }
            }
            PaneCmd::Zoom => {
                if let Content::Split(panes) = &mut self.tabs[self.active].content
                    && panes.len() > 1
                {
                    panes.zoom = !panes.zoom;
                }
            }
        }
        self.focus_terminal = true;
    }

    pub fn reload_plugins(&mut self) {
        let (plugins, problems) = crate::plugin::load(&crate::plugin::dir_of(&self.path));
        self.plugins = plugins;
        self.plugin_problems = problems;
    }

    /// A tab for a serial line or a plugin: no `ssh` and no password offer.
    fn other_shell(&mut self, session: &Session, ctx: &egui::Context) -> Content {
        let scrollback = self.settings.scrollback.clamp(100, 100_000) as usize;
        let log = self.log_config(session);
        let terminal = if session.is_local() {
            let line = if session.command.trim().is_empty() {
                self.settings.local_shell.clone()
            } else {
                session.command.clone()
            };
            let mut words = line.split_whitespace().map(str::to_string);
            let program = words.next().unwrap_or_else(default_shell);
            let args: Vec<String> = words.collect();
            Terminal::spawn(&program, &args, &[], scrollback, log, ctx.clone())
        } else if session.is_serial() {
            crate::serial::SerialLine::from_session(session)
                .and_then(|line| Terminal::spawn_serial(&line, scrollback, log, ctx.clone()))
        } else {
            let plugin = self
                .plugins
                .iter()
                .find(|p| p.manifest.protocol == session.protocol)
                .filter(|p| self.settings.plugins_enabled.contains(&p.manifest.protocol));
            match plugin {
                Some(plugin) => {
                    crate::plugin::command_for(plugin, session).and_then(|(program, args)| {
                        Terminal::spawn(&program, &args, &[], scrollback, log, ctx.clone())
                    })
                }
                None => Err(anyhow::anyhow!(
                    "the plugin `{}` is not installed or not enabled (Options > Plugins)",
                    session.protocol
                )),
            }
        };
        Content::Shell {
            terminal: terminal.map_err(|e| format!("{e:#}")),
            view: ViewState::default(),
            _offer: None,
        }
    }

    fn shell(&mut self, session: &Session, ctx: &egui::Context) -> Content {
        let mut script = self.pending_script.take();
        if script.is_none()
            && session.is_ssh()
            && let Some(plugin) = self.login_script_of(session)
        {
            // Reconnect, a new tab of the same session, a split pane.
            let values = self.script_values(session, &plugin);
            if Self::script_ready(&plugin, &values) {
                script = plugin
                    .script(&values)
                    .ok()
                    .map(|s| self.with_otp(session, s));
            }
        }
        if !session.is_ssh() {
            return self.other_shell(session, ctx);
        }
        let routed = self.routed(session);
        let offer = self.offer(&routed);
        let mut envs = offer.as_ref().map_or(&[][..], Offer::envs).to_vec();
        envs.push(("TERM".into(), self.term_type_of(Some(session))));
        if session.x11 && cfg!(windows) && std::env::var_os("DISPLAY").is_none() {
            // The usual address of VcXsrv and X410.
            envs.push(("DISPLAY".into(), "localhost:0.0".into()));
        }
        let scrollback = self.settings.scrollback.clamp(100, 100_000) as usize;
        let log = self.log_config(session);
        let terminal = self.effective(&routed).and_then(|session| {
            ssh::args(&session)
                .and_then(|args| {
                    Terminal::spawn_script(
                        "ssh",
                        &args,
                        &envs,
                        scrollback,
                        log,
                        script,
                        ctx.clone(),
                    )
                })
                .map_err(|e| format!("{e:#}"))
        });
        if let (Ok(t), Some((_, plugin))) = (&terminal, self.gateway_of(session)) {
            t.set_watch(plugin.manifest.reconnect_on.clone());
        }
        Content::Shell {
            terminal,
            view: ViewState::default(),
            _offer: offer,
        }
    }

    /// The folder of the log files.
    /// The folder of the settings file (the audit log goes there too).
    pub fn settings_dir(&self) -> std::path::PathBuf {
        self.settings_path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default()
    }

    pub fn log_dir(&self) -> std::path::PathBuf {
        let chosen = self.settings.log_dir.trim();
        if chosen.is_empty() {
            self.path.with_file_name("logs")
        } else {
            std::path::PathBuf::from(chosen)
        }
    }

    fn log_config(&self, session: &Session) -> Option<LogConfig> {
        self.settings.log_sessions.then(|| LogConfig {
            dir: self.log_dir(),
            title: session.name.clone(),
            max_bytes: u64::from(self.settings.log_max_mb.clamp(1, 1000)) * 1024 * 1024,
            keep_days: self.settings.log_keep_days.clamp(1, 3650),
        })
    }

    fn files(&mut self, session: &Session, ctx: &egui::Context) -> Option<Content> {
        if !session.is_ssh() {
            return None;
        }
        if self.gateway_missing(session) {
            return None;
        }
        let session = self.routed_files(session);
        let offer = self.offer(&session);
        match self.effective(&session) {
            Ok(session) => Some(Content::Files(Box::new(SftpView::open(
                &session, offer, ctx,
            )))),
            Err(e) => {
                self.dialog = Some(Dialog::Message(e));
                None
            }
        }
    }

    fn add_tab(&mut self, session: Session, content: Content) {
        self.next_id += 1;
        // The lowest number not taken by a tab of the same name.
        let title = tab_title(&session, &content);
        let number = (1..)
            .find(|n| {
                !self
                    .tabs
                    .iter()
                    .any(|t| t.number == *n && t.title() == title)
            })
            .unwrap_or(1);
        self.tabs.push(Tab {
            id: self.next_id,
            session,
            content,
            number,
            custom: None,
            retries: 0,
            retry_at: None,
            group: None,
        });
        self.active = self.tabs.len() - 1;
        self.focus_terminal = true;
        if self.settings.folder_groups {
            let id = self.next_id;
            self.folder_groups(&[id]);
        }
    }

    /// The login-script plugin of an SSH session, when it is installed and on.
    /// Gives a gateway's login script the one-time code generator.
    fn with_otp(
        &self,
        session: &Session,
        mut script: crate::script::LoginScript,
    ) -> crate::script::LoginScript {
        if let Some((gateway, _)) = self.gateway_of(session)
            && gateway.totp
            && !gateway.keepass_entry.is_empty()
        {
            script.set_otp(
                self.keepass
                    .as_ref()
                    .and_then(|k| k.otp(&gateway.keepass_entry)),
            );
        }
        script
    }

    fn login_script_of(&self, session: &Session) -> Option<crate::plugin::Plugin> {
        if let Some((_, plugin)) = self.gateway_of(session) {
            return Some(plugin);
        }
        if !session.is_ssh() || session.login_script.is_empty() {
            return None;
        }
        self.plugins
            .iter()
            .find(|p| p.manifest.protocol == session.login_script && p.is_login_script())
            .filter(|p| self.settings.plugins_enabled.contains(&p.manifest.protocol))
            .cloned()
    }

    /// The values of a login script for one session: saved settings, and the
    /// user name and password of the KeePass entry. Empty where unknown.
    fn script_values(
        &self,
        session: &Session,
        plugin: &crate::plugin::Plugin,
    ) -> Vec<Zeroizing<String>> {
        if plugin.is_gateway() {
            // The target and the login of the machine itself.
            let user = self.effective(session).map_or(String::new(), |s| s.user);
            let password = (!session.keepass_entry.is_empty())
                .then(|| {
                    self.keepass
                        .as_ref()
                        .and_then(|k| k.password(&session.keepass_entry))
                })
                .flatten()
                .map(|p| p.to_string())
                .unwrap_or_default();
            return vec![
                Zeroizing::new(session.host.clone()),
                Zeroizing::new(user),
                Zeroizing::new(password),
            ];
        }
        let entry = (!session.script_entry.is_empty())
            .then(|| {
                self.keepass.as_ref().and_then(|k| {
                    let found = k
                        .entries()
                        .into_iter()
                        .find(|e| e.id == session.script_entry);
                    found.map(|f| (f.user, k.password(&session.script_entry)))
                })
            })
            .flatten();
        plugin
            .manifest
            .fields
            .iter()
            .map(|f| {
                let value = match f.source.as_str() {
                    "keepass-user" => entry.as_ref().map(|(u, _)| u.clone()),
                    "keepass-password" => entry
                        .as_ref()
                        .and_then(|(_, p)| p.as_ref().map(|p| p.to_string())),
                    _ => None,
                };
                let value = value.or_else(|| {
                    (!f.secret && f.source.is_empty())
                        .then(|| {
                            session.script_values.get(&f.id).cloned().or_else(|| {
                                self.script_last
                                    .get(&format!("{}/{}", plugin.manifest.protocol, f.id))
                                    .cloned()
                            })
                        })
                        .flatten()
                });
                let value = value.filter(|v| !v.is_empty());
                Zeroizing::new(if f.options.is_empty() {
                    value.unwrap_or_else(|| f.default.clone())
                } else {
                    value
                        .filter(|v| f.options.contains(v))
                        .or_else(|| Some(f.default.clone()).filter(|d| f.options.contains(d)))
                        .or_else(|| f.options.first().cloned())
                        .unwrap_or_default()
                })
            })
            .collect()
    }

    /// Whether every value the script needs is known. A gateway can do
    /// without a password (a vault account needs none).
    fn script_ready(plugin: &crate::plugin::Plugin, values: &[Zeroizing<String>]) -> bool {
        values.iter().enumerate().all(|(i, v)| {
            !v.is_empty()
                || !plugin.field_active(i, values)
                || (plugin.is_gateway() && plugin.manifest.fields[i].secret)
        })
    }

    /// The script, when the session's settings give every value; otherwise
    /// the dialog that asks for the missing ones.
    fn script_or_dialog(
        &self,
        session: Session,
        plugin: &crate::plugin::Plugin,
        then: Vec<Session>,
    ) -> Result<crate::script::LoginScript, Box<Dialog>> {
        let values = self.script_values(&session, plugin);
        if Self::script_ready(plugin, &values)
            && let Ok(script) = plugin.script(&values)
        {
            return Ok(self.with_otp(&session, script));
        }
        Err(Box::new(Dialog::Script {
            session,
            plugin: plugin.manifest.protocol.clone(),
            values,
            then,
            error: String::new(),
        }))
    }

    pub fn connect(&mut self, session: Session, ctx: &egui::Context) {
        crate::audit::log(
            "connect",
            &format!(
                "{} -> {}@{}:{} ({})",
                session.name,
                session.user,
                session.host,
                session.port,
                if session.protocol.is_empty() {
                    "ssh"
                } else {
                    &session.protocol
                }
            ),
        );
        let content = self.shell(&session, ctx);
        self.add_tab(session, content);
    }

    pub fn close_tab(&mut self, id: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            let s = &self.tabs[i].session;
            crate::audit::log("disconnect", &format!("{} ({}@{})", s.name, s.user, s.host));
            self.tabs.remove(i);
            if self.active > i || self.active >= self.tabs.len() {
                self.active = self.active.saturating_sub(1);
            }
            self.focus_terminal = true;
            self.tidy_groups();
        }
    }

    /// Puts the tabs of each group side by side and forgets empty groups;
    /// the tab in use stays in use.
    fn tidy_groups(&mut self) {
        let active = self.tabs.get(self.active).map(|t| t.id);
        let groups: Vec<Option<u64>> = self.tabs.iter().map(|t| t.group).collect();
        let order = crate::tabgroups::grouped_order(&groups);
        if order.iter().enumerate().any(|(i, &j)| i != j) {
            let mut old: Vec<Option<Tab>> = self.tabs.drain(..).map(Some).collect();
            self.tabs = order.iter().filter_map(|&j| old[j].take()).collect();
        }
        if let Some(i) = active.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            self.active = i;
        }
        let tabs = &self.tabs;
        let picking = self.picking;
        // The group being picked for may still be empty.
        self.tab_groups
            .retain(|g| picking == Some(g.id) || tabs.iter().any(|t| t.group == Some(g.id)));
    }

    fn new_group(&mut self, name: String, folder: Option<String>, color: Color32) -> u64 {
        self.next_group += 1;
        self.tab_groups.push(TabGroup {
            id: self.next_group,
            name,
            color,
            collapsed: false,
            folder,
        });
        self.next_group
    }

    /// Moves a tab to the end of a group.
    fn join_group(&mut self, tab: u64, group: u64) {
        let Some(from) = self.tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        let active = self.tabs.get(self.active).map(|t| t.id);
        let mut moved = self.tabs.remove(from);
        moved.group = Some(group);
        let at = self
            .tabs
            .iter()
            .rposition(|t| t.group == Some(group))
            .map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(at, moved);
        if let Some(i) = active.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
            self.active = i;
        }
    }

    /// With "Group Tabs": these tabs go into the tab group of their session's
    /// group in the Session Manager, made when there is none yet.
    fn folder_groups(&mut self, tabs: &[u64]) {
        for &id in tabs {
            let Some(tab) = self.tabs.iter().find(|t| t.id == id) else {
                continue;
            };
            let folder = tab.session.folder.clone();
            if folder.is_empty() || tab.group.is_some() {
                continue;
            }
            let group = match self
                .tab_groups
                .iter()
                .find(|g| g.folder.as_deref() == Some(folder.as_str()))
            {
                Some(g) => g.id,
                None => {
                    let name = folder.rsplit('/').next().unwrap_or(&folder).to_string();
                    let color = crate::tabcolor::tab_color(&self.store.group_style(&folder))
                        .unwrap_or_else(|| crate::tabgroups::next_color(&self.tab_groups));
                    self.new_group(name, Some(folder), color)
                }
            };
            self.join_group(id, group);
        }
        self.tidy_groups();
    }

    /// "Group Tabs": tabs go into the tab group of their session's group, or
    /// the groups made that way are dropped again.
    pub fn set_group_tabs(&mut self, on: bool) {
        self.settings.folder_groups = on;
        if on {
            let ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
            self.folder_groups(&ids);
        } else {
            let made: Vec<u64> = self
                .tab_groups
                .iter()
                .filter(|g| g.folder.is_some())
                .map(|g| g.id)
                .collect();
            for group in made {
                self.group_cmd(GroupCmd::Ungroup(group));
            }
        }
    }

    fn group_cmd(&mut self, cmd: GroupCmd) {
        match cmd {
            GroupCmd::New(tabs) => {
                // Another picking ends first.
                if self.picking.is_some() {
                    self.group_cmd(GroupCmd::DonePicking);
                }
                let color = crate::tabcolor::parse(&self.settings.group_color)
                    .unwrap_or_else(|| crate::tabgroups::next_color(&self.tab_groups));
                let name = crate::tabgroups::next_name(&self.tab_groups, &crate::lang::tr("Group"));
                let group = self.new_group(name, None, color);
                // The tabs stay where the first of them is.
                for t in &mut self.tabs {
                    if tabs.contains(&t.id) {
                        t.group = Some(group);
                    }
                }
                // Now the other tabs are clicked into it (or out again).
                self.picking = Some(group);
                self.tidy_groups();
            }
            GroupCmd::Pick(tab) => {
                let Some(group) = self.picking else {
                    return;
                };
                let inside = self
                    .tabs
                    .iter()
                    .any(|t| t.id == tab && t.group == Some(group));
                if inside {
                    self.group_cmd(GroupCmd::Remove(tab));
                } else {
                    self.join_group(tab, group);
                    self.tidy_groups();
                }
            }
            GroupCmd::DonePicking => {
                let Some(group) = self.picking.take() else {
                    return;
                };
                self.tidy_groups();
                // The group stays open: its tabs in the group color, with the line under them.
                if let Some(g) = self.tab_groups.iter_mut().find(|g| g.id == group) {
                    g.collapsed = false;
                }
            }
            GroupCmd::Add(tab, group) => {
                self.join_group(tab, group);
                self.tidy_groups();
            }
            GroupCmd::Remove(tab) => {
                // It leaves to the right of the group, where it is still near.
                if let Some(group) = self.tabs.iter().find(|t| t.id == tab).and_then(|t| t.group) {
                    self.join_group(tab, group);
                }
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
                    t.group = None;
                }
                self.tidy_groups();
            }
            GroupCmd::Ungroup(group) => {
                for tab in &mut self.tabs {
                    if tab.group == Some(group) {
                        tab.group = None;
                    }
                }
                self.tidy_groups();
            }
            GroupCmd::Toggle(group) => {
                let Some(g) = self.tab_groups.iter_mut().find(|g| g.id == group) else {
                    return;
                };
                g.collapsed = !g.collapsed;
                let folded = g.collapsed;
                let inside = |t: &Tab| t.group == Some(group);
                if folded {
                    // Its tabs hide; the one in use gives way to the nearest
                    // tab that is still shown, if there is one.
                    if self.tabs.get(self.active).is_some_and(inside) {
                        let groups = &self.tab_groups;
                        let shown = |t: &Tab| {
                            !t.group
                                .is_some_and(|g| groups.iter().any(|x| x.id == g && x.collapsed))
                        };
                        let after = (self.active..self.tabs.len()).find(|&i| shown(&self.tabs[i]));
                        let before = (0..self.active).rev().find(|&i| shown(&self.tabs[i]));
                        if let Some(i) = after.or(before) {
                            self.active = i;
                            self.focus_terminal = true;
                        }
                    }
                } else if let Some(i) = self.tabs.iter().position(inside) {
                    // Opening a group shows its first tab.
                    self.active = i;
                    self.focus_terminal = true;
                }
            }
            GroupCmd::Edit(group) => {
                if let Some(g) = self.tab_groups.iter().find(|g| g.id == group) {
                    self.dialog = Some(Dialog::TabGroup {
                        group,
                        name: g.name.clone(),
                        color: g.color,
                    });
                }
            }
            GroupCmd::SetColor(group, color) => {
                if let Some(g) = self.tab_groups.iter_mut().find(|g| g.id == group) {
                    g.color = color;
                }
            }
            GroupCmd::Move { tab, before, group } => {
                let Some(from) = self.tabs.iter().position(|t| t.id == tab) else {
                    return;
                };
                let active = self.tabs.get(self.active).map(|t| t.id);
                let mut moved = self.tabs.remove(from);
                moved.group = group;
                let at = match before {
                    Before::Tab(id) => self.tabs.iter().position(|t| t.id == id),
                    Before::Group(g) => self.tabs.iter().position(|t| t.group == Some(g)),
                    Before::End => None,
                };
                self.tabs.insert(at.unwrap_or(self.tabs.len()), moved);
                if let Some(i) = active.and_then(|id| self.tabs.iter().position(|t| t.id == id)) {
                    self.active = i;
                }
                self.tidy_groups();
            }
        }
    }

    /// Runs an action, first asking for the password database if it needs it.
    fn run(&mut self, action: Action, ctx: &egui::Context) {
        self.open_keepass_with_master();
        let locked = match &action {
            Action::Connect(sessions) => self.needs_unlock(sessions.iter()),
            Action::Files(session) => self.needs_unlock(std::iter::once(session)),
            Action::Reconnect => {
                self.needs_unlock(self.tabs.get(self.active).map(|t| &t.session).into_iter())
            }
            Action::GroupLogin(_) => {
                self.keepass.is_none() && !self.settings.keepass_database.is_empty()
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
                let mut sessions = sessions.into_iter();
                while let Some(session) = sessions.next() {
                    if self.gateway_missing(&session) {
                        break;
                    }
                    if let Some(plugin) = self.login_script_of(&session) {
                        match self.script_or_dialog(session.clone(), &plugin, Vec::new()) {
                            Ok(script) => {
                                self.pending_script = Some(script);
                                self.connect(session, ctx);
                                self.pending_script = None;
                            }
                            Err(mut dialog) => {
                                // Ask for the missing values; the rest follow after that.
                                if let Dialog::Script { then, .. } = &mut *dialog {
                                    *then = sessions.collect();
                                }
                                self.dialog = Some(*dialog);
                                break;
                            }
                        }
                        continue;
                    }
                    self.connect(session, ctx);
                }
            }
            Action::Files(session) => {
                if let Some(files) = self.files(&session, ctx) {
                    self.add_tab(session, files);
                }
            }
            Action::SftpSudo(password, retry) => {
                let Some(tab) = self.tabs.get(self.active) else {
                    return;
                };
                let (id, session) = (tab.id, tab.session.clone());
                if !matches!(tab.content, Content::Files(_)) {
                    return;
                }
                let routed = self.routed_files(&session);
                let offer = self.offer(&routed);
                let effective = match self.effective(&routed) {
                    Ok(s) => s,
                    Err(e) => {
                        self.dialog = Some(Dialog::Message(e));
                        return;
                    }
                };
                let server = session
                    .sftp_server_path(&self.settings.sftp_server_path)
                    .to_string();
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
                    && let Content::Files(files) = &mut tab.content
                {
                    let sudo = password.as_ref().map(|p| (p.as_str(), server.as_str()));
                    files.restart(&effective, offer, ctx, sudo, retry);
                }
            }
            Action::New(folder) => {
                let draft = Session {
                    folder,
                    ..Default::default()
                };
                self.dialog = Some(Dialog::edit(None, draft));
            }
            Action::Rename(id) => {
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                    self.dialog = Some(Dialog::Rename {
                        tab: id,
                        text: tab.custom.clone().unwrap_or_default(),
                    });
                }
            }
            Action::SessionSettings(id) => {
                if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                    let session = tab.session.clone();
                    let index = self.saved_index(&session);
                    self.dialog = Some(match index {
                        Some(i) => Dialog::edit(Some(i), self.store.sessions[i].clone()),
                        // Not a saved session (Quick Connect): offer to save it.
                        None => Dialog::edit(None, session),
                    });
                }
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
            Action::GroupGateway(folder) => {
                self.dialog = Some(Dialog::GroupGateway {
                    folder,
                    gateway: String::new(),
                });
            }
            Action::GroupLogin(folder) => {
                self.dialog = Some(Dialog::GroupLogin {
                    folder,
                    entry: String::new(),
                    search: String::new(),
                    script: "keep".into(),
                    clear_user: true,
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
            Action::Lock => self.lock_screen(),
            Action::LocalTerminal => self.connect(local_session(), ctx),
            Action::Pane(cmd) => self.pane_command(cmd, ctx),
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
            Action::ImportSshConfig => {
                let message = match crate::sshconfig::default_path() {
                    Some(path) => match crate::sshconfig::import(&mut self.store, &path) {
                        Ok(r) => {
                            self.clear_selection();
                            self.save();
                            format!(
                                "Imported {} host(s) from {}, skipped {}.",
                                r.added,
                                path.display(),
                                r.skipped
                            )
                        }
                        Err(e) => format!("No hosts imported: {e:#}"),
                    },
                    None => "No home folder found.".into(),
                };
                self.dialog = Some(Dialog::Message(message));
            }
            Action::Snippet(i) => {
                if let (Some(snippet), Some(t)) = (
                    self.settings.snippets.get(i),
                    self.tabs
                        .get(self.active)
                        .and_then(|t| t.content.terminal()),
                ) {
                    let mut text = snippet.text.replace("\r\n", "\n").replace('\n', "\r");
                    if snippet.enter && !text.ends_with('\r') {
                        text.push('\r');
                    }
                    t.send(text.into_bytes());
                }
            }
            Action::CloseTab(id) => {
                if self.tabs.iter().any(|t| t.id == id && t.needs_confirm()) {
                    self.dialog = Some(Dialog::CloseTab(id));
                } else {
                    self.close_tab(id);
                }
            }
            Action::CloseTabs(ids) => {
                if self
                    .tabs
                    .iter()
                    .any(|t| ids.contains(&t.id) && t.needs_confirm())
                {
                    self.dialog = Some(Dialog::CloseTabs(ids));
                } else {
                    for id in ids {
                        self.close_tab(id);
                    }
                }
            }
            Action::SetColor(target) => {
                let found = match &target {
                    ColorTarget::Tab(id) => self.tabs.iter().find(|t| t.id == *id).map(|t| {
                        (
                            t.session.style.clone(),
                            self.store.group_style(&t.session.folder),
                        )
                    }),
                    ColorTarget::Session(i) => self
                        .store
                        .sessions
                        .get(*i)
                        .map(|s| (s.style.clone(), self.store.group_style(&s.folder))),
                    ColorTarget::Group(folder) => {
                        let parent = folder.rsplit_once('/').map_or("", |(up, _)| up);
                        Some((
                            self.store
                                .group_styles
                                .get(folder)
                                .cloned()
                                .unwrap_or_default(),
                            self.store.group_style(parent),
                        ))
                    }
                };
                if let Some((style, inherited)) = found {
                    self.dialog = Some(Dialog::Color {
                        target,
                        style,
                        inherited,
                    });
                }
            }
            Action::TabGroup(cmd) => self.group_cmd(cmd),
            Action::TabBar(side) => {
                self.settings.tab_bar = side;
                self.save_settings();
            }
            Action::ManagerRight(right) => {
                self.settings.manager_right = right;
                self.save_settings();
            }
            Action::ShowLog(id) => {
                let found = self.tabs.iter().find(|t| t.id == id).map(|t| {
                    let text = match t.content.terminal() {
                        Some(terminal) => terminal.connection_log(),
                        None => "This tab has no connection log.".to_string(),
                    };
                    (t.title(), text)
                });
                if let Some((title, text)) = found {
                    self.dialog = Some(Dialog::Log { title, text });
                }
            }
            Action::Reconnect => {
                let Some(tab) = self.tabs.get(self.active) else {
                    return;
                };
                let (id, session) = (tab.id, tab.session.clone());
                let content = match tab.content {
                    Content::Shell { .. } | Content::Split(_) => Some(self.shell(&session, ctx)),
                    Content::Files(_) => self.files(&session, ctx),
                };
                if let Some(content) = content
                    && let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id)
                {
                    match (&mut tab.content, content) {
                        // Only the focused pane is connected again.
                        (
                            Content::Split(panes),
                            Content::Shell {
                                terminal,
                                view,
                                _offer,
                            },
                        ) => {
                            if let Some(pane) = panes.focused_mut() {
                                pane.terminal = terminal;
                                pane.view = view;
                                pane.offer = _offer;
                            }
                        }
                        (slot, content) => *slot = content,
                    }
                    self.focus_terminal = true;
                }
            }
            Action::Disconnect => match self.tabs.get_mut(self.active).map(|t| &mut t.content) {
                Some(Content::Shell {
                    terminal: Ok(t), ..
                }) => t.kill(),
                Some(Content::Split(p)) => {
                    if let Some(Pane {
                        terminal: Ok(t), ..
                    }) = p.focused_mut()
                    {
                        t.kill();
                    }
                }
                Some(Content::Files(files)) => files.disconnect(),
                _ => {}
            },
            Action::Options(page) => {
                let state = OptionsState::new(page, self);
                self.dialog = Some(Dialog::Options(Box::new(state)));
            }
            Action::LockKeePass => self.lock_keepass(),
            Action::About => self.dialog = Some(Dialog::About),
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(crate::lang::tr("File"), |ui| {
                if crate::iconset::button(ui, "New Local Terminal", "New Local Terminal", true)
                    .clicked()
                {
                    actions.push(Action::LocalTerminal);
                }
                if crate::iconset::button(ui, "Quick Connect…", "Quick Connect…", true).clicked()
                {
                    actions.push(Action::QuickConnect);
                }
                if crate::iconset::button(ui, "New Session…", "New Session…", true).clicked() {
                    actions.push(Action::New(String::new()));
                }
                if crate::iconset::button(ui, "New Group…", "New Group…", true).clicked() {
                    actions.push(Action::NewFolder(String::new(), Vec::new()));
                }
                ui.separator();
                if crate::iconset::button(
                    ui,
                    "Import PuTTY Sessions",
                    "Import PuTTY Sessions",
                    true,
                )
                .clicked()
                {
                    actions.push(Action::Import);
                }
                if crate::iconset::button(
                    ui,
                    "Import from ~/.ssh/config",
                    "Import from ~/.ssh/config",
                    true,
                )
                .clicked()
                {
                    actions.push(Action::ImportSshConfig);
                }
                ui.separator();
                if crate::iconset::button(ui, "Exit", "Exit", true).clicked() {
                    actions.push(Action::Quit);
                }
            });
            ui.menu_button(crate::lang::tr("View"), |ui| {
                if crate::iconset::button(
                    ui,
                    "Connection Log",
                    "Connection Log…",
                    !self.tabs.is_empty(),
                )
                .clicked()
                {
                    if let Some(tab) = self.tabs.get(self.active) {
                        actions.push(Action::ShowLog(tab.id));
                    }
                    ui.close();
                }
                ui.separator();
                crate::iconset::toggle(
                    ui,
                    "Session Manager",
                    "Session Manager",
                    &mut self.show_manager,
                );
                if crate::iconset::toggle(
                    ui,
                    "Pin Session Manager",
                    "Pin Session Manager",
                    &mut self.settings.sidebar_pinned,
                )
                .changed()
                {
                    self.save_settings();
                }
                self.tab_bar_menu(ui, actions);
                ui.separator();
                for (text, cmd) in [
                    ("Split Left | Right", PaneCmd::Split(true)),
                    ("Split Top / Bottom", PaneCmd::Split(false)),
                    ("Next Pane", PaneCmd::Next),
                    ("Zoom Pane", PaneCmd::Zoom),
                    ("Close Pane", PaneCmd::Close),
                ] {
                    if crate::iconset::button(ui, text, text, true).clicked() {
                        actions.push(Action::Pane(cmd));
                    }
                }
                ui.separator();
                let mut step = 0.0;
                if crate::iconset::button(ui, "Larger Font", "Larger Font", true).clicked() {
                    step = 1.0;
                }
                if crate::iconset::button(ui, "Smaller Font", "Smaller Font", true).clicked() {
                    step = -1.0;
                }
                if step != 0.0 {
                    self.settings.font_size = (self.settings.font_size + step).clamp(8.0, 32.0);
                    self.save_settings();
                }
            });
            ui.menu_button(crate::lang::tr("Options"), |ui| {
                if crate::iconset::button(ui, "Global Options…", "Global Options…", true).clicked()
                {
                    actions.push(Action::Options(Page::Credentials));
                }
                ui.separator();
                if crate::iconset::button(ui, "Font and Colors…", "Font and Colors…", true)
                    .clicked()
                {
                    actions.push(Action::Options(Page::Appearance));
                }
                if crate::iconset::button(ui, "SSH Options…", "SSH Options…", true).clicked() {
                    actions.push(Action::Options(Page::SshOptions));
                }
                if crate::iconset::button(ui, "Proxies…", "Proxies…", true).clicked() {
                    actions.push(Action::Options(Page::Proxies));
                }
                if crate::iconset::button(ui, "Lock tabterm", "Lock tabterm", true)
                    .on_hover_text(crate::lang::tr("Ctrl+Shift+L"))
                    .clicked()
                {
                    actions.push(Action::Lock);
                }
                if crate::iconset::button(ui, "Master Password…", "Master Password…", true)
                    .clicked()
                {
                    actions.push(Action::Options(Page::MasterPassword));
                }
                if crate::iconset::button(ui, "KeePass Database…", "KeePass Database…", true)
                    .clicked()
                {
                    actions.push(Action::Options(Page::Credentials));
                }
                let unlocked = self.keepass.is_some();
                if crate::iconset::button(ui, "Lock KeePass", "Lock KeePass", unlocked).clicked() {
                    actions.push(Action::LockKeePass);
                }
                ui.separator();
                if crate::iconset::button(
                    ui,
                    "Export / Import Settings…",
                    "Export / Import Settings…",
                    true,
                )
                .clicked()
                {
                    actions.push(Action::Options(Page::Backup));
                }
            });
            ui.menu_button(crate::lang::tr("Snippets"), |ui| {
                let can_send = self
                    .tabs
                    .get(self.active)
                    .is_some_and(|t| t.content.terminal().is_some());
                // "Group/Name" goes into a submenu called Group.
                let mut groups: Vec<&str> = Vec::new();
                for snippet in &self.settings.snippets {
                    if let Some((group, _)) = snippet.name.split_once('/')
                        && !group.is_empty()
                        && !groups.contains(&group)
                    {
                        groups.push(group);
                    }
                }
                let mut send = |ui: &mut egui::Ui, i: usize, label: &str| {
                    let snippet = &self.settings.snippets[i];
                    let mut tip = snippet.text.clone();
                    if tip.chars().count() > 300 {
                        tip = tip.chars().take(300).collect::<String>() + "…";
                    }
                    if crate::iconset::button(ui, "Snippet", label, can_send)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        actions.push(Action::Snippet(i));
                        ui.close();
                    }
                };
                for group in groups {
                    crate::iconset::submenu(ui, "Snippet Group", group, |ui| {
                        for (i, snippet) in self.settings.snippets.iter().enumerate() {
                            if let Some((g, name)) = snippet.name.split_once('/')
                                && g == group
                            {
                                send(ui, i, name.trim());
                            }
                        }
                    });
                }
                for (i, snippet) in self.settings.snippets.iter().enumerate() {
                    let grouped = snippet
                        .name
                        .split_once('/')
                        .is_some_and(|(g, _)| !g.is_empty());
                    if !grouped {
                        let label = if snippet.name.trim().is_empty() {
                            "(no name)"
                        } else {
                            snippet.name.as_str()
                        };
                        send(ui, i, label);
                    }
                }
                if self.settings.snippets.is_empty() {
                    ui.weak(crate::lang::tr("No snippets yet."));
                }
                ui.separator();
                if crate::iconset::button(ui, "Edit Snippets…", "Edit Snippets…", true).clicked()
                {
                    actions.push(Action::Options(Page::Snippets));
                    ui.close();
                }
            });
            ui.menu_button(crate::lang::tr("Help"), |ui| {
                if crate::iconset::button(ui, "About tabterm", "About tabterm", true).clicked() {
                    actions.push(Action::About);
                }
            });
        });
    }

    /// Remembers a Quick Connect target: in the history list, and (when on)
    /// as a session in the History group, named by its host or IP address.
    pub fn quick_used(&mut self, target: &str, session: &Session) {
        let mut changed = false;
        if self.settings.quick_history_on {
            let t = target.trim().to_string();
            let h = &mut self.settings.quick_history;
            h.retain(|e| *e != t);
            h.insert(0, t);
            h.truncate(50);
            self.save_settings();
        }
        if self.settings.quick_history_group && session.is_ssh() {
            let known = self.store.sessions.iter().any(|s| {
                s.is_ssh()
                    && s.host.eq_ignore_ascii_case(&session.host)
                    && s.port == session.port
                    && s.user == session.user
            });
            if !known {
                let mut saved = Session {
                    name: session.host.clone(),
                    folder: "History".into(),
                    host: session.host.clone(),
                    port: session.port,
                    user: session.user.clone(),
                    ..Default::default()
                };
                if self.store.sessions.iter().any(|s| s.name == saved.name)
                    && !saved.user.is_empty()
                {
                    saved.name = format!("{}@{}", saved.user, saved.host);
                }
                self.store.sessions.push(saved);
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }

    /// The TERM value sent to programs for a session: its own choice, else
    /// the global one; a safe default if the text is odd.
    fn term_type_of(&self, session: Option<&Session>) -> String {
        let own = session.map_or("", |s| s.term_type.trim());
        let t = if own.is_empty() {
            self.settings.term_type.trim()
        } else {
            own
        };
        if t.is_empty()
            || !t
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))
        {
            "xterm-256color".into()
        } else {
            t.to_string()
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        // Flat icon buttons; the tooltip names the command.
        fn tool(
            ui: &mut egui::Ui,
            icon: &str,
            color: Color32,
            size: f32,
            tip: &str,
            enabled: bool,
        ) -> bool {
            // A style other than lines (or an icon picked by hand) draws a picture.
            let icons: crate::iconset::MenuIcons = ui
                .ctx()
                .data(|d| d.get_temp(egui::Id::NULL))
                .unwrap_or_default();
            let key = match tip {
                "Global Options" => "Global Options…",
                "Lock (Ctrl+Shift+L)" => "Lock tabterm",
                other => other,
            };
            let picture = (icons.style != "line" || icons.map.contains_key(key))
                .then(|| crate::iconset::icon(ui, &icons, key, enabled))
                .flatten();
            let button = match picture {
                Some(image) => {
                    egui::Button::image(image.fit_to_exact_size(egui::Vec2::splat(size)))
                }
                None => {
                    // A glyph looks bigger than a picture of the same size.
                    let text = egui::RichText::new(icon).size(size * 0.8).color(color);
                    egui::Button::new(text)
                }
            }
            .frame(false)
            .min_size(egui::vec2(size + 8.0, size + 6.0));
            let response = ui.add_enabled(enabled, button);
            if enabled && response.hovered() {
                // Flat buttons have no frame; show a soft highlight on hover.
                let fill = ui.visuals().widgets.hovered.weak_bg_fill;
                let alpha = if response.is_pointer_button_down_on() {
                    90
                } else {
                    55
                };
                ui.painter().rect_filled(
                    response.rect,
                    4.0,
                    Color32::from_rgba_unmultiplied(fill.r(), fill.g(), fill.b(), alpha),
                );
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            response.on_hover_text(crate::lang::tr(tip)).clicked()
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

            let icons = crate::iconset::current(ui);
            let size = icons.tool_size();
            let amber = Color32::from_rgb(0xe5, 0xa5, 0x0a);
            let green = Color32::from_rgb(0x3f, 0xb9, 0x50);
            let sky = Color32::from_rgb(0x3d, 0xae, 0xe9);
            let gray = Color32::from_rgb(0x8b, 0x94, 0x9e);
            if tool(ui, "🖳", green, size, "New Local Terminal", true) {
                actions.push(Action::LocalTerminal);
            }
            if tool(ui, "⚡", amber, size, "Quick Connect…", true) {
                actions.push(Action::QuickConnect);
            }
            if tool(
                ui,
                "▶",
                green,
                size,
                "Connect selected session",
                !selected.is_empty(),
            ) {
                actions.push(Action::Connect(selected.clone()));
            }
            if tool(ui, "⟳", sky, size, "Reconnect", dropped) {
                actions.push(Action::Reconnect);
            }
            if tool(ui, "⏹", RED, size, "Disconnect", alive) {
                actions.push(Action::Disconnect);
            }
            ui.separator();
            if tool(
                ui,
                "📁",
                amber,
                size,
                "Open SFTP",
                target.as_ref().is_some_and(Session::is_ssh),
            ) && let Some(session) = target
            {
                actions.push(Action::Files(session));
            }
            // The drawn padlock is the line icon; other styles have a picture.
            let lock_tip = "Lock (Ctrl+Shift+L)";
            let locked = if icons.style != "line" || icons.map.contains_key("Lock tabterm") {
                tool(ui, "🔒", amber, size, lock_tip, self.vault.is_some())
            } else {
                lock_button(ui, size * 0.8 + 4.0, amber, lock_tip, self.vault.is_some())
            };
            if locked {
                actions.push(Action::Lock);
            }
            if tool(ui, "⚙", gray, size, "Global Options", true) {
                actions.push(Action::Options(Page::Credentials));
            }
            ui.add_space(8.0);
            self.host_box(ui, actions);
        });
    }

    /// Tagged KeePass entries that fit what was typed in "Enter host".
    fn suggestions(&self) -> Vec<Session> {
        let typed = self.quick_host.trim();
        let Some(keepass) = &self.keepass else {
            return Vec::new();
        };
        let tag = self.settings.keepass_tag.trim();
        if typed.is_empty() || tag.is_empty() {
            return Vec::new();
        }
        // "user@host:port" narrows by the host part.
        let needle = typed.rsplit_once('@').map_or(typed, |(_, h)| h);
        let needle = needle.split(':').next().unwrap_or(needle).to_lowercase();
        let typed_user = typed.rsplit_once('@').map_or("", |(u, _)| u);
        let mut out = Vec::new();
        for entry in keepass.entries() {
            if !entry.has_tag(tag) {
                continue;
            }
            let Some((host, port)) = entry.target() else {
                continue;
            };
            let hay = format!("{} {host} {}", entry.title, entry.user).to_lowercase();
            if !needle.is_empty() && !hay.contains(&needle) {
                continue;
            }
            out.push(Session {
                name: if entry.title.is_empty() {
                    host.clone()
                } else {
                    entry.title.clone()
                },
                host,
                port,
                user: if typed_user.is_empty() {
                    entry.user.clone()
                } else {
                    typed_user.to_string()
                },
                keepass_entry: entry.id.clone(),
                ..Default::default()
            });
            if out.len() >= 8 {
                break;
            }
        }
        out
    }

    /// The "Enter host" box with a list of tagged hosts below it.
    fn host_box(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let ctx = ui.ctx().clone();
        let hovered_list = self
            .quick_rect
            .zip(ctx.pointer_interact_pos())
            .is_some_and(|(r, p)| r.contains(p));
        let matches = self.suggestions();
        let had_focus = ui.memory(|m| m.has_focus(self.host_id));
        let showing = (had_focus || hovered_list) && !matches.is_empty();
        if showing && had_focus {
            let count = matches.len();
            let (down, up) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                )
            });
            if down {
                self.quick_sel = Some(self.quick_sel.map_or(0, |i| (i + 1).min(count - 1)));
            }
            if up {
                self.quick_sel = self.quick_sel.and_then(|i| i.checked_sub(1));
            }
        }
        let host = ui.add(
            egui::TextEdit::singleline(&mut self.quick_host)
                .id(self.host_id)
                .hint_text("Enter host: [user@]host[:port]")
                .desired_width(250.0),
        );
        if host.changed() {
            self.quick_sel = None;
        }
        let mut chosen = None;
        if showing {
            let area = egui::Area::new(self.suggest_id)
                .order(egui::Order::Foreground)
                .fixed_pos(host.rect.left_bottom() + egui::vec2(0.0, 2.0))
                .show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_min_width(host.rect.width().max(300.0));
                        ui.weak(format!("Tagged hosts ({})", self.settings.keepass_tag));
                        for (i, session) in matches.iter().enumerate() {
                            let user = if session.user.is_empty() {
                                String::new()
                            } else {
                                format!("{}@", session.user)
                            };
                            let port = if session.port == 22 {
                                String::new()
                            } else {
                                format!(":{}", session.port)
                            };
                            let text = format!("{}    {user}{}{port}", session.name, session.host);
                            let row = ui.selectable_label(self.quick_sel == Some(i), text);
                            if row.clicked() {
                                chosen = Some(i);
                            }
                        }
                    });
                });
            self.quick_rect = Some(area.response.rect);
        } else {
            self.quick_rect = None;
        }
        let mut remember: Option<(String, Session)> = None;
        if host.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            if let Some(i) = self.quick_sel.filter(|&i| i < matches.len()) {
                chosen = Some(i);
            } else {
                let text = std::mem::take(&mut self.quick_host);
                match ssh::parse_target(&text).filter(|s| ssh::args(s).is_ok()) {
                    Some(mut session) => {
                        // A single tagged host that fits exactly is used as is.
                        if let [only] = matches.as_slice()
                            && only.host.eq_ignore_ascii_case(&session.host)
                        {
                            session.keepass_entry.clone_from(&only.keepass_entry);
                            if session.user.is_empty() {
                                session.user.clone_from(&only.user);
                            }
                            session.name.clone_from(&only.name);
                        }
                        remember = Some((text.clone(), session.clone()));
                        actions.push(Action::Connect(vec![session]));
                    }
                    None if text.trim().is_empty() => {}
                    None => self.dialog = Some(Dialog::Message(format!("Invalid host: {text}"))),
                }
            }
        }
        if let Some((text, session)) = remember {
            self.quick_used(&text, &session);
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) && had_focus {
            self.quick_sel = None;
        }
        if let Some(i) = chosen
            && let Some(session) = matches.into_iter().nth(i)
        {
            self.quick_host.clear();
            self.quick_sel = None;
            actions.push(Action::Connect(vec![session]));
        }
        if self.keepass.is_none()
            && !self.settings.keepass_database.is_empty()
            && !self.quick_host.trim().is_empty()
            && had_focus
        {
            host.on_hover_text(crate::lang::tr(
                "Unlock KeePass (Options) to see tagged hosts here.",
            ));
        }
    }

    /// The names of the tabs. Tabs of one session get 1, 2, 3, ... after the name.
    fn tab_labels(&self) -> Vec<String> {
        self.tabs
            .iter()
            .map(|t| {
                let title = t.title();
                let same = self.tabs.iter().filter(|o| o.title() == title).count();
                if same > 1 {
                    format!("{title} {}", t.number)
                } else {
                    title
                }
            })
            .collect()
    }

    /// What the tab bar shows, in order: the tabs, and the label of each tab
    /// group before its tabs. A folded group hides its tabs, except the one
    /// in use.
    fn tab_items(&self) -> Vec<TabItem> {
        let mut items = Vec::new();
        let mut seen: Vec<u64> = Vec::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            let Some(group) = tab.group else {
                items.push(TabItem::Tab(i));
                continue;
            };
            if !seen.contains(&group) {
                seen.push(group);
                let count = self.tabs.iter().filter(|t| t.group == Some(group)).count();
                items.push(TabItem::Group(group, count));
            }
            let folded = self.tab_groups.iter().any(|g| g.id == group && g.collapsed);
            if !folded {
                items.push(TabItem::Tab(i));
            }
        }
        // A group being picked for that has no tab yet.
        if let Some(group) = self.picking
            && !seen.contains(&group)
        {
            items.push(TabItem::Group(group, 0));
        }
        items
    }
    /// The saved session a tab was opened from.
    fn saved_index(&self, session: &Session) -> Option<usize> {
        self.store
            .sessions
            .iter()
            .position(|s| s.name == session.name && s.host == session.host)
    }

    /// Gives new colours to a tab's session (or a saved session) and to every
    /// open tab of it. Saved sessions keep them.
    pub fn set_style(&mut self, target: &ColorTarget, style: TabStyle) {
        let key = match target {
            ColorTarget::Tab(id) => self
                .tabs
                .iter()
                .find(|t| t.id == *id)
                .map(|t| (t.session.name.clone(), t.session.host.clone())),
            ColorTarget::Session(i) => self
                .store
                .sessions
                .get(*i)
                .map(|s| (s.name.clone(), s.host.clone())),
            ColorTarget::Group(folder) => {
                self.store.set_group_style(folder, style);
                self.save();
                return;
            }
        };
        let Some((name, host)) = key else {
            return;
        };
        for tab in &mut self.tabs {
            if tab.session.name == name && tab.session.host == host {
                tab.session.style = style.clone();
            }
        }
        if let Some(saved) = self
            .store
            .sessions
            .iter_mut()
            .find(|s| s.name == name && s.host == host)
        {
            saved.style = style;
            self.save();
        }
    }

    /// After a session was changed in its properties, its open tabs take the
    /// new colours and group.
    pub fn session_changed(&mut self, old: &Session, new: &Session) {
        for tab in &mut self.tabs {
            if tab.session.name == old.name && tab.session.host == old.host {
                tab.session.style = new.style.clone();
                tab.session.folder = new.folder.clone();
            }
        }
    }

    /// Groups as submenus and the sessions in them as entries.
    fn quick_menu(
        &self,
        ui: &mut egui::Ui,
        parent: &str,
        folders: &[String],
        actions: &mut Vec<Action>,
    ) {
        for folder in folders {
            let (up, name) = match folder.rsplit_once('/') {
                Some((up, name)) => (up, name),
                None => ("", folder.as_str()),
            };
            if up != parent {
                continue;
            }
            ui.menu_button(name, |ui| {
                self.quick_menu(ui, folder, folders, actions);
            });
        }
        for session in self.store.sessions.iter().filter(|s| s.folder == parent) {
            if ui.button(&session.name).clicked() {
                actions.push(Action::Connect(vec![session.clone()]));
                ui.close();
            }
        }
    }

    /// The tabs, and a list of all of them for when they do not fit.
    fn tab_bar(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let mut pick = None;
        let labels = self.tab_labels();
        let vertical = self.settings.tab_bar.is_vertical();
        let mut head = |this: &mut Self, ui: &mut egui::Ui, actions: &mut Vec<Action>| {
            if !this.show_manager {
                // The session list is hidden: a small menu connects quickly.
                let folders = this.store.all_folders();
                ui.menu_button(egui::RichText::new("Sessions").size(12.0), |ui| {
                    ui.set_min_width(180.0);
                    egui::ScrollArea::vertical()
                        .max_height(420.0)
                        .show(ui, |ui| {
                            if this.store.sessions.is_empty() {
                                ui.weak(crate::lang::tr("No sessions yet"));
                            }
                            this.quick_menu(ui, "", &folders, actions);
                        });
                })
                .response
                .on_hover_text(crate::lang::tr("Connect to a session"));
            }
            ui.menu_button(egui::RichText::new("▼").size(9.0), |ui| {
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for (i, label) in labels.iter().enumerate() {
                            if ui.selectable_label(i == this.active, label).clicked() {
                                pick = Some(i);
                                ui.close();
                            }
                        }
                    });
                if this.tabs.is_empty() {
                    ui.weak(crate::lang::tr("No tabs"));
                } else {
                    ui.separator();
                    if crate::iconset::button(ui, "Close All Tabs", "Close All Tabs", true)
                        .clicked()
                    {
                        actions.push(Action::CloseTabs(this.tabs.iter().map(|t| t.id).collect()));
                        ui.close();
                    }
                }
                ui.separator();
                this.manager_side_menu(ui, actions);
            });
        };
        if vertical {
            ui.horizontal(|ui| head(self, ui, actions));
            ui.add_space(2.0);
            self.tab_strip(ui, actions, &labels);
        } else {
            ui.horizontal(|ui| {
                head(self, ui, actions);
                self.tab_strip(ui, actions, &labels);
            });
        }
        if let Some(i) = pick {
            self.active = i;
            self.focus_terminal = true;
        }
    }

    /// Where the tab bar and the Session Manager are.
    fn tab_bar_menu(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        crate::iconset::submenu(ui, "Tab Bar Position", "Tab Bar Position", |ui| {
            for side in Side::ALL {
                let mut on = self.settings.tab_bar == side;
                if crate::iconset::toggle(ui, side.name(), side.name(), &mut on).clicked() {
                    actions.push(Action::TabBar(side));
                    ui.close();
                }
            }
        });
        self.manager_side_menu(ui, actions);
    }

    /// Which side of the window the Session Manager is on.
    fn manager_side_menu(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        crate::iconset::submenu(ui, "Session Manager Side", "Session Manager Side", |ui| {
            for (right, name) in [(false, "Left"), (true, "Right")] {
                let mut on = self.settings.manager_right == right;
                if crate::iconset::toggle(ui, name, name, &mut on).clicked() {
                    actions.push(Action::ManagerRight(right));
                    ui.close();
                }
            }
        });
    }

    fn tab_strip(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>, labels: &[String]) {
        let side = self.settings.tab_bar;
        let vertical = side.is_vertical();
        let picking = self.picking;
        if picking.is_some()
            && ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Enter)
                    || i.consume_key(Modifiers::NONE, Key::Escape)
            })
        {
            actions.push(Action::TabGroup(GroupCmd::DonePicking));
        }
        // The wheel scrolls the tabs sideways, and a tab that is chosen (or opened)
        // is brought into view.
        let wheel = if !vertical && ui.rect_contains_pointer(ui.max_rect()) {
            ui.input(|i| i.smooth_scroll_delta.y)
        } else {
            0.0
        };
        let seen_id = ui.make_persistent_id("tabs seen");
        let seen = (self.active, self.tabs.len());
        let changed = ui.data_mut(|d| d.get_temp::<(usize, usize)>(seen_id)) != Some(seen);
        ui.data_mut(|d| d.insert_temp(seen_id, seen));

        // Arrow buttons appear when the tabs do not fit.
        let layout_id = ui.make_persistent_id("tabs layout");
        let (overflow, offset) = ui
            .data_mut(|d| d.get_temp::<(bool, f32)>(layout_id))
            .unwrap_or((false, 0.0));
        let mut jump = None;
        if overflow && !vertical {
            if ui
                .add(egui::Button::new("<").frame(false).small())
                .on_hover_text(crate::lang::tr("Scroll tabs left"))
                .clicked()
            {
                jump = Some((offset - 240.0).max(0.0));
            }
            if ui
                .add(egui::Button::new(">").frame(false).small())
                .on_hover_text(crate::lang::tr("Scroll tabs right"))
                .clicked()
            {
                jump = Some(offset + 240.0);
            }
        }

        let ids: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        let groups = self.tab_groups.clone();
        let group_of = |g: Option<u64>| g.and_then(|g| groups.iter().find(|x| x.id == g));
        let default_tab = crate::tabcolor::parse(&self.settings.tab_color);
        let size = self.settings.tab_size.clamp(0.7, 1.8);
        let colors: Vec<Option<Color32>> = self
            .tabs
            .iter()
            .map(|t| {
                // A tab in a tab group shows the group's colour; the saved
                // colour of its session stays as it is.
                group_of(t.group)
                    .map(|g| g.color)
                    .or_else(|| crate::tabcolor::tab_color(&self.store.style_of(&t.session)))
                    .or(default_tab)
            })
            .collect();
        let items = self.tab_items();
        let dragging = egui::DragAndDrop::payload::<DraggedTab>(ui.ctx()).map(|d| d.0);
        // Where each entry was drawn, for dropping a dragged tab.
        let mut slots: Vec<(Slot, egui::Rect)> = Vec::new();

        let mut area = if vertical {
            egui::ScrollArea::vertical().auto_shrink([false, false])
        } else {
            egui::ScrollArea::horizontal()
        }
        .scroll_bar_visibility(if vertical {
            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
        } else {
            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
        });
        if let Some(x) = jump {
            area = area.horizontal_scroll_offset(x);
        }
        let out = area.show(ui, |ui| {
            if wheel != 0.0 {
                ui.scroll_with_delta(egui::vec2(wheel, 0.0));
            }
            let body = |ui: &mut egui::Ui| {
                ui.spacing_mut().item_spacing = if vertical {
                    egui::vec2(4.0, 2.0)
                } else {
                    egui::vec2(2.0, 2.0)
                };
                // Tab size: the text and the room around it grow together.
                for id in [egui::TextStyle::Body, egui::TextStyle::Button] {
                    if let Some(f) = ui.style_mut().text_styles.get_mut(&id) {
                        f.size *= size;
                    }
                }
                let pad_y = (4.0 * size).round() as i8;
                let pad_x = (9.0 * size).round() as i8;
                let visuals = ui.visuals().clone();
                let radius = match side {
                    Side::Top => egui::CornerRadius {
                        nw: 5,
                        ne: 5,
                        sw: 0,
                        se: 0,
                    },
                    Side::Bottom => egui::CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 5,
                        se: 5,
                    },
                    Side::Left | Side::Right => egui::CornerRadius::same(4),
                };
                let full = ui.available_width();
                // Where each open group stands, for the line under it.
                let mut spans: Vec<(u64, egui::Rect)> = Vec::new();
                if let Some(g) = picking.and_then(|p| groups.iter().find(|g| g.id == p)) {
                    let note = ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(format!("✔ {}", crate::lang::tr("Done")))
                                    .strong()
                                    .color(crate::tabcolor::text_on(g.color)),
                            )
                            .fill(g.color)
                            .corner_radius(8),
                        )
                        .on_hover_text(format!(
                            "{}\n{}",
                            crate::lang::tr(
                                "Click tabs to put them into the group or take them out."
                            ),
                            crate::lang::tr("Done (or Enter) finishes the group.")
                        ));
                    if note.clicked() {
                        actions.push(Action::TabGroup(GroupCmd::DonePicking));
                    }
                    if !vertical {
                        ui.weak(format!("{} {}", crate::lang::tr("Click tabs for"), g.name));
                    }
                }
                for item in &items {
                    let i = match item {
                        TabItem::Tab(i) => *i,
                        TabItem::Group(group, count) => {
                            let Some(g) = groups.iter().find(|g| g.id == *group) else {
                                continue;
                            };
                            let picked = picking == Some(g.id);
                            let arrow = if g.collapsed && !picked { "▶" } else { "▼" };
                            let fg = crate::tabcolor::text_on(g.color);
                            let text = if g.collapsed || picked {
                                format!("{arrow} {} ({count})", g.name)
                            } else {
                                format!("{arrow} {}", g.name)
                            };
                            // A folded group that holds the tab in use is outlined.
                            let holds_active = self
                                .tabs
                                .get(self.active)
                                .is_some_and(|t| t.group == Some(g.id));
                            // The label is a block like a tab: same height and
                            // shape, in the colour of the group, standing right
                            // before the tabs of the group.
                            let back = ui.painter().add(egui::Shape::Noop);
                            let block = egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                                .show(ui, |ui| {
                                    // As tall as the tabs, which hold a dot and a close button.
                                    if vertical {
                                        ui.set_width(ui.available_width());
                                    }
                                    // Centered in the height of a tab, also in the list.
                                    ui.horizontal(|ui| {
                                        ui.set_min_height(22.0 + (size - 1.0) * 8.0);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(shorten(&text, 30))
                                                    .strong()
                                                    .color(fg),
                                            )
                                            .selectable(false),
                                        );
                                    });
                                });
                            let rect = block.response.rect;
                            let label = ui.interact(
                                rect,
                                ui.make_persistent_id(("group label", g.id)),
                                Sense::click(),
                            );
                            let fill = if label.hovered() {
                                g.color.lerp_to_gamma(Color32::WHITE, 0.18)
                            } else {
                                g.color
                            };
                            ui.painter()
                                .set(back, egui::Shape::rect_filled(rect, radius, fill));
                            if g.collapsed && holds_active {
                                ui.painter().rect_stroke(
                                    rect.shrink(1.0),
                                    radius,
                                    egui::Stroke::new(2.0, visuals.strong_text_color()),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let label = label.on_hover_text(format!(
                                "{} ({count})\n{}",
                                g.name,
                                crate::lang::tr("Click to fold or unfold the group")
                            ));
                            slots.push((Slot::Label(g.id), label.rect));
                            if !g.collapsed {
                                spans.push((g.id, rect));
                            }
                            if label.clicked() {
                                actions.push(Action::TabGroup(if picked {
                                    GroupCmd::DonePicking
                                } else {
                                    GroupCmd::Toggle(g.id)
                                }));
                            }
                            let members: Vec<u64> = self
                                .tabs
                                .iter()
                                .filter(|t| t.group == Some(g.id))
                                .map(|t| t.id)
                                .collect();
                            label.context_menu(|ui| {
                                if crate::iconset::button(ui, "Rename Tab", "Name and Color…", true)
                                    .clicked()
                                {
                                    actions.push(Action::TabGroup(GroupCmd::Edit(g.id)));
                                    ui.close();
                                }
                                if let Some(color) = color_dots(ui, g.color) {
                                    actions.push(Action::TabGroup(GroupCmd::SetColor(g.id, color)));
                                }
                                ui.separator();
                                if crate::iconset::button(ui, "Ungroup", "Ungroup", true)
                                    .on_hover_text(crate::lang::tr("The tabs stay open"))
                                    .clicked()
                                {
                                    actions.push(Action::TabGroup(GroupCmd::Ungroup(g.id)));
                                    ui.close();
                                }
                                if crate::iconset::button(
                                    ui,
                                    "Close Tabs of the Group",
                                    "Close Group",
                                    true,
                                )
                                .clicked()
                                {
                                    actions.push(Action::CloseTabs(members.clone()));
                                    ui.close();
                                }
                            });
                            continue;
                        }
                    };
                    let tab = &self.tabs[i];
                    let current = i == self.active;
                    let color = colors[i];
                    let group = group_of(tab.group);
                    // A coloured tab keeps its colour; the ones in the
                    // background are a little paler.
                    let rest_fill = color.map(|c| {
                        if current {
                            c
                        } else {
                            c.lerp_to_gamma(visuals.faint_bg_color, 0.35)
                        }
                    });
                    // Tabs of a group stand a little in from its label.
                    let indent = if vertical && group.is_some() {
                        10.0
                    } else {
                        0.0
                    };
                    if indent > 0.0 {
                        ui.add_space(0.0);
                    }
                    // Painted under the tab once its size and hover are known.
                    let back = ui.painter().add(egui::Shape::Noop);
                    let row = |ui: &mut egui::Ui| {
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(pad_x, pad_y))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if vertical {
                                        ui.set_width(ui.available_width());
                                    }
                                    let (dot, _) = ui.allocate_exact_size(
                                        egui::vec2(8.0, 16.0 * size),
                                        Sense::hover(),
                                    );
                                    ui.painter()
                                        .circle_filled(dot.center(), 3.5, tab.status().0);
                                    // On a coloured tab the dot gets a ring, so
                                    // that a green one shows on green.
                                    if let Some(fill) = rest_fill {
                                        ui.painter().circle_stroke(
                                            dot.center(),
                                            4.0,
                                            egui::Stroke::new(
                                                1.0,
                                                crate::tabcolor::text_on(fill).gamma_multiply(0.8),
                                            ),
                                        );
                                    }
                                    let max = if vertical {
                                        (((full - indent - 60.0) / 7.5) as usize).max(6)
                                    } else {
                                        24
                                    };
                                    // While picking, a tick marks the tabs of the group.
                                    let tick = if picking.is_some() && picking == tab.group {
                                        "✔ "
                                    } else {
                                        ""
                                    };
                                    let mut text = egui::RichText::new(format!(
                                        "{tick}{}",
                                        shorten(&labels[i], max)
                                    ));
                                    if let Some(fill) = rest_fill {
                                        text = text.color(crate::tabcolor::text_on(fill));
                                        if current {
                                            text = text.strong();
                                        }
                                    } else if current {
                                        text = text.strong();
                                    } else {
                                        text = text.color(visuals.weak_text_color());
                                    }
                                    let title = ui.add(
                                        egui::Label::new(text)
                                            .selectable(false)
                                            .sense(Sense::click_and_drag()),
                                    );
                                    let close_button = egui::Button::new(
                                        egui::RichText::new("×").size(14.0 * size),
                                    )
                                    .frame(false)
                                    .small();
                                    let close = if vertical {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| ui.add(close_button),
                                        )
                                        .inner
                                    } else {
                                        ui.add(close_button)
                                    };
                                    (title, close)
                                })
                                .inner
                            })
                    };
                    let frame = if indent > 0.0 {
                        ui.horizontal(|ui| {
                            ui.add_space(indent - ui.spacing().item_spacing.x);
                            row(ui)
                        })
                        .inner
                    } else {
                        row(ui)
                    };
                    let (title, close) = frame.inner;
                    let rect = frame.response.rect;
                    let hovered = ui
                        .input(|i| i.pointer.hover_pos())
                        .is_some_and(|p| rect.contains(p));
                    let fill = if let Some(fill) = rest_fill {
                        if hovered && !current {
                            color.unwrap_or(fill)
                        } else {
                            fill
                        }
                    } else if current {
                        visuals.panel_fill
                    } else if hovered {
                        visuals.widgets.hovered.weak_bg_fill
                    } else {
                        visuals.faint_bg_color
                    };
                    ui.painter()
                        .set(back, egui::Shape::rect_filled(rect, radius, fill));
                    if dragging == Some(tab.id) {
                        ui.painter().rect_stroke(
                            rect.shrink(1.0),
                            radius,
                            egui::Stroke::new(1.5, visuals.selection.bg_fill),
                            egui::StrokeKind::Inside,
                        );
                    }
                    // The tab in use is marked on the edge away from the terminal.
                    let edge = |width: f32| match side {
                        Side::Top => egui::Rect::from_min_size(
                            rect.left_top(),
                            egui::vec2(rect.width(), width),
                        ),
                        Side::Bottom => egui::Rect::from_min_max(
                            egui::pos2(rect.left(), rect.bottom() - width),
                            rect.right_bottom(),
                        ),
                        Side::Left => egui::Rect::from_min_size(
                            rect.left_top(),
                            egui::vec2(width, rect.height()),
                        ),
                        Side::Right => egui::Rect::from_min_max(
                            egui::pos2(rect.right() - width, rect.top()),
                            rect.right_bottom(),
                        ),
                    };
                    if current {
                        ui.painter()
                            .rect_filled(edge(2.0), radius, visuals.selection.bg_fill);
                    }
                    if let Some(span) = spans.iter_mut().find(|x| Some(x.0) == tab.group) {
                        span.1 = span.1.union(rect);
                    }
                    slots.push((Slot::Tab(tab.id, tab.group), rect));
                    if current && changed {
                        ui.scroll_to_rect(rect, None);
                    }
                    title.dnd_set_drag_payload(DraggedTab(tab.id));
                    // Only the title selects: a click area over the whole tab
                    // would lie on top of the close button.
                    if picking.is_some() && title.clicked() {
                        actions.push(Action::TabGroup(GroupCmd::Pick(tab.id)));
                    } else if title.clicked() || title.secondary_clicked() || title.drag_started() {
                        self.active = i;
                        self.focus_terminal = true;
                    }
                    if title.middle_clicked() || close.clicked() {
                        actions.push(Action::CloseTab(tab.id));
                    }
                    let title = title.on_hover_text(format!(
                        "{}\n{}",
                        labels[i],
                        session_detail(&tab.session)
                    ));
                    title.context_menu(|ui| {
                        if crate::iconset::button(ui, "Close Tab", "Close Tab", true).clicked() {
                            actions.push(Action::CloseTab(tab.id));
                            ui.close();
                        }
                        if crate::iconset::button(
                            ui,
                            "Close Other Tabs",
                            "Close Other Tabs",
                            ids.len() > 1,
                        )
                        .clicked()
                        {
                            actions.push(Action::CloseTabs(
                                ids.iter().copied().filter(|id| *id != tab.id).collect(),
                            ));
                            ui.close();
                        }
                        if crate::iconset::button(
                            ui,
                            "Close Tabs to the Right",
                            "Close Tabs to the Right",
                            i + 1 < ids.len(),
                        )
                        .clicked()
                        {
                            actions.push(Action::CloseTabs(ids[i + 1..].to_vec()));
                            ui.close();
                        }
                        if crate::iconset::button(ui, "Close All Tabs", "Close All Tabs", true)
                            .clicked()
                        {
                            actions.push(Action::CloseTabs(ids.clone()));
                            ui.close();
                        }
                        ui.separator();
                        if crate::iconset::button(ui, "New Tab", "New Tab (same session)", true)
                            .clicked()
                        {
                            actions.push(match tab.content {
                                Content::Files(_) => Action::Files(tab.session.clone()),
                                _ => Action::Connect(vec![tab.session.clone()]),
                            });
                            ui.close();
                        }
                        if crate::iconset::button(ui, "Reconnect", "Reconnect", true).clicked() {
                            actions.push(Action::Reconnect);
                            ui.close();
                        }
                        if crate::iconset::button(ui, "Connection Log", "Connection Log…", true)
                            .clicked()
                        {
                            actions.push(Action::ShowLog(tab.id));
                            ui.close();
                        }
                        ui.separator();
                        if crate::iconset::button(ui, "Set Color", "Set Color…", true).clicked() {
                            actions.push(Action::SetColor(ColorTarget::Tab(tab.id)));
                            ui.close();
                        }
                        if !tab.session.folder.is_empty()
                            && crate::iconset::button(ui, "Set Color", "Set Group Color…", true)
                                .on_hover_text(tab.session.folder.clone())
                                .clicked()
                        {
                            actions.push(Action::SetColor(ColorTarget::Group(
                                tab.session.folder.clone(),
                            )));
                            ui.close();
                        }
                        ui.separator();
                        if crate::iconset::button(
                            ui,
                            "Add Tab to New Group",
                            "Add Tab to New Group",
                            true,
                        )
                        .clicked()
                        {
                            actions.push(Action::TabGroup(GroupCmd::New(vec![tab.id])));
                            ui.close();
                        }
                        let others: Vec<&TabGroup> =
                            groups.iter().filter(|g| Some(g.id) != tab.group).collect();
                        if !others.is_empty() {
                            crate::iconset::submenu(
                                ui,
                                "Add Tab to Group",
                                "Add Tab to Group",
                                |ui| {
                                    for g in others {
                                        let (dot, response) = ui
                                            .horizontal(|ui| {
                                                let (dot, _) = ui.allocate_exact_size(
                                                    egui::vec2(12.0, 12.0),
                                                    Sense::hover(),
                                                );
                                                (dot, ui.button(&g.name))
                                            })
                                            .inner;
                                        ui.painter().circle_filled(dot.center(), 5.0, g.color);
                                        if response.clicked() {
                                            actions.push(Action::TabGroup(GroupCmd::Add(
                                                tab.id, g.id,
                                            )));
                                            ui.close();
                                        }
                                    }
                                },
                            );
                        }
                        if let Some(g) = group {
                            if crate::iconset::button(
                                ui,
                                "Remove from Group",
                                "Remove from Group",
                                true,
                            )
                            .clicked()
                            {
                                actions.push(Action::TabGroup(GroupCmd::Remove(tab.id)));
                                ui.close();
                            }
                            if crate::iconset::button(ui, "Rename Tab", "Name and Color…", true)
                                .on_hover_text(g.name.clone())
                                .clicked()
                            {
                                actions.push(Action::TabGroup(GroupCmd::Edit(g.id)));
                                ui.close();
                            }
                        }
                        ui.separator();
                        self.tab_bar_menu(ui, actions);
                    });
                }
                // A thin line in the group's colour joins the label and its tabs.
                for (group, span) in &spans {
                    let Some(g) = groups.iter().find(|g| g.id == *group) else {
                        continue;
                    };
                    let line = match side {
                        Side::Top => egui::Rect::from_min_max(
                            egui::pos2(span.left(), span.bottom() - 2.0),
                            egui::pos2(span.right(), span.bottom()),
                        ),
                        Side::Bottom => egui::Rect::from_min_max(
                            egui::pos2(span.left(), span.top()),
                            egui::pos2(span.right(), span.top() + 2.0),
                        ),
                        Side::Left | Side::Right => egui::Rect::from_min_max(
                            egui::pos2(span.left() - 4.0, span.top()),
                            egui::pos2(span.left() - 2.0, span.bottom()),
                        ),
                    };
                    ui.painter().rect_filled(line, 1.0, g.color);
                }
                let plus = egui::Button::new("+").frame(false);
                let plus = if vertical {
                    ui.add(plus.min_size(egui::vec2(full, 22.0)))
                } else {
                    ui.add(plus)
                };
                if plus
                    .on_hover_text(crate::lang::tr("Quick Connect"))
                    .clicked()
                {
                    actions.push(Action::QuickConnect);
                }
            };
            if vertical {
                ui.vertical(body);
            } else {
                ui.horizontal(body);
            }
        });
        let overflow = !vertical && out.content_size.x > out.inner_rect.width() + 1.0;
        ui.data_mut(|d| d.insert_temp(layout_id, (overflow, out.state.clamped_offset().x)));

        // A tab being dragged: show where it would land, and put it there
        // when it is let go.
        let Some(tab) = dragging else {
            return;
        };
        let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        let strip = out.inner_rect.expand(12.0);
        if !strip.contains(pointer) {
            return;
        }
        let along = |p: egui::Pos2| if vertical { p.y } else { p.x };
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            ui.scope_id().with("tab drop"),
        ));
        let accent = ui.visuals().selection.bg_fill;
        // Onto a label: into that group.
        let own_group = self.tabs.iter().find(|t| t.id == tab).and_then(|t| t.group);
        let label = slots.iter().find_map(|(slot, rect)| match slot {
            Slot::Label(g) if rect.contains(pointer) && own_group != Some(*g) => Some((*g, *rect)),
            _ => None,
        });
        let cmd = if let Some((group, rect)) = label {
            painter.rect_stroke(
                rect.expand(2.0),
                8.0,
                egui::Stroke::new(2.0, accent),
                egui::StrokeKind::Outside,
            );
            GroupCmd::Add(tab, group)
        } else {
            let gap = slots
                .iter()
                .filter(|(_, r)| along(r.center()) < along(pointer))
                .count();
            let line_at = if gap == 0 {
                slots.first().map(|(_, r)| along(r.min) - 1.0)
            } else {
                slots.get(gap - 1).map(|(_, r)| along(r.max) + 1.0)
            };
            if let Some(at) = line_at {
                let cross = slots
                    .get(gap.min(slots.len().saturating_sub(1)))
                    .map(|(_, r)| *r)
                    .unwrap_or(out.inner_rect);
                let line = if vertical {
                    egui::Rect::from_min_max(
                        egui::pos2(cross.left() - 2.0, at - 1.5),
                        egui::pos2(cross.right() + 2.0, at + 1.5),
                    )
                } else {
                    egui::Rect::from_min_max(
                        egui::pos2(at - 1.5, cross.top() - 2.0),
                        egui::pos2(at + 1.5, cross.bottom() + 2.0),
                    )
                };
                painter.rect_filled(line, 1.5, accent);
            }
            let only: Vec<Slot> = slots.iter().map(|(s, _)| *s).collect();
            let (before, group) = crate::tabgroups::drop_target(&only, tab, gap);
            GroupCmd::Move { tab, before, group }
        };
        if ui.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(ui.ctx());
            actions.push(Action::TabGroup(cmd));
        }
    }
    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let Some(tab) = self.tabs.get(self.active) else {
                ui.label(crate::lang::tr("Ready"));
                return;
            };
            if self.prefix_until.is_some_and(|t| t > std::time::Instant::now()) {
                ui.colored_label(
                    ui.visuals().selection.bg_fill,
                    "prefix:  %  split | \"  split -  arrows/o  move | x  close | z  zoom | c  new | n p  tabs",
                );
                return;
            }
            ui.label(tab.status().1);
            ui.separator();
            let s = &tab.session;
            let at = if s.user.is_empty() { "" } else { "@" };
            if s.is_local() {
                ui.label(crate::lang::tr("Local terminal"));
            } else if s.is_serial() {
                ui.label(format!(
                    "{} {} {}{}{}",
                    s.serial_port,
                    s.baud,
                    s.data_bits,
                    s.parity
                        .chars()
                        .next()
                        .map_or('n', |c| c.to_ascii_uppercase()),
                    s.stop_bits
                ));
            } else {
                ui.label(format!("{}{at}{}:{}", s.user, s.host, s.port));
            }
            if s.legacy_algorithms || self.settings.legacy_ssh {
                ui.separator();
                ui.label(crate::lang::tr("legacy algorithms"));
            }
            if s.x11 {
                ui.separator();
                ui.label("X11");
            }
            if let Some(t) = tab.content.terminal() {
                let size = t.size();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(self.term_type_of(Some(&tab.session)));
                    ui.separator();
                    ui.label(format!("{} Rows, {} Cols", size.rows, size.cols));
                });
            }
        });
    }

    /// The title bar of the Session Manager with its pin and close buttons.
    fn manager_title(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(crate::lang::tr("Sessions"))
                    .size(15.0)
                    .strong(),
            );
            ui.label(
                egui::RichText::new(self.store.sessions.len().to_string())
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
        });
        ui.add_space(4.0);
    }

    /// Paints a chevron pointing left or right.
    fn chevron(ui: &egui::Ui, center: egui::Pos2, left: bool, color: Color32) {
        let d = if left { -1.0 } else { 1.0 };
        let points = vec![
            center + egui::vec2(-2.0 * d, -4.0),
            center + egui::vec2(2.0 * d, 0.0),
            center + egui::vec2(-2.0 * d, 4.0),
        ];
        ui.painter()
            .add(egui::Shape::line(points, egui::Stroke::new(1.6, color)));
    }

    /// The thin strip at the inner edge of the Session Manager: a click folds
    /// it to the narrow rail.
    fn manager_handle(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let response = ui
            .interact(rect, ui.scope_id().with("handle"), Sense::click())
            .on_hover_text(crate::lang::tr("Hide the Session Manager"));
        let visuals = ui.visuals();
        let hovered = response.hovered();
        if hovered {
            ui.painter()
                .rect_filled(rect, 0.0, visuals.widgets.hovered.weak_bg_fill);
        }
        let color = if hovered {
            visuals.strong_text_color()
        } else {
            visuals.weak_text_color().gamma_multiply(0.7)
        };
        // A grip in the middle, with an arrow towards the edge it folds to.
        let mid = rect.center();
        let grip = egui::Rect::from_center_size(mid, egui::vec2(3.0, 36.0));
        ui.painter()
            .rect_filled(grip, 1.5, color.gamma_multiply(0.6));
        if hovered {
            let arrow = mid + egui::vec2(0.0, -30.0);
            Self::chevron(ui, arrow, !self.settings.manager_right, color);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() {
            self.settings.sidebar_pinned = false;
            self.save_settings();
        }
    }

    /// The narrow strip that stands for a folded Session Manager: a click
    /// opens it again.
    fn rail(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let rect = ui.max_rect();
        let response = ui
            .interact(rect, ui.scope_id().with("rail"), Sense::click())
            .on_hover_text(crate::lang::tr("Show the Session Manager"));
        let visuals = ui.visuals().clone();
        let hovered = response.hovered();
        if hovered {
            ui.painter()
                .rect_filled(rect, 0.0, visuals.widgets.hovered.weak_bg_fill);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let color = if hovered {
            visuals.strong_text_color()
        } else {
            visuals.text_color()
        };
        // An arrow at the top, pointing to where it opens.
        let top = egui::pos2(rect.center().x, rect.top() + 16.0);
        ui.painter().circle_filled(
            top,
            9.0,
            if hovered {
                visuals.selection.bg_fill
            } else {
                visuals.widgets.inactive.weak_bg_fill
            },
        );
        Self::chevron(
            ui,
            top,
            self.settings.manager_right,
            if hovered { Color32::WHITE } else { color },
        );
        let galley = ui.painter().layout_no_wrap(
            crate::lang::tr("Sessions"),
            egui::FontId::proportional(13.0),
            color,
        );
        // Text reads from the bottom up.
        let pos = egui::pos2(
            rect.center().x - galley.size().y / 2.0,
            rect.top() + 40.0 + galley.size().x,
        );
        ui.painter().add(
            egui::epaint::TextShape::new(pos, galley, color)
                .with_angle(-std::f32::consts::FRAC_PI_2),
        );
        // New session, just under the words.
        let plus = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, pos.y + 22.0),
            egui::vec2(22.0, 22.0),
        );
        let add = ui
            .interact(plus, ui.scope_id().with("rail new"), Sense::click())
            .on_hover_text(crate::lang::tr("New Session…"));
        ui.painter().text(
            plus.center(),
            egui::Align2::CENTER_CENTER,
            "+",
            egui::FontId::proportional(18.0),
            if add.hovered() {
                visuals.selection.bg_fill
            } else {
                color
            },
        );
        if add.clicked() {
            actions.push(Action::New(String::new()));
        } else if response.clicked() {
            self.settings.sidebar_pinned = true;
            self.save_settings();
        }
    }

    fn central(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let blocked = self.dialog.is_some();
        let grab = !blocked && std::mem::take(&mut self.focus_terminal);
        // Each tab may have colours of its own (its session's or its group's).
        let style = self
            .tabs
            .get(self.active)
            .map(|t| self.store.style_of(&t.session))
            .unwrap_or_default();
        let mut scheme = crate::tabcolor::scheme(&style, &self.settings.scheme);
        scheme.background = scheme
            .background
            .gamma_multiply(f32::from(self.settings.terminal_opacity.clamp(20, 100)) / 100.0);
        let scheme = &scheme;
        let font_size = self.settings.font_size;
        // Everything except a terminal sits on the ordinary panel colour.
        let shell = matches!(
            self.tabs.get(self.active).map(|t| &t.content),
            Some(Content::Shell {
                terminal: Ok(_),
                ..
            }) | Some(Content::Split(_))
        );
        if !shell {
            ui.painter()
                .rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
        }
        let Some(tab) = self.tabs.get_mut(self.active) else {
            ui.centered_and_justified(|ui| {
                ui.weak(crate::lang::tr(
                    "Double-click a session, or use Quick Connect.",
                ));
            });
            return;
        };
        let id = tab.id;
        let mut menu = None;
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
                menu = output.menu;
            }
            Content::Shell {
                terminal: Err(error),
                ..
            } => {
                ui.colored_label(ui.visuals().error_fg_color, error.as_str());
                ui.label(crate::lang::tr(
                    "tabterm uses the system OpenSSH client (`ssh`).",
                ));
            }
            Content::Split(panes) => {
                let shown = panes.show(ui, font_size, scheme, grab, blocked);
                if let Some(text) = shown.confirm_paste {
                    self.dialog = Some(Dialog::Paste { tab: id, text });
                }
                menu = shown.menu;
            }
            Content::Files(files) => {
                files.set_external(
                    &self.settings.sftp_editor,
                    &self.settings.sftp_editor_extensions,
                );
                let event = ui.push_id(id, |ui| files.show(ui, !blocked)).inner;
                match event {
                    Some(ViewEvent::Terminal) => {
                        actions.push(Action::Connect(vec![tab.session.clone()]));
                    }
                    Some(ViewEvent::Sudo { password, retry }) => {
                        actions.push(Action::SftpSudo(password, retry));
                    }
                    None => {}
                }
            }
        }
        match menu {
            Some(view::Menu::Split(side)) => actions.push(Action::Pane(PaneCmd::Split(side))),
            Some(view::Menu::ClosePane) => actions.push(Action::Pane(PaneCmd::Close)),
            Some(view::Menu::Rename) => actions.push(Action::Rename(id)),
            Some(view::Menu::Settings) => actions.push(Action::SessionSettings(id)),
            Some(view::Menu::Paste) => {
                self.focus_terminal = true;
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            }
            Some(view::Menu::Reconnect) => actions.push(Action::Reconnect),
            Some(view::Menu::Log) => actions.push(Action::ShowLog(id)),
            Some(view::Menu::Color) => actions.push(Action::SetColor(ColorTarget::Tab(id))),
            None => {}
        }
    }

    /// Tray icon: its menu, and hiding the window into it.
    fn tray_tick(&mut self, ctx: &egui::Context) {
        if self.tray.is_none() {
            return;
        }
        if crate::tray::take_lock() {
            self.lock_screen();
        }
        if crate::tray::take_quit() {
            self.quit_from_tray = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let (closing, minimized) = ctx.input(|i| {
            let v = i.viewport();
            (v.close_requested(), v.minimized == Some(true))
        });
        if closing && self.settings.tray_close && !self.quit_from_tray {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            crate::tray::hide_window();
        } else if minimized && self.settings.tray_minimize {
            crate::tray::hide_window();
        }
        if closing {
            self.quit_from_tray = false;
        }
    }

    /// Locks the screen when it has been idle for the time set in Options.
    fn watch_idle(&mut self, ctx: &egui::Context) {
        let active = ctx.input(|i| {
            !i.events.is_empty()
                || i.pointer.delta() != egui::Vec2::ZERO
                || i.smooth_scroll_delta != egui::Vec2::ZERO
        });
        if active || self.screen_lock.is_some() {
            self.last_input = std::time::Instant::now();
        }
        let minutes = self.settings.lock_minutes;
        if minutes == 0 || self.vault.is_none() || self.screen_lock.is_some() {
            return;
        }
        let limit = std::time::Duration::from_secs(u64::from(minutes) * 60);
        let idle = self.last_input.elapsed();
        if idle >= limit {
            self.lock_screen();
        } else {
            ctx.request_repaint_after(limit - idle);
        }
    }

    /// Hides the tabs behind the master password. Connections keep running.
    pub fn lock_screen(&mut self) {
        if self.vault.is_none() {
            self.dialog = Some(Dialog::Message(
                "Set a master password first (Options > Session > Master Password): \
                 it is what unlocks tabterm again."
                    .into(),
            ));
            return;
        }
        self.dialog = None;
        crate::audit::log("screen locked", "");
        self.screen_lock = Some(ScreenLock::default());
    }

    fn lock_screen_ui(&mut self, ui: &mut egui::Ui) {
        let (Some(lock), Some(vault)) = (&mut self.screen_lock, &self.vault) else {
            self.screen_lock = None;
            return;
        };
        let mut open = false;
        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() / 3.0);
                ui.heading(crate::lang::tr("tabterm is locked"));
                ui.label(crate::lang::tr(
                    "Your connections are still running. Enter the master password.",
                ));
                let field = ui.add(
                    egui::TextEdit::singleline(&mut *lock.password)
                        .password(true)
                        .desired_width(260.0),
                );
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if ui.memory(|m| m.focused().is_none()) && !enter {
                    field.request_focus();
                }
                if !lock.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &lock.error);
                }
                if ui.button(crate::lang::tr("Unlock")).clicked() || enter {
                    if vault.matches(&lock.password) {
                        open = true;
                    } else {
                        lock.error = "The password is wrong.".into();
                        lock.password = Zeroizing::default();
                    }
                }
            });
        });
        if open {
            crate::audit::log("screen unlocked", "");
            self.screen_lock = None;
            self.focus_terminal = true;
            ui.ctx().request_repaint();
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
                ui.heading(crate::lang::tr("tabterm is locked"));
                ui.label(crate::lang::tr("Enter the master password."));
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
                if ui.button(crate::lang::tr("Unlock")).clicked() || enter {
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
            let password = std::mem::take(&mut self.locked.as_mut().unwrap().password);
            self.set_master(Some(&password));
            self.store = store;
            self.vault = Some(vault);
            self.locked = None;
            ui.ctx().request_repaint();
        }
    }

    /// tmux style: the prefix key, then one key.
    ///
    /// `%` and `"` split, arrows and `o` move, `x` closes, `z` zooms, `c` opens a
    /// local terminal, `n` and `p` change tab, the prefix again sends it on.
    fn pane_keys(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        use egui::Event;
        let Some((key, byte)) = (match self.settings.pane_prefix.as_str() {
            "ctrl+b" => Some((Key::B, 0x02u8)),
            "ctrl+a" => Some((Key::A, 0x01)),
            "ctrl+space" => Some((Key::Space, 0x00)),
            _ => None,
        }) else {
            self.prefix_until = None;
            return;
        };
        let has_terminal = self
            .tabs
            .get(self.active)
            .is_some_and(|t| !matches!(t.content, Content::Files(_)));
        if !has_terminal {
            self.prefix_until = None;
            return;
        }
        let now = std::time::Instant::now();
        let armed = self.prefix_until.is_some_and(|t| t > now);
        if !armed {
            self.prefix_until = None;
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, key)) {
                self.prefix_until = Some(now + std::time::Duration::from_secs(3));
                ctx.request_repaint_after(std::time::Duration::from_secs(3));
            }
            return;
        }
        // Take the keys that come now, so that they do not reach the program.
        let events: Vec<Event> = ctx.input_mut(|i| {
            let (keys, rest) = std::mem::take(&mut i.events)
                .into_iter()
                .partition(|e| matches!(e, Event::Key { .. } | Event::Text(_)));
            i.events = rest;
            keys
        });
        for event in events {
            let command = match &event {
                Event::Key {
                    key: k,
                    pressed: true,
                    modifiers,
                    ..
                } => match k {
                    _ if *k == key && modifiers.ctrl => {
                        if let Some(t) = self
                            .tabs
                            .get(self.active)
                            .and_then(|t| t.content.terminal())
                        {
                            t.send(vec![byte]);
                        }
                        Some(None)
                    }
                    Key::ArrowLeft => Some(Some(PaneCmd::Go(Dir::Left))),
                    Key::ArrowRight => Some(Some(PaneCmd::Go(Dir::Right))),
                    Key::ArrowUp => Some(Some(PaneCmd::Go(Dir::Up))),
                    Key::ArrowDown => Some(Some(PaneCmd::Go(Dir::Down))),
                    Key::Escape => Some(None),
                    _ => None,
                },
                Event::Text(text) => match text.as_str() {
                    "%" => Some(Some(PaneCmd::Split(true))),
                    "\"" => Some(Some(PaneCmd::Split(false))),
                    "o" => Some(Some(PaneCmd::Next)),
                    "x" => Some(Some(PaneCmd::Close)),
                    "z" => Some(Some(PaneCmd::Zoom)),
                    "c" => {
                        actions.push(Action::LocalTerminal);
                        Some(None)
                    }
                    "n" | "p" => {
                        let n = self.tabs.len();
                        if n > 0 {
                            self.active = (self.active + if text == "n" { 1 } else { n - 1 }) % n;
                        }
                        Some(None)
                    }
                    d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                        let at = usize::from(d.as_bytes()[0] - b'0');
                        // Like tmux windows: 1 is the first tab.
                        if at >= 1 && at <= self.tabs.len() {
                            self.active = at - 1;
                        }
                        Some(None)
                    }
                    _ => Some(None),
                },
                _ => None,
            };
            if let Some(command) = command {
                self.prefix_until = None;
                if let Some(command) = command {
                    actions.push(Action::Pane(command));
                }
                self.focus_terminal = true;
                break;
            }
        }
    }

    /// Shortcuts that must not reach the remote shell.
    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.dialog.is_some() {
            return;
        }
        self.pane_keys(ctx, actions);
        let mut list: Vec<(&'static str, keybind::Combo)> =
            ["new_local", "lock", "close_tab", "next_tab", "prev_tab"]
                .into_iter()
                .filter_map(|id| keybind::combo(&self.settings.keys, id).map(|c| (id, c)))
                .collect();
        keybind::by_weight(&mut list);
        let (mut previous, mut next, mut close) = (false, false, false);
        for (id, combo) in list {
            if ctx.input_mut(|i| i.consume_key(combo.modifiers(), combo.key)) {
                match id {
                    "new_local" => actions.push(Action::LocalTerminal),
                    "lock" => actions.push(Action::Lock),
                    "close_tab" => close = true,
                    "next_tab" => next = true,
                    _ => previous = true,
                }
            }
        }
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
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::audit::log("exit", "");
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        // See-through only when the terminal is meant to be; otherwise the
        // window is as solid as any other.
        if self.settings.terminal_opacity < 100 {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.locked.is_some() {
            self.unlock_screen(ui);
            return;
        }
        // The terminal view reads its copy and paste keys from here.
        let view_keys = keybind::ViewKeys {
            copy: keybind::combo(&self.settings.keys, "copy"),
            paste: keybind::combo(&self.settings.keys, "paste"),
            right_paste: self.settings.right_click_paste,
            plain_paste: self.settings.plain_paste,
            paste_delay: self.settings.paste_delay_ms,
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, view_keys));
        let menu_icons = crate::iconset::MenuIcons {
            dir: crate::icons::dir_of(&self.path),
            style: self.settings.icon_style.clone(),
            map: self.settings.menu_icons.clone(),
            size: self.settings.icon_size.clone(),
        };
        ctx.data_mut(|d| d.insert_temp(egui::Id::NULL, menu_icons));
        self.watch_idle(&ctx);
        if self.screen_lock.is_some() {
            self.lock_screen_ui(ui);
            return;
        }
        let mut actions = Vec::new();
        self.open_keepass_with_master();
        self.poll_update();
        self.auto_reconnect(&ctx);
        self.anti_idle(&ctx);
        // A program left open for days looks again now and then.
        if self.settings.check_updates
            && self.update_rx.is_none()
            && self.update_last.elapsed() > std::time::Duration::from_secs(6 * 3600)
        {
            self.start_update_check(&ctx);
        }

        // Background tabs must keep receiving transfer results.
        for tab in &mut self.tabs {
            if let Content::Files(files) = &mut tab.content {
                files.poll();
            }
        }
        let layout = match self.tabs.get(self.active) {
            Some(t) => self.settings.keyboard.with_session(
                &t.session.key_backspace,
                &t.session.key_home_end,
                &t.session.key_function,
            ),
            None => self.settings.keyboard,
        };
        crate::keys::set_layout(layout);
        crate::audit::configure(
            &self.settings_dir(),
            self.settings.audit_on,
            self.settings.audit_max_mb,
        );
        self.tray_tick(&ctx);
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
        self.update_banner(ui);
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        let right = self.settings.manager_right;
        let side_panel = |id: &str| {
            if right {
                egui::Panel::right(id)
            } else {
                egui::Panel::left(id)
            }
        };
        if self.show_manager && self.settings.sidebar_pinned {
            let visuals = ui.visuals().clone();
            // A little apart from the panels around it.
            let fill = visuals
                .panel_fill
                .lerp_to_gamma(visuals.faint_bg_color, 0.6);
            side_panel("sessions")
                .resizable(true)
                .default_size(250.0)
                .size_range(170.0..=480.0)
                .frame(
                    egui::Frame::new()
                        .fill(fill)
                        .inner_margin(egui::Margin::symmetric(10, 8)),
                )
                .show(ui, |ui| {
                    self.manager_title(ui);
                    self.manager(ui, &mut actions);
                });
            side_panel("sessions handle")
                .exact_size(10.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(fill))
                .show(ui, |ui| self.manager_handle(ui));
        } else if self.show_manager {
            side_panel("rail")
                .exact_size(30.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(ui.visuals().faint_bg_color))
                .show(ui, |ui| self.rail(ui, &mut actions));
        }
        if !self.tabs.is_empty() {
            let side = self.settings.tab_bar;
            let fill = ui.visuals().extreme_bg_color;
            let frame = |left: i8, right: i8, top: i8, bottom: i8| {
                egui::Frame::new().fill(fill).inner_margin(egui::Margin {
                    left,
                    right,
                    top,
                    bottom,
                })
            };
            let panel = match side {
                Side::Top => egui::Panel::top("tabs").frame(frame(4, 4, 3, 0)),
                Side::Bottom => egui::Panel::bottom("tabs").frame(frame(4, 4, 0, 3)),
                Side::Left => egui::Panel::left("tab list").frame(frame(4, 3, 4, 4)),
                Side::Right => egui::Panel::right("tab list").frame(frame(3, 4, 4, 4)),
            };
            let panel = if side.is_vertical() {
                panel
                    .resizable(true)
                    .default_size(200.0)
                    .size_range(130.0..=420.0)
            } else {
                panel
            };
            panel.show(ui, |ui| self.tab_bar(ui, &mut actions));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| self.central(ui, &mut actions));

        for action in actions {
            self.run(action, &ctx);
        }
        self.dialogs(&ctx);
    }
}
