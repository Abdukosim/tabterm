//! Terminal colour schemes.

use eframe::egui::{self, Color32};

#[derive(Clone)]
pub struct Scheme {
    pub name: &'static str,
    pub background: Color32,
    pub foreground: Color32,
    pub cursor: Color32,
    pub selection: Color32,
    /// The 16 ANSI colours.
    pub ansi: [u32; 16],
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Scheme {
    pub fn ansi(&self, index: usize) -> Color32 {
        rgb(self.ansi[index & 15])
    }
}

const STANDARD: [u32; 16] = [
    0x1c1f26, 0xcd4a4a, 0x4eb05c, 0xc7a23a, 0x4a7fd6, 0xa862c4, 0x3aa7b5, 0xc4c8d0, 0x686f7d,
    0xf06c6c, 0x71d47f, 0xecc85a, 0x6fa3f5, 0xcb85e6, 0x5ccbda, 0xf4f6fa,
];
const SOLARIZED: [u32; 16] = [
    0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5, 0x586e75,
    0xcb4b16, 0x859900, 0xb58900, 0x268bd2, 0x6c71c4, 0x2aa198, 0x93a1a1,
];

const fn scheme(
    name: &'static str,
    background: u32,
    foreground: u32,
    cursor: u32,
    selection: u32,
    ansi: [u32; 16],
) -> Scheme {
    Scheme {
        name,
        background: rgb(background),
        foreground: rgb(foreground),
        cursor: rgb(cursor),
        selection: rgb(selection),
        ansi,
    }
}

pub const SCHEMES: &[Scheme] = &[
    scheme("Dark", 0x101216, 0xd0d4da, 0xd0d4da, 0x2d4f7c, STANDARD),
    scheme(
        "Desert",
        0x333333,
        0xffffff,
        0xf0e68c,
        0x6b6b2f,
        [
            0x4d4d4d, 0xff6b6b, 0x9acd32, 0xf0e68c, 0x87ceeb, 0xffa0a0, 0xffd700, 0xf5deb3,
            0x7f7f7f, 0xff8787, 0x98fb98, 0xffff9e, 0xadd8ff, 0xffc0c0, 0xffe34d, 0xffffff,
        ],
    ),
    scheme(
        "Light",
        0xffffff,
        0x1f2328,
        0x1f2328,
        0xbcd6fb,
        [
            0x24292f, 0xcf222e, 0x116329, 0x7d4e00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781,
            0x57606a, 0xa40e26, 0x1a7f37, 0x633c01, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f,
        ],
    ),
    scheme(
        "Solarized Dark",
        0x002b36,
        0x93a1a1,
        0x93a1a1,
        0x0f4b5a,
        SOLARIZED,
    ),
    scheme(
        "Solarized Light",
        0xfdf6e3,
        0x586e75,
        0x586e75,
        0xd9d2c0,
        SOLARIZED,
    ),
    scheme(
        "Dracula",
        0x282a36,
        0xf8f8f2,
        0xf8f8f2,
        0x44475a,
        [
            0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
            0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
        ],
    ),
    scheme(
        "Nord",
        0x2e3440,
        0xd8dee9,
        0xd8dee9,
        0x434c5e,
        [
            0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
            0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
        ],
    ),
    scheme(
        "Green on Black",
        0x000000,
        0x33ff66,
        0x33ff66,
        0x14532d,
        STANDARD,
    ),
];

pub fn find(name: &str) -> &'static Scheme {
    SCHEMES
        .iter()
        .find(|s| s.name == name)
        .unwrap_or(&SCHEMES[0])
}

/// The colour with some transparency, so it blends with what is below.
fn tint(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// Colours of the interface (not of the terminal).
struct Palette {
    panel: Color32,
    window: Color32,
    sunken: Color32,
    faint: Color32,
    text: Color32,
    weak_text: Color32,
    line: Color32,
    button: Color32,
    button_hover: Color32,
    accent: Color32,
}

fn palette(dark: bool) -> Palette {
    // Colours of the KDE Breeze themes, so tabterm sits well on a Qt desktop.
    let c = |r, g, b| Color32::from_rgb(r, g, b);
    if dark {
        Palette {
            panel: c(0x31, 0x36, 0x3b),
            window: c(0x31, 0x36, 0x3b),
            sunken: c(0x23, 0x26, 0x29),
            faint: c(0x2a, 0x2e, 0x32),
            text: c(0xef, 0xf0, 0xf1),
            weak_text: c(0xa1, 0xa9, 0xb1),
            line: c(0x4d, 0x54, 0x5b),
            button: c(0x3b, 0x42, 0x48),
            button_hover: c(0x44, 0x4b, 0x52),
            accent: c(0x3d, 0xae, 0xe9),
        }
    } else {
        Palette {
            panel: c(0xef, 0xf0, 0xf1),
            window: c(0xef, 0xf0, 0xf1),
            sunken: c(0xfc, 0xfc, 0xfc),
            faint: c(0xe5, 0xe7, 0xe9),
            text: c(0x23, 0x26, 0x29),
            weak_text: c(0x6b, 0x73, 0x7b),
            line: c(0xbc, 0xc0, 0xc4),
            button: c(0xf4, 0xf5, 0xf6),
            button_hover: c(0xe3, 0xf1, 0xfa),
            accent: c(0x3d, 0xae, 0xe9),
        }
    }
}

/// The look of tabterm: flat and square like a Qt (KDE Breeze) application.
pub fn style_interface(style: &mut egui::Style, dark: bool, size: f32) {
    use egui::{CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};
    let p = palette(dark);

    style.spacing.item_spacing = egui::vec2(6.0, 4.0);
    style.spacing.button_padding = egui::vec2(8.0, 3.0);
    style.spacing.interact_size.y = (size + 11.0).max(22.0);
    // Menus and drop-down lists: air around the items, and between them.
    style.spacing.menu_margin = Margin::symmetric(10, 8);
    style.spacing.menu_spacing = 3.0;
    style.spacing.window_margin = Margin::same(10);
    style.spacing.indent = 16.0;
    // Bars that are always there, like in a Qt program.
    style.spacing.scroll = egui::style::ScrollStyle::solid();
    style.spacing.scroll.bar_width = 10.0;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(size + 4.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(size, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(size, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new((size - 1.0).max(8.0), FontFamily::Proportional),
    );

    let v = &mut style.visuals;
    v.panel_fill = p.panel;
    v.window_fill = p.window;
    v.extreme_bg_color = p.sunken;
    v.faint_bg_color = p.faint;
    v.hyperlink_color = p.accent;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(3);
    v.menu_corner_radius = CornerRadius::same(2);
    v.window_shadow = egui::Shadow {
        offset: [0, 2],
        blur: 10,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 120 } else { 50 }),
    };
    v.popup_shadow = egui::Shadow {
        offset: [0, 1],
        blur: 6,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 110 } else { 40 }),
    };
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.text_cursor.stroke = Stroke::new(1.5, p.accent);

    let radius = CornerRadius::same(3);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.weak_bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    // Also the rail of sliders and the box of check marks.
    w.inactive.bg_fill = p.line;
    w.inactive.weak_bg_fill = p.button;
    w.inactive.bg_stroke = Stroke::new(1.0, p.line);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);
    w.hovered.bg_fill = p.accent;
    w.hovered.weak_bg_fill = p.button_hover;
    w.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    w.hovered.fg_stroke = Stroke::new(1.5, p.text);
    w.active.bg_fill = tint(p.accent, 80);
    w.active.weak_bg_fill = tint(p.accent, 80);
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.5, p.text);
    w.open.bg_fill = p.button_hover;
    w.open.weak_bg_fill = p.button_hover;
    w.open.bg_stroke = Stroke::new(1.0, p.line);
    w.open.fg_stroke = Stroke::new(1.0, p.text);
    for state in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    // Separators and group frames use the noninteractive stroke; keep them soft.
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    v.override_text_color = None;
    v.weak_text_color = Some(p.weak_text);
}
