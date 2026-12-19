//! The icons of the menus and the toolbar in three styles: thin lines, the
//! Tango set (public domain, see `assets/tango/README.txt`) and a glossy set
//! drawn for tabterm. An icon picked in Options > Icons wins over the style.

use std::path::Path;

use eframe::egui::{self, Color32, Vec2};

/// The styles, as saved in the settings.
pub const STYLES: &[(&str, &str)] = &[
    ("line", "Lines"),
    ("tango", "Tango"),
    ("glossy", "Glossy"),
    ("soft3d", "Soft 3D"),
];

/// The icon folder, the style and the icons picked by hand; the main window
/// keeps it in the egui memory.
#[derive(Clone, Default)]
pub struct MenuIcons {
    pub dir: std::path::PathBuf,
    pub style: String,
    pub map: std::collections::BTreeMap<String, String>,
    /// `small`, `medium` or `large`.
    pub size: String,
}

struct Entry {
    /// What the menu entry is called in English, also its key in the settings.
    key: &'static str,
    line: &'static str,
    tango: &'static [u8],
    glossy: &'static str,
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

// Parts of the glossy pictures, joined with `concat!`. All are drawn on a
// 16 by 16 grid and use the gradients of `DEFS`.

/// A sheet of paper with a folded corner.
macro_rules! g_sheet {
    () => {
        r##"<path d="M3 1.5h6.3L13 5.2v9.3H3z" fill="#fff" stroke="#5f7691" stroke-width=".8" stroke-linejoin="round"/><path d="M9.3 1.5v3.7H13z" fill="url(#gray)" stroke="#5f7691" stroke-width=".8" stroke-linejoin="round"/>"##
    };
}
/// A yellow folder.
macro_rules! g_folder {
    () => {
        r##"<path d="M1.5 4a1 1 0 0 1 1-1h3.2l1.3 1.5h6.5a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/>"##
    };
}
/// A yellow folder, open.
macro_rules! g_folder_open {
    () => {
        r##"<path d="M1.5 4a1 1 0 0 1 1-1h3.2l1.3 1.5h6.5a1 1 0 0 1 1 1V7H4.6L2.8 13H2.5a1 1 0 0 1-1-1z" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/><path d="M2.8 13.2l1.8-6.2h10.2l-1.6 5.5a1 1 0 0 1-1 .7z" fill="#ffe9a8" stroke="#b27208" stroke-width=".8" stroke-linejoin="round"/>"##
    };
}
/// A window frame.
macro_rules! g_window {
    () => {
        r##"<rect x="1.5" y="2" width="13" height="12" rx="1.8" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/>"##
    };
}
/// A terminal window with a prompt.
macro_rules! g_terminal {
    () => {
        r##"<rect x="1.5" y="2.5" width="13" height="11" rx="2" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><rect x="2.8" y="4" width="10.4" height="8" rx="1" fill="#1d2733"/><path d="M4.5 6l2 1.6-2 1.6M7.8 9.6h3" stroke="#6be08a" stroke-width="1.1" fill="none" stroke-linecap="round"/>"##
    };
}
/// Two tabs over a window.
macro_rules! g_tabs {
    () => {
        r##"<path d="M8 5.5V4a1 1 0 0 1 1-1h3.5a1 1 0 0 1 1 1v1.5z" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><path d="M1.5 6V3.5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1V6z" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><rect x="1.5" y="5.5" width="13" height="9" rx="1.2" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><rect x="3" y="7" width="10" height="6" rx=".6" fill="#eaf3fd"/>"##
    };
}
/// A pencil from the lower left to the upper right.
macro_rules! g_pencil {
    () => {
        r##"<path d="M3.3 10.2L10.5 3 13 5.5 5.8 12.7z" fill="url(#amber)" stroke="#b27208" stroke-width=".8" stroke-linejoin="round"/><path d="M10.5 3l1.2-1.2a1.2 1.2 0 0 1 1.7 0l.8.8a1.2 1.2 0 0 1 0 1.7L13 5.5z" fill="url(#red)" stroke="#a82a2a" stroke-width=".7" stroke-linejoin="round"/><path d="M3.3 10.2l2.5 2.5-3.6 1.1z" fill="#f6dfb8" stroke="#b27208" stroke-width=".7" stroke-linejoin="round"/><path d="M2.2 13.8l.5-1.6 1.1 1.1z" fill="#3a3a3a"/>"##
    };
}
/// A key.
macro_rules! g_key {
    () => {
        r##"<path d="M7.5 6.8h7v2.4H13V11h-1.8V9.2H7.5z" fill="url(#amber)" stroke="#b27208" stroke-width=".8" stroke-linejoin="round"/><circle cx="5" cy="8" r="3.6" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/><circle cx="4.3" cy="8" r="1.1" fill="#fff" stroke="#b27208" stroke-width=".6"/>"##
    };
}
/// A padlock.
macro_rules! g_lock {
    () => {
        r##"<path d="M5 7V5a3 3 0 0 1 6 0v2" stroke="#7d8fa5" stroke-width="1.6" fill="none"/><rect x="3" y="7" width="10" height="7.5" rx="1.5" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/><circle cx="8" cy="10.4" r="1.1" fill="#8a5a06"/><path d="M8 10.8v1.8" stroke="#8a5a06" stroke-width="1"/>"##
    };
}
/// A gear.
macro_rules! g_gear {
    () => {
        r##"<circle cx="8" cy="8" r="5.6" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><circle cx="8" cy="8" r="2" fill="#fff" stroke="#5f7691" stroke-width=".8"/><path d="M8 1v2.2M8 12.8V15M1 8h2.2M12.8 8H15M3 3l1.5 1.5M11.5 11.5L13 13M13 3l-1.5 1.5M4.5 11.5L3 13" stroke="#5f7691" stroke-width="1.6" stroke-linecap="round"/>"##
    };
}
/// Three boxes joined by lines.
macro_rules! g_network {
    () => {
        r##"<path d="M8 5.5v2.5M4 10.5V8h8v2.5" stroke="#5f7691" stroke-width="1.2" fill="none"/><rect x="5" y="1.5" width="6" height="4.5" rx="1" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><rect x="1" y="10" width="6" height="4.5" rx="1" fill="url(#green)" stroke="#2a7c3a" stroke-width=".8"/><rect x="9" y="10" width="6" height="4.5" rx="1" fill="url(#green)" stroke="#2a7c3a" stroke-width=".8"/>"##
    };
}
/// A globe.
macro_rules! g_globe {
    () => {
        r##"<circle cx="8" cy="8" r="6.5" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><path d="M1.8 8h12.4M2.8 5h10.4M2.8 11h10.4M8 1.5c2.6 2.2 2.6 10.8 0 13M8 1.5c-2.6 2.2-2.6 10.8 0 13" stroke="#e8f2ff" stroke-width=".8" fill="none"/>"##
    };
}
/// A waste bin.
macro_rules! g_bin {
    () => {
        r##"<path d="M3.5 4.8h9l-.8 9.2a1 1 0 0 1-1 .9H5.3a1 1 0 0 1-1-.9z" fill="url(#red)" stroke="#a82a2a" stroke-width=".8" stroke-linejoin="round"/><path d="M6.3 2.8v-.6a.8.8 0 0 1 .8-.8h1.8a.8.8 0 0 1 .8.8v.6" stroke="#5f7691" stroke-width=".9" fill="none"/><rect x="2.2" y="2.8" width="11.6" height="2.2" rx=".9" fill="url(#gray)" stroke="#5f7691" stroke-width=".7"/><path d="M6.2 7v5.6M8 7v5.6M9.8 7v5.6" stroke="#fff" stroke-width=".9" stroke-linecap="round" opacity=".85"/>"##
    };
}
/// A red disc with a white cross.
macro_rules! g_close {
    () => {
        r##"<circle cx="8" cy="8" r="6.5" fill="url(#red)" stroke="#a82a2a" stroke-width=".8"/><path d="M5.5 5.5l5 5M10.5 5.5l-5 5" stroke="#fff" stroke-width="1.8" stroke-linecap="round"/>"##
    };
}
/// A blue disc with a white turning arrow.
macro_rules! g_refresh {
    ($fill:literal, $edge:literal) => {
        concat!(
            r##"<circle cx="8" cy="8" r="6.5" fill="url(#"##,
            $fill,
            r##")" stroke=""##,
            $edge,
            r##"" stroke-width=".8"/><path d="M11.3 8a3.3 3.3 0 1 1-1-2.4" stroke="#fff" stroke-width="1.6" fill="none" stroke-linecap="round"/><path d="M11.6 3.8v2.4H9.2" stroke="#fff" stroke-width="1.4" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##
        )
    };
}
/// The letter A.
macro_rules! g_letter {
    () => {
        r##"<path d="M1.8 13l4-10.5h1.6L11.4 13M3.4 9.3h6.4" stroke="#245fa8" stroke-width="2.4" fill="none" stroke-linejoin="round" stroke-linecap="round"/><path d="M1.8 13l4-10.5h1.6L11.4 13M3.4 9.3h6.4" stroke="#6aa9ec" stroke-width="1" fill="none" stroke-linejoin="round" stroke-linecap="round"/>"##
    };
}
/// A sheet with lines of text.
macro_rules! g_text {
    () => {
        concat!(
            g_sheet!(),
            r##"<path d="M5 7h6M5 9.3h6M5 11.6h4" stroke="#2f78cf" stroke-width="1.1" stroke-linecap="round"/>"##
        )
    };
}
/// Two sheets, one over the other.
macro_rules! g_copy {
    () => {
        r##"<rect x="5.5" y="5.5" width="8.5" height="9" rx="1.2" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><rect x="2" y="1.5" width="8.5" height="9" rx="1.2" fill="#fff" stroke="#5f7691" stroke-width=".8"/><path d="M3.8 4.3h5M3.8 6.3h5M3.8 8.3h3.4" stroke="#9fb0c4" stroke-width=".9" stroke-linecap="round"/>"##
    };
}
/// An arrow pointing down onto a sheet.
macro_rules! g_import {
    () => {
        r##"<rect x="2" y="1.5" width="12" height="13" rx="1.5" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><path d="M8 4v5.5M5.6 7.4L8 9.8l2.4-2.4" stroke="#2f78cf" stroke-width="1.5" fill="none" stroke-linecap="round" stroke-linejoin="round"/><path d="M4.5 12h7" stroke="#5f7691" stroke-width="1"/>"##
    };
}
// Small round marks in the lower right corner.
macro_rules! g_plus {
    () => {
        r##"<circle cx="12" cy="12" r="3.6" fill="url(#green)" stroke="#2a7c3a" stroke-width=".7"/><path d="M12 10v4M10 12h4" stroke="#fff" stroke-width="1.4" stroke-linecap="round"/>"##
    };
}
macro_rules! g_minus {
    () => {
        r##"<circle cx="12" cy="12" r="3.6" fill="url(#red)" stroke="#a82a2a" stroke-width=".7"/><path d="M10 12h4" stroke="#fff" stroke-width="1.5" stroke-linecap="round"/>"##
    };
}
macro_rules! g_cross {
    () => {
        r##"<circle cx="12" cy="12" r="3.6" fill="url(#red)" stroke="#a82a2a" stroke-width=".7"/><path d="M10.6 10.6l2.8 2.8M13.4 10.6l-2.8 2.8" stroke="#fff" stroke-width="1.3" stroke-linecap="round"/>"##
    };
}
macro_rules! g_right {
    () => {
        r##"<circle cx="12" cy="12" r="3.6" fill="url(#blue)" stroke="#245fa8" stroke-width=".7"/><path d="M10 12h3.6M12.2 10.6l1.4 1.4-1.4 1.4" stroke="#fff" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##
    };
}
macro_rules! g_up {
    () => {
        r##"<circle cx="12" cy="12" r="3.6" fill="url(#green)" stroke="#2a7c3a" stroke-width=".7"/><path d="M12 14v-3.6M10.6 11.8l1.4-1.4 1.4 1.4" stroke="#fff" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##
    };
}
/// A pencil, small, over the lower right corner.
macro_rules! g_small_pencil {
    () => {
        concat!(
            r##"<g transform="translate(6.2 6.2) scale(.62)">"##,
            g_pencil!(),
            "</g>"
        )
    };
}
/// Blue bars getting shorter and an arrow down.
macro_rules! g_sort {
    () => {
        r##"<rect x="1.5" y="2.5" width="8.5" height="2.4" rx=".9" fill="url(#blue)" stroke="#245fa8" stroke-width=".5"/><rect x="1.5" y="6.8" width="6.5" height="2.4" rx=".9" fill="url(#blue)" stroke="#245fa8" stroke-width=".5"/><rect x="1.5" y="11.1" width="4.5" height="2.4" rx=".9" fill="url(#blue)" stroke="#245fa8" stroke-width=".5"/><path d="M12.8 2.5v10.5M10.8 11l2 2 2-2" stroke="#5f7691" stroke-width="1.4" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##
    };
}

const ENTRIES: &[Entry] = &[
    Entry {
        key: "New Local Terminal",
        line: r##"<rect x="2" y="3" width="12" height="10" rx="1.5"/><path d="M4.5 6.5l2 1.5-2 1.5M8 10h3"/>"##,
        tango: tango!("utilities-terminal"),
        glossy: g_terminal!(),
    },
    Entry {
        key: "Quick Connect…",
        line: r##"<path d="M9 1.5L4 9h4l-1 5.5L12 7H8z"/>"##,
        tango: tango!("go-jump"),
        glossy: r##"<path d="M9.5 1L3.5 9h4l-1 6 6-8.5h-4z" fill="url(#amber)" stroke="#b27208" stroke-width=".8" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "New Session…",
        line: r##"<path d="M8 3v10M3 8h10"/>"##,
        tango: tango!("list-add"),
        glossy: r##"<circle cx="8" cy="8" r="6.5" fill="url(#green)" stroke="#2a7c3a" stroke-width=".8"/><path d="M8 4.7v6.6M4.7 8h6.6" stroke="#fff" stroke-width="1.8" stroke-linecap="round"/>"##,
    },
    Entry {
        key: "New Group…",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/>"##,
        tango: tango!("folder-new"),
        glossy: g_folder!(),
    },
    Entry {
        key: "New Subgroup",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/><path d="M8 7v4M6 9h4"/>"##,
        tango: tango!("folder-new"),
        glossy: concat!(g_folder!(), g_plus!()),
    },
    Entry {
        key: "Import PuTTY Sessions",
        line: r##"<path d="M8 2v8M5 7l3 3 3-3M3 13h10"/>"##,
        tango: tango!("document-open"),
        glossy: g_import!(),
    },
    Entry {
        key: "Import from ~/.ssh/config",
        line: r##"<path d="M8 2v8M5 7l3 3 3-3M3 13h10"/>"##,
        tango: tango!("go-down"),
        glossy: g_import!(),
    },
    Entry {
        key: "Exit",
        line: r##"<path d="M6 2.5H3.5v11H6M10 5l3 3-3 3M13 8H6"/>"##,
        tango: tango!("system-log-out"),
        glossy: r##"<path d="M2 2.5h7v11H2z" fill="url(#gray)" stroke="#5f7691" stroke-width=".8" stroke-linejoin="round"/><path d="M2 2.5l4 1.5v11l-4-1.5z" fill="url(#amber)" stroke="#b27208" stroke-width=".8" stroke-linejoin="round"/><path d="M8.5 8h5.5M11.8 5.6L14.2 8l-2.4 2.4" stroke="#d63c3c" stroke-width="1.7" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "Connection Log",
        line: r##"<rect x="3" y="2" width="10" height="12" rx="1.5"/><path d="M5.5 5.5h5M5.5 8h5M5.5 10.5h3"/>"##,
        tango: tango!("text-x-generic"),
        glossy: g_text!(),
    },
    Entry {
        key: "Session Manager",
        line: r##"<rect x="2" y="2.5" width="12" height="11" rx="1.5"/><path d="M6 2.5v11M8.5 5.5h3M8.5 8h3"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: r##"<rect x="1.5" y="2" width="13" height="12" rx="1.8" fill="#eaf3fd" stroke="#5f7691" stroke-width=".8"/><path d="M1.5 3.8a1.8 1.8 0 0 1 1.8-1.8H6v12H3.3a1.8 1.8 0 0 1-1.8-1.8z" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><path d="M2.8 5h2M2.8 7h2M2.8 9h2" stroke="#fff" stroke-width=".9" stroke-linecap="round"/><path d="M8 5.2h4.5M8 7.7h4.5M8 10.2h3" stroke="#9fb0c4" stroke-width="1" stroke-linecap="round"/>"##,
    },
    Entry {
        key: "Pin Session Manager",
        line: r##"<path d="M9.5 2l4.5 4.5-2 .7-2.5 2.5.3 3-1.2 1.2-6-6L3.8 6.7l3 .3L9.3 4.5z"/><path d="M5.5 10.5L2 14"/>"##,
        tango: tango!("lock"),
        glossy: r##"<path d="M5.6 10.4L1.8 14.2" stroke="#7d8fa5" stroke-width="1.4" stroke-linecap="round"/><path d="M9.5 1.5l5 5-1.9.7-2.6 2.6.3 3.1-1.4 1.4-6.3-6.3L4 6.6l3.1.3 2.6-2.6z" fill="url(#red)" stroke="#a82a2a" stroke-width=".8" stroke-linejoin="round"/><path d="M9.8 3.4l2.4 2.4" stroke="#fff" stroke-width=".9" stroke-linecap="round" opacity=".8"/>"##,
    },
    Entry {
        key: "Split Left | Right",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M8 2v12"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: concat!(
            g_window!(),
            r##"<rect x="2.8" y="3.3" width="4.7" height="9.4" rx=".6" fill="url(#blue)"/><rect x="8.5" y="3.3" width="4.7" height="9.4" rx=".6" fill="url(#blue)"/>"##
        ),
    },
    Entry {
        key: "Split Top / Bottom",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M2 8h12"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: concat!(
            g_window!(),
            r##"<rect x="2.8" y="3.3" width="10.4" height="4.2" rx=".6" fill="url(#blue)"/><rect x="2.8" y="8.5" width="10.4" height="4.2" rx=".6" fill="url(#blue)"/>"##
        ),
    },
    Entry {
        key: "Next Pane",
        line: r##"<path d="M3 8h9M8.5 4.5L12 8l-3.5 3.5"/>"##,
        tango: tango!("go-next"),
        glossy: r##"<circle cx="8" cy="8" r="6.5" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><path d="M4.6 8h6.2M8.4 5.2L11.2 8l-2.8 2.8" stroke="#fff" stroke-width="1.7" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "Zoom Pane",
        line: r##"<path d="M2 6V2h4M14 6V2h-4M2 10v4h4M14 10v4h-4"/>"##,
        tango: tango!("view-fullscreen"),
        glossy: r##"<rect x="1.5" y="1.5" width="13" height="13" rx="2" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><path d="M4 7V4h3M12 7V4H9M4 9v3h3M12 9v3H9" stroke="#fff" stroke-width="1.5" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "Close Pane",
        line: r##"<path d="M4 4l8 8M12 4l-8 8"/>"##,
        tango: tango!("process-stop"),
        glossy: g_close!(),
    },
    Entry {
        key: "Larger Font",
        line: r##"<path d="M2 13l3-9 3 9M3 10h4M12 4v4M10 6h4"/>"##,
        tango: tango!("preferences-desktop-font"),
        glossy: concat!(g_letter!(), g_plus!()),
    },
    Entry {
        key: "Smaller Font",
        line: r##"<path d="M2 13l3-9 3 9M3 10h4M10 6h4"/>"##,
        tango: tango!("preferences-desktop-font"),
        glossy: concat!(g_letter!(), g_minus!()),
    },
    Entry {
        key: "Global Options…",
        line: r##"<circle cx="8" cy="8" r="2.3"/><path d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M12.6 3.4l-1.4 1.4M4.8 11.2l-1.4 1.4"/>"##,
        tango: tango!("preferences-system"),
        glossy: g_gear!(),
    },
    Entry {
        key: "Font and Colors…",
        line: r##"<path d="M8 2a6 6 0 1 0 0 12c1 0 1.5-.7 1-1.5s0-1.5 1-1.5H12a2 2 0 0 0 2-2A6 6 0 0 0 8 2z"/><circle cx="5" cy="7" r=".6"/><circle cx="8" cy="5" r=".6"/><circle cx="11" cy="7" r=".6"/>"##,
        tango: tango!("preferences-desktop-theme"),
        glossy: r##"<path d="M2.5 11l3.8-9.5h1.4L11.5 11M4 7.6h6" stroke="#245fa8" stroke-width="2.2" fill="none" stroke-linejoin="round" stroke-linecap="round"/><path d="M2.5 11l3.8-9.5h1.4L11.5 11M4 7.6h6" stroke="#6aa9ec" stroke-width=".9" fill="none" stroke-linejoin="round" stroke-linecap="round"/><rect x="1.5" y="12.3" width="4.4" height="2.4" rx=".6" fill="#e04b4b"/><rect x="5.8" y="12.3" width="4.4" height="2.4" rx=".6" fill="#3fb950"/><rect x="10.1" y="12.3" width="4.4" height="2.4" rx=".6" fill="#e5a50a"/>"##,
    },
    Entry {
        key: "SSH Options…",
        line: r##"<rect x="5.5" y="2" width="5" height="4"/><rect x="1.5" y="10" width="5" height="4"/><rect x="9.5" y="10" width="5" height="4"/><path d="M8 6v2M4 10V8h8v2"/>"##,
        tango: tango!("network-wired"),
        glossy: g_network!(),
    },
    Entry {
        key: "Proxies…",
        line: r##"<circle cx="8" cy="8" r="6"/><path d="M2 8h12M8 2c2 2 2 10 0 12M8 2c-2 2-2 10 0 12"/>"##,
        tango: tango!("preferences-system-network-proxy"),
        glossy: g_globe!(),
    },
    Entry {
        key: "Lock tabterm",
        line: r##"<rect x="3.5" y="7" width="9" height="6.5" rx="1.2"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/>"##,
        tango: tango!("system-lock-screen"),
        glossy: g_lock!(),
    },
    Entry {
        key: "Master Password…",
        line: r##"<circle cx="5" cy="8" r="2.5"/><path d="M7.5 8H14M12 8v2.5M10 8v1.5"/>"##,
        tango: tango!("config-users"),
        glossy: g_key!(),
    },
    Entry {
        key: "KeePass Database…",
        line: r##"<ellipse cx="8" cy="4" rx="5" ry="2"/><path d="M3 4v8c0 1.1 2.2 2 5 2s5-.9 5-2V4M3 8c0 1.1 2.2 2 5 2s5-.9 5-2"/>"##,
        tango: tango!("drive-harddisk"),
        glossy: r##"<path d="M2.5 4v8.2c0 1.4 2.5 2.5 5.5 2.5s5.5-1.1 5.5-2.5V4z" fill="url(#green)" stroke="#2a7c3a" stroke-width=".8"/><path d="M2.5 8.1c0 1.4 2.5 2.5 5.5 2.5s5.5-1.1 5.5-2.5" stroke="#2a7c3a" stroke-width=".8" fill="none"/><ellipse cx="8" cy="4" rx="5.5" ry="2.3" fill="#d4f5d4" stroke="#2a7c3a" stroke-width=".8"/>"##,
    },
    Entry {
        key: "Lock KeePass",
        line: r##"<rect x="3.5" y="7" width="9" height="6.5" rx="1.2"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2"/>"##,
        tango: tango!("lock"),
        glossy: g_lock!(),
    },
    Entry {
        key: "Export / Import Settings…",
        line: r##"<path d="M8 2v8M5 7l3 3 3-3M3 13h10"/>"##,
        tango: tango!("document-save-as"),
        glossy: g_import!(),
    },
    Entry {
        key: "Snippet",
        line: r##"<rect x="3" y="2" width="10" height="12" rx="1.5"/><path d="M5.5 6l2 1.5-2 1.5M8.5 10.5h2.5"/>"##,
        tango: tango!("text-x-generic"),
        glossy: concat!(
            g_sheet!(),
            r##"<path d="M5 7l2 1.6L5 10.2" stroke="#2f9e44" stroke-width="1.4" fill="none" stroke-linecap="round" stroke-linejoin="round"/><path d="M8 11h3" stroke="#5f7691" stroke-width="1.2" stroke-linecap="round"/>"##
        ),
    },
    Entry {
        key: "Snippet Group",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/>"##,
        tango: tango!("folder-new"),
        glossy: g_folder!(),
    },
    Entry {
        key: "Edit Snippets…",
        line: r##"<path d="M3 13l.7-3L11 2.7l2.3 2.3L6 12.3z"/>"##,
        tango: tango!("accessories-text-editor"),
        glossy: concat!(
            g_sheet!(),
            r##"<path d="M5 5.5l1.6 1.3L5 8.1M7.5 8.4h2" stroke="#2f9e44" stroke-width="1.1" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
            g_small_pencil!()
        ),
    },
    Entry {
        key: "About tabterm",
        line: r##"<circle cx="8" cy="8" r="6"/><path d="M8 7v4M8 5v.1"/>"##,
        tango: tango!("dialog-information"),
        glossy: r##"<circle cx="8" cy="8" r="6.5" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><circle cx="8" cy="4.9" r="1.1" fill="#fff"/><path d="M8 7.3v4.4" stroke="#fff" stroke-width="2" stroke-linecap="round"/>"##,
    },
    Entry {
        key: "Copy",
        line: r##"<rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 3.5v-.5a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h.5"/>"##,
        tango: tango!("edit-copy"),
        glossy: g_copy!(),
    },
    Entry {
        key: "Paste",
        line: r##"<rect x="3" y="3.5" width="10" height="10.5" rx="1.5"/><rect x="5.5" y="1.8" width="5" height="3" rx="1"/>"##,
        tango: tango!("edit-paste"),
        glossy: r##"<rect x="2.5" y="3" width="11" height="12" rx="1.5" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/><rect x="5.5" y="1.5" width="5" height="3" rx="1" fill="url(#gray)" stroke="#5f7691" stroke-width=".8"/><rect x="4.5" y="6.5" width="7" height="7" fill="#fff" stroke="#9fb0c4" stroke-width=".6"/>"##,
    },
    Entry {
        key: "Split Horizontally",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M2 8h12"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: concat!(
            g_window!(),
            r##"<rect x="2.8" y="3.3" width="10.4" height="4.2" rx=".6" fill="url(#blue)"/><rect x="2.8" y="8.5" width="10.4" height="4.2" rx=".6" fill="url(#blue)"/>"##
        ),
    },
    Entry {
        key: "Split Vertically",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M8 2v12"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: concat!(
            g_window!(),
            r##"<rect x="2.8" y="3.3" width="4.7" height="9.4" rx=".6" fill="url(#blue)"/><rect x="8.5" y="3.3" width="4.7" height="9.4" rx=".6" fill="url(#blue)"/>"##
        ),
    },
    Entry {
        key: "Rename Tab",
        line: r##"<path d="M3 13l.7-3L11 2.7l2.3 2.3L6 12.3z"/><path d="M9.8 4l2.3 2.3"/>"##,
        tango: tango!("text-editor"),
        glossy: concat!(
            r##"<path d="M8.5 14.3h6" stroke="#5f7691" stroke-width="1.3" stroke-linecap="round"/>"##,
            g_pencil!()
        ),
    },
    Entry {
        key: "Session Settings",
        line: r##"<circle cx="8" cy="8" r="2.3"/><path d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M12.6 3.4l-1.4 1.4M4.8 11.2l-1.4 1.4"/>"##,
        tango: tango!("document-properties"),
        glossy: g_gear!(),
    },
    Entry {
        key: "Reconnect",
        line: r##"<path d="M13 8a5 5 0 1 1-1.5-3.6"/><path d="M13 2.5v3h-3"/>"##,
        tango: tango!("view-refresh"),
        glossy: g_refresh!("blue", "#245fa8"),
    },
    Entry {
        key: "Connect selected session",
        line: r##"<path d="M4.5 3l8 5-8 5z"/>"##,
        tango: tango!("media-playback-start"),
        glossy: r##"<circle cx="8" cy="8" r="6.5" fill="url(#green)" stroke="#2a7c3a" stroke-width=".8"/><path d="M6.3 4.8l5 3.2-5 3.2z" fill="#fff"/>"##,
    },
    Entry {
        key: "Disconnect",
        line: r##"<rect x="3.5" y="3.5" width="9" height="9" rx="1"/>"##,
        tango: tango!("media-playback-stop"),
        glossy: r##"<circle cx="8" cy="8" r="6.5" fill="url(#red)" stroke="#a82a2a" stroke-width=".8"/><rect x="5.2" y="5.2" width="5.6" height="5.6" rx=".8" fill="#fff"/>"##,
    },
    Entry {
        key: "Open SFTP",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/><path d="M6 9h4M8.5 7.5L10 9l-1.5 1.5"/>"##,
        tango: tango!("folder-remote"),
        glossy: r##"<path d="M1.5 4a1 1 0 0 1 1-1h3.2l1.3 1.5h6.5a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><path d="M5.5 9h5M8.8 7.2L10.5 9 8.8 10.8" stroke="#fff" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "Set Color",
        line: r##"<path d="M8 2a6 6 0 1 0 0 12c1 0 1.3-.8.9-1.5-.5-.9 0-1.8 1-1.8H11a3 3 0 0 0 3-3C14 4.6 11.3 2 8 2z"/><circle cx="5" cy="7" r=".8"/><circle cx="7.5" cy="4.8" r=".8"/><circle cx="10.5" cy="5.5" r=".8"/>"##,
        tango: tango!("preferences-desktop-theme"),
        glossy: r##"<path d="M8 1.5a6.5 6.5 0 1 0 0 13c1.1 0 1.4-.9 1-1.6-.5-.9 0-1.9 1.1-1.9h1.2a3.2 3.2 0 0 0 3.2-3.2C14.5 4.3 11.6 1.5 8 1.5z" fill="url(#amber)" stroke="#b27208" stroke-width=".8"/><circle cx="4.8" cy="7.2" r="1.1" fill="#e04b4b"/><circle cx="7.4" cy="4.6" r="1.1" fill="#3b82f6"/><circle cx="10.6" cy="5.4" r="1.1" fill="#3fb950"/>"##,
    },
    // The menu of a session in the Session Manager.
    Entry {
        key: "Properties",
        line: r##"<rect x="3" y="2" width="10" height="12" rx="1.5"/><path d="M5.5 5.5h1M8 5.5h2.5M5.5 8h1M8 8h2.5M5.5 10.5h1M8 10.5h2.5"/>"##,
        tango: tango!("document-properties"),
        glossy: concat!(
            g_sheet!(),
            r##"<path d="M4.8 7h1.6M4.8 9.3h1.6M4.8 11.6h1.6" stroke="#9fb0c4" stroke-width="1.2" stroke-linecap="round"/><path d="M7.6 7h3.4M7.6 9.3h3.4M7.6 11.6h3.4" stroke="#2f78cf" stroke-width="1.2" stroke-linecap="round"/>"##
        ),
    },
    Entry {
        key: "Duplicate",
        line: r##"<rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 3.5v-.5a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h.5M9.5 8v3M8 9.5h3"/>"##,
        tango: tango!("edit-copy"),
        glossy: concat!(g_copy!(), g_plus!()),
    },
    Entry {
        key: "Group Selected",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/><path d="M5 8.5h2M9 8.5h2"/>"##,
        tango: tango!("folder-new"),
        glossy: concat!(
            g_folder!(),
            r##"<rect x="3.6" y="6.8" width="3.8" height="3.6" rx=".6" fill="url(#blue)" stroke="#245fa8" stroke-width=".6"/><rect x="8.6" y="6.8" width="3.8" height="3.6" rx=".6" fill="url(#blue)" stroke="#245fa8" stroke-width=".6"/><path d="M4.5 11.8h2M9.5 11.8h2" stroke="#8a5a06" stroke-width=".8" stroke-linecap="round"/>"##
        ),
    },
    Entry {
        key: "Move to",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/><path d="M6 9h4M8.5 7.5L10 9l-1.5 1.5"/>"##,
        tango: tango!("go-next"),
        glossy: concat!(g_folder!(), g_right!()),
    },
    Entry {
        key: "Group",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/>"##,
        tango: tango!("folder-new"),
        glossy: g_folder!(),
    },
    Entry {
        key: "Delete",
        line: r##"<path d="M3 4.5h10M6 4.5V3h4v1.5M4.5 4.5l.7 9h5.6l.7-9M7 7v4M9 7v4"/>"##,
        tango: tango!("process-stop"),
        glossy: g_bin!(),
    },
    // The menu of a group in the Session Manager.
    Entry {
        key: "Name and Icon",
        line: r##"<path d="M2 3a1 1 0 0 1 1-1h4.3l6.7 6.7-5.3 5.3L2 7.3z"/><circle cx="5" cy="5" r="1"/>"##,
        tango: tango!("text-editor"),
        glossy: r##"<path d="M1.8 3a1.2 1.2 0 0 1 1.2-1.2h4.3l7 7a1.2 1.2 0 0 1 0 1.7l-3.9 3.9a1.2 1.2 0 0 1-1.7 0l-7-7z" fill="url(#amber)" stroke="#b27208" stroke-width=".8" stroke-linejoin="round"/><circle cx="4.8" cy="4.8" r="1.2" fill="#fff" stroke="#b27208" stroke-width=".6"/>"##,
    },
    Entry {
        key: "Login for All Sessions",
        line: r##"<circle cx="5" cy="8" r="2.5"/><path d="M7.5 8H14M12 8v2.5M10 8v1.5"/>"##,
        tango: tango!("config-users"),
        glossy: g_key!(),
    },
    Entry {
        key: "Gateway for All Sessions",
        line: r##"<rect x="5.5" y="2" width="5" height="4"/><rect x="1.5" y="10" width="5" height="4"/><rect x="9.5" y="10" width="5" height="4"/><path d="M8 6v2M4 10V8h8v2"/>"##,
        tango: tango!("network-wired"),
        glossy: g_network!(),
    },
    Entry {
        key: "Delete Group",
        line: r##"<path d="M3 4.5h10M6 4.5V3h4v1.5M4.5 4.5l.7 9h5.6l.7-9M7 7v4M9 7v4"/>"##,
        tango: tango!("process-stop"),
        glossy: g_bin!(),
    },
    // The menus of the tab bar.
    Entry {
        key: "Close Tab",
        line: r##"<rect x="2" y="4" width="12" height="10" rx="1.5"/><path d="M2 6.5h12M6.5 8.5l3 3M9.5 8.5l-3 3"/>"##,
        tango: tango!("process-stop"),
        glossy: concat!(g_tabs!(), g_cross!()),
    },
    Entry {
        key: "Close Other Tabs",
        line: r##"<rect x="2" y="4" width="12" height="10" rx="1.5"/><path d="M2 6.5h12M10 2l2 2M12 2l-2 2"/>"##,
        tango: tango!("process-stop"),
        glossy: concat!(
            g_tabs!(),
            r##"<circle cx="12.3" cy="3.4" r="3" fill="url(#red)" stroke="#a82a2a" stroke-width=".7"/><path d="M11.1 2.2l2.4 2.4M13.5 2.2l-2.4 2.4" stroke="#fff" stroke-width="1.2" stroke-linecap="round"/>"##
        ),
    },
    Entry {
        key: "Close Tabs to the Right",
        line: r##"<rect x="2" y="4" width="12" height="10" rx="1.5"/><path d="M2 6.5h12M6 10h5M9.5 8.5L11 10l-1.5 1.5"/>"##,
        tango: tango!("go-next"),
        glossy: concat!(
            g_tabs!(),
            r##"<circle cx="12" cy="12" r="3.6" fill="url(#red)" stroke="#a82a2a" stroke-width=".7"/><path d="M10 12h3.6M12.2 10.6l1.4 1.4-1.4 1.4" stroke="#fff" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##
        ),
    },
    Entry {
        key: "Close All Tabs",
        line: r##"<rect x="4" y="2" width="10" height="9" rx="1.5"/><path d="M2 5v7.5A1.5 1.5 0 0 0 3.5 14H11M7 5l4 4M11 5L7 9"/>"##,
        tango: tango!("process-stop"),
        glossy: concat!(
            r##"<g transform="translate(1.5 -1) scale(.85)">"##,
            g_tabs!(),
            "</g>",
            r##"<g transform="translate(0 1.4) scale(.85)">"##,
            g_tabs!(),
            "</g>",
            g_cross!()
        ),
    },
    Entry {
        key: "New Tab",
        line: r##"<rect x="2" y="4" width="12" height="10" rx="1.5"/><path d="M2 6.5h12M8 8v4M6 10h4"/>"##,
        tango: tango!("list-add"),
        glossy: concat!(g_tabs!(), g_plus!()),
    },
    // Tab groups and the places of the tab bar and the Session Manager.
    Entry {
        key: "Tab Bar Position",
        line: r##"<rect x="1.5" y="2.5" width="13" height="11" rx="1.5"/><path d="M1.5 6h13M4 2.5V6M8 2.5V6"/>"##,
        tango: tango!("gnome-window-manager"),
        glossy: concat!(
            g_window!(),
            r##"<rect x="2.5" y="3" width="4" height="2.6" rx=".5" fill="url(#blue)"/><rect x="7" y="3" width="4" height="2.6" rx=".5" fill="#c9d6e4"/><rect x="2.5" y="6" width="11" height="7" rx=".6" fill="#1d2733"/>"##
        ),
    },
    Entry {
        key: "Session Manager Side",
        line: r##"<rect x="1.5" y="2.5" width="13" height="11" rx="1.5"/><path d="M6 2.5v11M3 5.5h1.5M3 8h1.5M3 10.5h1.5"/>"##,
        tango: tango!("view-fullscreen"),
        glossy: concat!(
            g_window!(),
            r##"<rect x="2.5" y="3" width="4" height="10" rx=".6" fill="#fff"/><path d="M3.4 5h2.2M3.4 7.2h2.2M3.4 9.4h2.2" stroke="#2f78cf" stroke-width="1.1" stroke-linecap="round"/><rect x="7.3" y="3" width="6.2" height="10" rx=".6" fill="#1d2733"/>"##
        ),
    },
    // The menus of the file window.
    Entry {
        key: "Parent Folder",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/><path d="M8 11V7M6.5 8.5L8 7l1.5 1.5"/>"##,
        tango: tango!("go-jump"),
        glossy: concat!(g_folder!(), g_up!()),
    },
    Entry {
        key: "Home Folder",
        line: r##"<path d="M2 8l6-5.5L14 8M4 7v6.5h3v-3.5h2v3.5h3V7"/>"##,
        tango: tango!("folder-new"),
        glossy: r##"<path d="M8 2.6L2.8 7.4v6.6h3.9v-3.8h2.6v3.8h3.9V7.4z" fill="url(#amber)" stroke="#b27208" stroke-width=".8" stroke-linejoin="round"/><path d="M1.2 8.2L8 2l6.8 6.2" stroke="#d63c3c" stroke-width="1.8" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "Refresh",
        line: r##"<path d="M13 8a5 5 0 1 1-1.5-3.6"/><path d="M13 2.5v3h-3"/>"##,
        tango: tango!("view-refresh"),
        glossy: g_refresh!("green", "#2a7c3a"),
    },
    Entry {
        key: "Use sudo",
        line: r##"<path d="M8 1.5l5.5 2v4c0 3.3-2.3 5.8-5.5 7-3.2-1.2-5.5-3.7-5.5-7v-4z"/><path d="M5.5 8l1.8 1.8 3.2-3.3"/>"##,
        tango: tango!("system-lock-screen"),
        glossy: r##"<path d="M8 1.3l5.5 2v4.2c0 3.4-2.4 5.9-5.5 7.2C4.9 13.4 2.5 10.9 2.5 7.5V3.3z" fill="url(#amber)" stroke="#b27208" stroke-width=".8" stroke-linejoin="round"/><path d="M5.5 8l1.8 1.8 3.5-3.5" stroke="#fff" stroke-width="1.6" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "Sort",
        line: r##"<path d="M2 3.5h8M2 8h6M2 12.5h4M12.5 3v10M10.5 11l2 2 2-2"/>"##,
        tango: tango!("go-down"),
        glossy: g_sort!(),
    },
    Entry {
        key: "Select All",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M5 8.2l2 2 4-4.4"/>"##,
        tango: tango!("edit-copy"),
        glossy: r##"<rect x="2" y="2" width="12" height="12" rx="1.8" fill="url(#blue)" stroke="#245fa8" stroke-width=".8"/><path d="M5 8.2l2.1 2.1 4-4.4" stroke="#fff" stroke-width="1.8" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "Invert Selection",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M2.5 13.5l11-11"/>"##,
        tango: tango!("edit-copy"),
        glossy: r##"<rect x="2" y="2" width="12" height="12" rx="1.8" fill="#fff" stroke="#245fa8" stroke-width=".8"/><path d="M2.6 13.4L13.4 2.6v9.6a1.2 1.2 0 0 1-1.2 1.2z" fill="url(#blue)"/>"##,
    },
    Entry {
        key: "Clear Selection",
        line: r##"<rect x="2" y="2" width="12" height="12" rx="1.5" stroke-dasharray="2 1.5"/>"##,
        tango: tango!("process-stop"),
        glossy: concat!(
            r##"<rect x="1.5" y="1.5" width="11" height="11" rx="1.6" fill="#fff" stroke="#5f7691" stroke-width=".9" stroke-dasharray="2 1.3"/>"##,
            g_cross!()
        ),
    },
    Entry {
        key: "Upload",
        line: r##"<path d="M8 13V3M4 7l4-4 4 4"/>"##,
        tango: tango!("go-jump"),
        glossy: r##"<path d="M8 1.2l5.8 6.3h-3.4v6.8H5.6V7.5H2.2z" fill="url(#green)" stroke="#2a7c3a" stroke-width=".8" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "Download",
        line: r##"<path d="M8 3v10M4 9l4 4 4-4"/>"##,
        tango: tango!("go-down"),
        glossy: r##"<path d="M8 14.8l5.8-6.3h-3.4V1.7H5.6v6.8H2.2z" fill="url(#blue)" stroke="#245fa8" stroke-width=".8" stroke-linejoin="round"/>"##,
    },
    Entry {
        key: "View",
        line: r##"<path d="M1.5 8C3 5 5.3 3.5 8 3.5S13 5 14.5 8C13 11 10.7 12.5 8 12.5S3 11 1.5 8z"/><circle cx="8" cy="8" r="2"/>"##,
        tango: tango!("text-x-generic"),
        glossy: r##"<path d="M1 8c1.8-3.3 4.3-5 7-5s5.2 1.7 7 5c-1.8 3.3-4.3 5-7 5s-5.2-1.7-7-5z" fill="#fff" stroke="#5f7691" stroke-width=".8"/><circle cx="8" cy="8" r="3.1" fill="url(#blue)" stroke="#245fa8" stroke-width=".7"/><circle cx="8" cy="8" r="1.3" fill="#1d2733"/><circle cx="7" cy="7" r=".65" fill="#fff"/>"##,
    },
    Entry {
        key: "Edit",
        line: r##"<path d="M3 13l.7-3L11 2.7l2.3 2.3L6 12.3z"/>"##,
        tango: tango!("accessories-text-editor"),
        glossy: g_pencil!(),
    },
    Entry {
        key: "Edit in built-in editor",
        line: r##"<rect x="3" y="2" width="10" height="12" rx="1.5"/><path d="M6 11l.4-1.6 3.8-3.8 1.2 1.2-3.8 3.8z"/>"##,
        tango: tango!("text-editor"),
        glossy: concat!(
            g_sheet!(),
            r##"<path d="M4.8 7h4M4.8 9.3h2.5" stroke="#2f78cf" stroke-width="1.1" stroke-linecap="round"/>"##,
            g_small_pencil!()
        ),
    },
    Entry {
        key: "Open with",
        line: r##"<rect x="2" y="2.5" width="12" height="11" rx="1.5"/><path d="M2 5.5h12M6 9.5h4M8.5 8L10 9.5 8.5 11"/>"##,
        tango: tango!("document-open"),
        glossy: concat!(
            g_window!(),
            r##"<path d="M1.9 5.4h12.2" stroke="#5f7691" stroke-width=".8"/><rect x="2.8" y="6.4" width="10.4" height="6.6" rx=".6" fill="#fff"/>"##,
            g_right!()
        ),
    },
    Entry {
        key: "Rename",
        line: r##"<path d="M3 13l.7-3L11 2.7l2.3 2.3L6 12.3z"/><path d="M9.8 4l2.3 2.3"/>"##,
        tango: tango!("text-editor"),
        glossy: concat!(
            r##"<path d="M8.5 14.3h6" stroke="#5f7691" stroke-width="1.3" stroke-linecap="round"/>"##,
            g_pencil!()
        ),
    },
    Entry {
        key: "New Folder",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z"/><path d="M8 7v4M6 9h4"/>"##,
        tango: tango!("folder-new"),
        glossy: concat!(g_folder!(), g_plus!()),
    },
    Entry {
        key: "Open",
        line: r##"<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1V7H5L3 13z"/><path d="M3 13l2-6h10l-2 6z"/>"##,
        tango: tango!("document-open"),
        glossy: g_folder_open!(),
    },
    Entry {
        key: "Open Terminal",
        line: r##"<rect x="2" y="3" width="12" height="10" rx="1.5"/><path d="M4.5 6.5l2 1.5-2 1.5M8 10h3"/>"##,
        tango: tango!("utilities-terminal"),
        glossy: g_terminal!(),
    },
    Entry {
        key: "Show Hidden Files",
        line: r##"<path d="M1.5 8C3 5 5.3 3.5 8 3.5S13 5 14.5 8C13 11 10.7 12.5 8 12.5S3 11 1.5 8z"/><circle cx="8" cy="8" r="2"/>"##,
        tango: tango!("text-x-generic"),
        glossy: r##"<path d="M1 8c1.8-3.3 4.3-5 7-5s5.2 1.7 7 5c-1.8 3.3-4.3 5-7 5s-5.2-1.7-7-5z" fill="#fff" stroke="#5f7691" stroke-width=".8"/><circle cx="8" cy="8" r="3.1" fill="url(#blue)" stroke="#245fa8" stroke-width=".7"/><circle cx="8" cy="8" r="1.3" fill="#1d2733"/><circle cx="7" cy="7" r=".65" fill="#fff"/>"##,
    },
];

/// The icon sizes, as saved in the settings.
pub const SIZES: &[(&str, &str)] = &[("small", "Small"), ("medium", "Medium"), ("large", "Large")];

/// The size in points of the icons of the menus and of the toolbar.
pub fn sizes(size: &str) -> (f32, f32) {
    match size {
        "small" => (16.0, 20.0),
        "large" => (22.0, 28.0),
        _ => (18.0, 24.0),
    }
}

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

/// The whole SVG text of a glossy picture.
pub fn glossy_svg(key: &str) -> Option<String> {
    entry(key).map(|e| {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">{DEFS}{}</svg>",
            e.glossy
        )
    })
}

/// Soft 3D: the same shapes as Glossy, lit from the top left like soft clay:
/// round gradients, a shadow below and gentle edges.
const DEFS_SOFT: &str = "<defs>\
<filter id=\"sh\" x=\"-20%\" y=\"-20%\" width=\"140%\" height=\"150%\"><feDropShadow dx=\"0\" dy=\".55\" stdDeviation=\".5\" flood-color=\"#10203a\" flood-opacity=\".38\"/></filter>\
<radialGradient id=\"blue\" cx=\".3\" cy=\".22\" r=\".95\"><stop offset=\"0\" stop-color=\"#c9e4ff\"/><stop offset=\".45\" stop-color=\"#6aaaf0\"/><stop offset=\"1\" stop-color=\"#2f68c4\"/></radialGradient>\
<radialGradient id=\"green\" cx=\".3\" cy=\".22\" r=\".95\"><stop offset=\"0\" stop-color=\"#d3f7cf\"/><stop offset=\".45\" stop-color=\"#6fd078\"/><stop offset=\"1\" stop-color=\"#2a8f48\"/></radialGradient>\
<radialGradient id=\"amber\" cx=\".3\" cy=\".22\" r=\".95\"><stop offset=\"0\" stop-color=\"#fff1bd\"/><stop offset=\".45\" stop-color=\"#fbc548\"/><stop offset=\"1\" stop-color=\"#d98a0c\"/></radialGradient>\
<radialGradient id=\"gray\" cx=\".3\" cy=\".22\" r=\".95\"><stop offset=\"0\" stop-color=\"#ffffff\"/><stop offset=\".5\" stop-color=\"#d5deea\"/><stop offset=\"1\" stop-color=\"#8da1ba\"/></radialGradient>\
<radialGradient id=\"red\" cx=\".3\" cy=\".22\" r=\".95\"><stop offset=\"0\" stop-color=\"#ffd0d0\"/><stop offset=\".45\" stop-color=\"#f26f6f\"/><stop offset=\"1\" stop-color=\"#c23030\"/></radialGradient>\
</defs>";

/// The whole SVG text of a Soft 3D picture.
pub fn soft3d_svg(key: &str) -> Option<String> {
    entry(key).map(|e| {
        let body = e
            .glossy
            .replace("stroke-width=\".8\"", "stroke-width=\".55\" stroke-opacity=\".6\"");
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\">{DEFS_SOFT}<g filter=\"url(#sh)\">{body}</g></svg>"
        )
    })
}

/// The picture of an entry in a style; `None` if there is no such entry.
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
        "glossy" => Some(fade(egui::Image::from_bytes(
            format!("bytes://tabterm-glossy-{key}.svg"),
            glossy_svg(key).unwrap_or_default().into_bytes(),
        ))),
        "soft3d" => Some(fade(egui::Image::from_bytes(
            format!("bytes://tabterm-soft3d-{key}.svg"),
            soft3d_svg(key).unwrap_or_default().into_bytes(),
        ))),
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

/// The style and sizes that the main window keeps in the egui memory.
pub fn current(ui: &egui::Ui) -> MenuIcons {
    ui.ctx()
        .data(|d| d.get_temp(egui::Id::NULL))
        .unwrap_or_default()
}

/// The icon of a menu entry at the size of menu icons.
pub fn menu_icon(ui: &egui::Ui, key: &str, enabled: bool) -> Option<egui::Image<'static>> {
    let icons = current(ui);
    let size = icons.menu_size();
    icon(ui, &icons, key, enabled).map(|i| i.fit_to_exact_size(Vec2::splat(size)))
}

/// A menu entry with its icon; `key` names the icon, `label` is the text.
pub fn button(ui: &mut egui::Ui, key: &str, label: &str, enabled: bool) -> egui::Response {
    crate::menu::Item::new(key, crate::lang::tr(label))
        .enabled(enabled)
        .show(ui)
}

/// A menu entry with its icon and a shortcut shown on the right as keycaps.
pub fn button_keys(
    ui: &mut egui::Ui,
    key: &str,
    label: &str,
    shortcut: &str,
    enabled: bool,
) -> egui::Response {
    crate::menu::Item::new(key, crate::lang::tr(label))
        .enabled(enabled)
        .keys(shortcut)
        .show(ui)
}

/// A menu entry that closes, quits or deletes: red on hover.
pub fn danger(ui: &mut egui::Ui, key: &str, label: &str, enabled: bool) -> egui::Response {
    crate::menu::Item::new(key, crate::lang::tr(label))
        .enabled(enabled)
        .danger()
        .show(ui)
}

/// A menu entry that turns something on or off, with a switch.
pub fn toggle(ui: &mut egui::Ui, key: &str, label: &str, on: &mut bool) -> egui::Response {
    let mut response = crate::menu::Item::new(key, crate::lang::tr(label))
        .switch(*on)
        .show(ui);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

/// A submenu with an icon.
pub fn submenu<R>(
    ui: &mut egui::Ui,
    key: &str,
    label: &str,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    crate::menu::submenu(ui, key, &crate::lang::tr(label), add_contents)
}

impl MenuIcons {
    pub fn menu_size(&self) -> f32 {
        sizes(&self.size).0
    }

    pub fn tool_size(&self) -> f32 {
        sizes(&self.size).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_soft3d_picture_is_good_svg() {
        for key in keys() {
            let svg = soft3d_svg(key).unwrap();
            assert!(
                egui_extras::image::load_svg_bytes(svg.as_bytes(), &Default::default()).is_ok(),
                "{key}"
            );
        }
    }

    #[test]
    fn every_glossy_picture_is_good_svg() {
        for key in keys() {
            let svg = glossy_svg(key).unwrap();
            assert!(
                egui_extras::image::load_svg_bytes(svg.as_bytes(), &Default::default()).is_ok(),
                "{key}"
            );
        }
    }

    #[test]
    fn keys_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for key in keys() {
            assert!(seen.insert(key), "{key}");
        }
    }

    /// Writes every glossy picture to `$TABTERM_ICON_SHEET` as one PNG, to look at.
    #[test]
    #[ignore]
    fn icon_sheet() {
        let Ok(out) = std::env::var("TABTERM_ICON_SHEET") else {
            return;
        };
        let side: u32 = std::env::var("TABTERM_ICON_PX")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(48);
        let all: Vec<_> = keys().collect();
        let cols = 10u32;
        let cell = side + 12;
        let rows = (all.len() as u32).div_ceil(cols);
        let mut sheet = image::RgbaImage::from_pixel(
            cols * cell,
            rows * cell,
            image::Rgba([0x27, 0x2b, 0x33, 255]),
        );
        for (n, key) in all.iter().enumerate() {
            let svg = if std::env::var("TABTERM_SOFT").is_ok() {
                soft3d_svg(key).unwrap()
            } else {
                glossy_svg(key).unwrap()
            };
            let img = egui_extras::image::load_svg_bytes_with_size(
                svg.as_bytes(),
                egui::SizeHint::Size {
                    width: side,
                    height: side,
                    maintain_aspect_ratio: true,
                },
                &Default::default(),
            )
            .unwrap();
            let (x0, y0) = ((n as u32 % cols) * cell + 6, (n as u32 / cols) * cell + 6);
            for (i, px) in img.pixels().iter().enumerate() {
                let (x, y) = (i as u32 % img.width() as u32, i as u32 / img.width() as u32);
                let [r, g, b, a] = px.to_srgba_unmultiplied();
                let dst = sheet.get_pixel_mut(x0 + x, y0 + y);
                let a = a as u32;
                for (d, s) in dst.0.iter_mut().zip([r, g, b]) {
                    *d = ((s as u32 * a + *d as u32 * (255 - a)) / 255) as u8;
                }
            }
        }
        sheet.save(out).unwrap();
    }
}
