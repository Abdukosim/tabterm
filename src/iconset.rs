//! The icons of the menus and the toolbar in three styles: thin lines, the
//! Tango set (public domain, see `assets/tango/README.txt`) and a glossy set
//! drawn for tabterm. An icon picked in Options > Icons wins over the style.

use std::path::Path;

use eframe::egui::{self, Color32, Vec2};

/// The styles, as saved in the settings.
pub const STYLES: &[(&str, &str)] = &[("line", "Lines"), ("tango", "Tango"), ("glossy", "Glossy")];

/// The icon folder, the style and the icons picked by hand; the main window
/// keeps it in the egui memory.
#[derive(Clone, Default)]
pub struct MenuIcons {
    pub dir: std::path::PathBuf,
    pub style: String,
    pub map: std::collections::BTreeMap<String, String>,
}

struct Entry {
    /// What the menu entry is called in English, also its key in the settings.
    key: &'static str,
    line: &'static str,
    tango: &'static [u8],
    glossy: Option<&'static str>,
}

const DEFS: &str = "<defs>\
<linearGradient id=\"blue\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#8fc4f5\"/><stop offset=\"1\" stop-color=\"#2f78cf\"/></linearGradient>\
<linearGradient id=\"green\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#9be39b\"/><stop offset=\"1\" stop-color=\"#2f9e44\"/></linearGradient>\
<linearGradient id=\"amber\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#ffe08a\"/><stop offset=\"1\" stop-color=\"#e59a0a\"/></linearGradient>\
<linearGradient id=\"gray\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#e6ecf3\"/><stop offset=\"1\" stop-color=\"#9fb0c4\"/></linearGradient>\
<linearGradient id=\"red\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"#f59a9a\"/><stop offset=\"1\" stop-color=\"#d63c3c\"/></linearGradient>\
</defs>";

macro_rules! tango {
    ($name:literal) => {
        include_bytes!(concat!("../assets/tango/", $name, ".svg"))
    };
}

const ENTRIES: &[Entry] = &[
    Entry {
        key: "New Local Terminal",
        line: r##"<rect x="2" y="3" width="12" height="10" rx="1.5"/><path d="M4.5 6.5l2 1.5-2 1.5M8 10h3"/>"##,
        tango: tango!("utilities-terminal"),
        glossy: Some(
            r##"<rect x="1.5" y="2.5" width="13" height="11" rx="2" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><rect x="2.8" y="4" width="10.4" height="8" rx="1" fill="#1d2733"/><path d="M4.5 6l2 1.6-2 1.6M7.8 9.6h3" stroke="#6be08a" stroke-width="1.1" fill="none" stroke-linecap="round"/>"##,
        ),
    },
    Entry {
        key: "Quick Connect…",
        line: r##"<path d="M9 1.5L4 9h4l-1 5.5L12 7H8z"/>"##,
        tango: tango!("go-jump"),
        glossy: Some(
            r##"<path d="M9.5 1L3.5 9h4l-1 6 6-8.5h-4z" fill="url(#amber)" stroke="#b27208" stroke-width=".8" stroke-linejoin="round"/>"##,
        ),
    },
    Entry {
        key: "New Session…",
        line: r##"<path d="M8 3v10M3 8h10"/>"##,
        tango: tango!("list-add"),
        glossy: Some(
            r##"<circle cx="8" cy="8" r="6.5" fill="url(#green)" stroke="#2a7c3a" stroke-width=".8"/><path d="M8 4.7v6.6M4.7 8h6.6" stroke="#fff" stroke-width="1.8" stroke-linecap="round"/>"##,
        ),
    },
    Entry {
        key: "New Group…",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/>"##,
        tango: tango!("folder-new"),
        glossy: Some(
            r##"<path d="M1.5 4a1 1 0 0 1 1-1h3.2l1.3 1.5h6.5a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/>"##,
        ),
    },
    Entry {
        key: "Import PuTTY Sessions",
        line: r##"<path d="M8 2v8M5 7l3 3 3-3M3 13h10"/>"##,
        tango: tango!("document-open"),
        glossy: Some(
            r##"<rect x="2" y="1.5" width="12" height="13" rx="1.5" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><path d="M8 4v5.5M5.6 7.4L8 9.8l2.4-2.4" stroke="#2f78cf" stroke-width="1.5" fill="none" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.5 12h7" stroke="#5f7691" stroke-width="1"/>"##,
        ),
    },
    Entry {
        key: "Import from ~/.ssh/config",
        line: r##"<path d="M8 2v8M5 7l3 3 3-3M3 13h10"/>"##,
        tango: tango!("go-down"),
        glossy: Some(
            r##"<rect x="2" y="1.5" width="12" height="13" rx="1.5" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><path d="M8 4v5.5M5.6 7.4L8 9.8l2.4-2.4" stroke="#2f78cf" stroke-width="1.5" fill="none" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.5 12h7" stroke="#5f7691" stroke-width="1"/>"##,
        ),
    },
    Entry {
        key: "Exit",
        line: r##"<path d="M6 2.5H3.5v11H6M10 5l3 3-3 3M13 8H6"/>"##,
        tango: tango!("system-log-out"),
        glossy: Some(
            r##"<circle cx="8" cy="8" r="6.5" fill="url(#red)" stroke="#a82a2a" stroke-width=".8"/><path d="M5.5 5.5l5 5M10.5 5.5l-5 5" stroke="#fff" stroke-width="1.8" stroke-linecap="round"/>"##,
        ),
    },
    Entry {
        key: "Connection Log",
        line: r##"<rect x="3" y="2" width="10" height="12" rx="1.5"/><path d="M5.5 5.5h5M5.5 8h5M5.5 10.5h3"/>"##,
        tango: tango!("text-x-generic"),
        glossy: None,
    },
    Entry {
        key: "Split Left | Right",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M8 2v12"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: None,
    },
    Entry {
        key: "Split Top / Bottom",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M2 8h12"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: None,
    },
    Entry {
        key: "Next Pane",
        line: r##"<path d="M3 8h9M8.5 4.5L12 8l-3.5 3.5"/>"##,
        tango: tango!("go-next"),
        glossy: None,
    },
    Entry {
        key: "Zoom Pane",
        line: r##"<path d="M2 6V2h4M14 6V2h-4M2 10v4h4M14 10v4h-4"/>"##,
        tango: tango!("view-fullscreen"),
        glossy: None,
    },
    Entry {
        key: "Close Pane",
        line: r##"<path d="M4 4l8 8M12 4l-8 8"/>"##,
        tango: tango!("process-stop"),
        glossy: Some(
            r##"<circle cx="8" cy="8" r="6.5" fill="url(#red)" stroke="#a82a2a" stroke-width=".8"/><path d="M5.5 5.5l5 5M10.5 5.5l-5 5" stroke="#fff" stroke-width="1.8" stroke-linecap="round"/>"##,
        ),
    },
    Entry {
        key: "Larger Font",
        line: r##"<path d="M2 13l3-9 3 9M3 10h4M12 4v4M10 6h4"/>"##,
        tango: tango!("preferences-desktop-font"),
        glossy: None,
    },
    Entry {
        key: "Smaller Font",
        line: r##"<path d="M2 13l3-9 3 9M3 10h4M10 6h4"/>"##,
        tango: tango!("preferences-desktop-font"),
        glossy: None,
    },
    Entry {
        key: "Global Options…",
        line: r##"<circle cx="8" cy="8" r="2.3"/><path d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M12.6 3.4l-1.4 1.4M4.8 11.2l-1.4 1.4"/>"##,
        tango: tango!("preferences-system"),
        glossy: Some(
            r##"<circle cx="8" cy="8" r="5.6" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><circle cx="8" cy="8" r="2" fill="#fff" stroke="#5f7691" stroke-width=".8"/><path d="M8 1v2.2M8 12.8V15M1 8h2.2M12.8 8H15M3 3l1.5 1.5M11.5 11.5L13 13M13 3l-1.5 1.5M4.5 11.5L3 13" stroke="#5f7691" stroke-width="1.6" stroke-linecap="round"/>"##,
        ),
    },
    Entry {
        key: "Font and Colors…",
        line: r##"<path d="M8 2a6 6 0 1 0 0 12c1 0 1.5-.7 1-1.5s0-1.5 1-1.5H12a2 2 0 0 0 2-2A6 6 0 0 0 8 2z"/><circle cx="5" cy="7" r=".6"/><circle cx="8" cy="5" r=".6"/><circle cx="11" cy="7" r=".6"/>"##,
        tango: tango!("preferences-desktop-theme"),
        glossy: None,
    },
    Entry {
        key: "SSH Options…",
        line: r##"<rect x="5.5" y="2" width="5" height="4"/><rect x="1.5" y="10" width="5" height="4"/><rect x="9.5" y="10" width="5" height="4"/><path d="M8 6v2M4 10V8h8v2"/>"##,
        tango: tango!("network-wired"),
        glossy: None,
    },
    Entry {
        key: "Proxies…",
        line: r##"<circle cx="8" cy="8" r="6"/><path d="M2 8h12M8 2c2 2 2 10 0 12M8 2c-2 2-2 10 0 12"/>"##,
        tango: tango!("preferences-system-network-proxy"),
        glossy: None,
    },
    Entry {
        key: "Lock tabterm",
        line: r##"<rect x="3.5" y="7" width="9" height="6.5" rx="1.2"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/>"##,
        tango: tango!("system-lock-screen"),
        glossy: Some(
            r##"<path d="M5 7V5a3 3 0 0 1 6 0v2" stroke="#7d8fa5" stroke-width="1.6" fill="none"/><rect x="3" y="7" width="10" height="7.5" rx="1.5" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/>"##,
        ),
    },
    Entry {
        key: "Master Password…",
        line: r##"<circle cx="5" cy="8" r="2.5"/><path d="M7.5 8H14M12 8v2.5M10 8v1.5"/>"##,
        tango: tango!("config-users"),
        glossy: Some(
            r##"<path d="M5 7V5a3 3 0 0 1 6 0v2" stroke="#7d8fa5" stroke-width="1.6" fill="none"/><rect x="3" y="7" width="10" height="7.5" rx="1.5" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/>"##,
        ),
    },
    Entry {
        key: "KeePass Database…",
        line: r##"<ellipse cx="8" cy="4" rx="5" ry="2"/><path d="M3 4v8c0 1.1 2.2 2 5 2s5-.9 5-2V4M3 8c0 1.1 2.2 2 5 2s5-.9 5-2"/>"##,
        tango: tango!("drive-harddisk"),
        glossy: None,
    },
    Entry {
        key: "Lock KeePass",
        line: r##"<rect x="3.5" y="7" width="9" height="6.5" rx="1.2"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/>"##,
        tango: tango!("lock"),
        glossy: Some(
            r##"<path d="M5 7V5a3 3 0 0 1 6 0v2" stroke="#7d8fa5" stroke-width="1.6" fill="none"/><rect x="3" y="7" width="10" height="7.5" rx="1.5" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/>"##,
        ),
    },
    Entry {
        key: "Export / Import Settings…",
        line: r##"<path d="M8 2v8M5 7l3 3 3-3M3 13h10"/>"##,
        tango: tango!("document-save-as"),
        glossy: Some(
            r##"<rect x="2" y="1.5" width="12" height="13" rx="1.5" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><path d="M8 4v5.5M5.6 7.4L8 9.8l2.4-2.4" stroke="#2f78cf" stroke-width="1.5" fill="none" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.5 12h7" stroke="#5f7691" stroke-width="1"/>"##,
        ),
    },
    Entry {
        key: "Edit Snippets…",
        line: r##"<path d="M3 13l.7-3L11 2.7l2.3 2.3L6 12.3z"/>"##,
        tango: tango!("accessories-text-editor"),
        glossy: None,
    },
    Entry {
        key: "About tabterm",
        line: r##"<circle cx="8" cy="8" r="6"/><path d="M8 7v4M8 5v.1"/>"##,
        tango: tango!("dialog-information"),
        glossy: None,
    },
    Entry {
        key: "Copy",
        line: r##"<rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 3.5v-.5a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h.5"/>"##,
        tango: tango!("edit-copy"),
        glossy: Some(
            r##"<rect x="5.5" y="5.5" width="8.5" height="9" rx="1.2" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><rect x="2" y="1.5" width="8.5" height="9" rx="1.2" fill="#fff" stroke="#5f7691" stroke-width=".8"/>"##,
        ),
    },
    Entry {
        key: "Paste",
        line: r##"<rect x="3" y="3.5" width="10" height="10.5" rx="1.5"/><rect x="5.5" y="1.8" width="5" height="3" rx="1"/>"##,
        tango: tango!("edit-paste"),
        glossy: Some(
            r##"<rect x="2.5" y="3" width="11" height="12" rx="1.5" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/><rect x="5.5" y="1.5" width="5" height="3" rx="1" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><rect x="4.5" y="6.5" width="7" height="7" fill="#fff" stroke="#9fb0c4" stroke-width=".6"/>"##,
        ),
    },
    Entry {
        key: "Split Horizontally",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M2 8h12"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: None,
    },
    Entry {
        key: "Split Vertically",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M8 2v12"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: None,
    },
    Entry {
        key: "Rename Tab",
        line: r##"<path d="M3 13l.7-3L11 2.7l2.3 2.3L6 12.3z"/><path d="M9.8 4l2.3 2.3"/>"##,
        tango: tango!("text-editor"),
        glossy: None,
    },
    Entry {
        key: "Session Settings",
        line: r##"<circle cx="8" cy="8" r="2.3"/><path d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M12.6 3.4l-1.4 1.4M4.8 11.2l-1.4 1.4"/>"##,
        tango: tango!("document-properties"),
        glossy: Some(
            r##"<circle cx="8" cy="8" r="5.6" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><circle cx="8" cy="8" r="2" fill="#fff" stroke="#5f7691" stroke-width=".8"/><path d="M8 1v2.2M8 12.8V15M1 8h2.2M12.8 8H15M3 3l1.5 1.5M11.5 11.5L13 13M13 3l-1.5 1.5M4.5 11.5L3 13" stroke="#5f7691" stroke-width="1.6" stroke-linecap="round"/>"##,
        ),
    },
    Entry {
        key: "Reconnect",
        line: r##"<path d="M13 8a5 5 0 1 1-1.5-3.6"/><path d="M13 2.5v3h-3"/>"##,
        tango: tango!("view-refresh"),
        glossy: Some(
            r##"<circle cx="8" cy="8" r="6.5" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><path d="M11.3 8a3.3 3.3 0 1 1-1-2.4" stroke="#fff" stroke-width="1.6" fill="none" stroke-linecap="round"/><path d="M11.6 3.8v2.4H9.2" stroke="#fff" stroke-width="1.4" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
        ),
    },
    Entry {
        key: "Connect selected session",
        line: r##"<path d="M4.5 3l8 5-8 5z"/>"##,
        tango: tango!("media-playback-start"),
        glossy: Some(
            r##"<circle cx="8" cy="8" r="6.5" fill="url(#green)" stroke="#2a7c3a" stroke-width=".8"/><path d="M6.3 4.8l5 3.2-5 3.2z" fill="#fff"/>"##,
        ),
    },
    Entry {
        key: "Disconnect",
        line: r##"<rect x="3.5" y="3.5" width="9" height="9" rx="1"/>"##,
        tango: tango!("media-playback-stop"),
        glossy: Some(
            r##"<circle cx="8" cy="8" r="6.5" fill="url(#red)" stroke="#a82a2a" stroke-width=".8"/><rect x="5.2" y="5.2" width="5.6" height="5.6" rx=".8" fill="#fff"/>"##,
        ),
    },
    Entry {
        key: "Open SFTP",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/><path d="M6 9h4M8.5 7.5L10 9l-1.5 1.5"/>"##,
        tango: tango!("folder-remote"),
        glossy: Some(
            r##"<path d="M1.5 4a1 1 0 0 1 1-1h3.2l1.3 1.5h6.5a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><path d="M5.5 9h5M8.8 7.2L10.5 9 8.8 10.8" stroke="#fff" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
        ),
    },
    Entry {
        key: "Set Color",
        line: r##"<path d="M8 2a6 6 0 1 0 0 12c1 0 1.3-.8.9-1.5-.5-.9 0-1.8 1-1.8H11a3 3 0 0 0 3-3C14 4.6 11.3 2 8 2z"/><circle cx="5" cy="7" r=".8"/><circle cx="7.5" cy="4.8" r=".8"/><circle cx="10.5" cy="5.5" r=".8"/>"##,
        tango: tango!("preferences-desktop-theme"),
        glossy: Some(
            r##"<path d="M8 1.5a6.5 6.5 0 1 0 0 13c1.1 0 1.4-.9 1-1.6-.5-.9 0-1.9 1.1-1.9h1.2a3.2 3.2 0 0 0 3.2-3.2C14.5 4.3 11.6 1.5 8 1.5z" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/><circle cx="4.8" cy="7.2" r="1.1" fill="#e04b4b"/><circle cx="7.4" cy="4.6" r="1.1" fill="#3b82f6"/><circle cx="10.6" cy="5.4" r="1.1" fill="#3fb950"/>"##,
        ),
    },
];

/// The keys of all menu entries that have an icon.
pub fn keys() -> impl Iterator<Item = &'static str> {
    ENTRIES.iter().map(|e| e.key)
}

fn entry(key: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.key == key)
}

fn line_svg(body: &str) -> String {
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" \
         stroke=\"white\" stroke-width=\"1.3\" stroke-linecap=\"round\" \
         stroke-linejoin=\"round\">{body}</svg>"
    )
}

/// The picture of an entry in a style; `None` if the style has none for it.
pub fn picture(
    ui: &egui::Ui,
    style: &str,
    key: &str,
    enabled: bool,
) -> Option<egui::Image<'static>> {
    let e = entry(key)?;
    let fade = |image: egui::Image<'static>| {
        if enabled {
            image
        } else {
            image.tint(Color32::from_white_alpha(90))
        }
    };
    match style {
        "tango" => Some(fade(egui::Image::from_bytes(
            format!("bytes://tabterm-tango-{key}.svg"),
            e.tango,
        ))),
        "glossy" if e.glossy.is_some() => {
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">{DEFS}{}</svg>",
                e.glossy.unwrap_or_default()
            );
            Some(fade(egui::Image::from_bytes(
                format!("bytes://tabterm-glossy-{key}.svg"),
                svg.into_bytes(),
            )))
        }
        _ => {
            let tint = if enabled {
                ui.visuals().text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            Some(
                egui::Image::from_bytes(
                    format!("bytes://tabterm-line-{key}.svg"),
                    line_svg(e.line).into_bytes(),
                )
                .tint(tint),
            )
        }
    }
}

/// The picture for an entry: the one picked by hand, else the style's.
pub fn icon(
    ui: &egui::Ui,
    icons: &MenuIcons,
    key: &str,
    enabled: bool,
) -> Option<egui::Image<'static>> {
    icons
        .map
        .get(key)
        .filter(|f| Path::new(f).file_name().and_then(|n| n.to_str()) == Some(f.as_str()))
        .map(|file| egui::Image::new(format!("file://{}", icons.dir.join(file).display())))
        .or_else(|| picture(ui, &icons.style, key, enabled))
}

/// A menu entry with its icon; `key` names the icon, `label` is the text.
pub fn button(ui: &mut egui::Ui, key: &str, label: &str, enabled: bool) -> egui::Response {
    let icons: MenuIcons = ui
        .ctx()
        .data(|d| d.get_temp(egui::Id::NULL))
        .unwrap_or_default();
    let label = crate::lang::tr(label);
    let button = match icon(ui, &icons, key, enabled) {
        Some(image) => {
            egui::Button::image_and_text(image.fit_to_exact_size(Vec2::splat(16.0)), label)
        }
        None => egui::Button::new(label),
    };
    ui.add_enabled(enabled, button)
}
