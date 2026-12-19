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
        "Monokai",
        0x272822,
        0xf8f8f2,
        0xf8f8f0,
        0x49483e,
        [
            0x272822, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf8f8f2,
            0x75715e, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf9f8f5,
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

/// Themes the user keeps as files in the `themes` folder.
static CUSTOM: std::sync::Mutex<Vec<&'static Scheme>> = std::sync::Mutex::new(Vec::new());

/// The built-in schemes followed by the custom ones.
pub fn all() -> Vec<&'static Scheme> {
    let custom = CUSTOM.lock().map(|c| c.clone()).unwrap_or_default();
    SCHEMES.iter().chain(custom).collect()
}

pub fn find(name: &str) -> &'static Scheme {
    all()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or(&SCHEMES[0])
}

pub fn dir_of(sessions: &std::path::Path) -> std::path::PathBuf {
    sessions.with_file_name("themes")
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ThemeFile {
    name: String,
    background: String,
    foreground: String,
    cursor: Option<String>,
    selection: Option<String>,
    /// 16 colours: black, red, green, yellow, blue, magenta, cyan, white, then
    /// the same eight in their bright form.
    ansi: Vec<String>,
}

fn color(text: &str) -> Result<u32, String> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return Err(format!("\"{text}\" is not a colour like #rrggbb"));
    }
    u32::from_str_radix(hex, 16).map_err(|_| format!("\"{text}\" is not a colour like #rrggbb"))
}

fn parse(text: &str) -> Result<Scheme, String> {
    let file: ThemeFile = toml::from_str(text).map_err(|e| e.to_string())?;
    let name = file.name.trim();
    if name.is_empty() {
        return Err("the name is empty".into());
    }
    if file.ansi.len() != 16 {
        return Err(format!("ansi needs 16 colours, found {}", file.ansi.len()));
    }
    let mut ansi = [0u32; 16];
    for (slot, text) in ansi.iter_mut().zip(&file.ansi) {
        *slot = color(text)?;
    }
    let foreground = color(&file.foreground)?;
    Ok(Scheme {
        // Kept for the rest of the run; a theme file is small.
        name: Box::leak(name.to_string().into_boxed_str()),
        background: rgb(color(&file.background)?),
        foreground: rgb(foreground),
        cursor: rgb(file
            .cursor
            .as_deref()
            .map(color)
            .transpose()?
            .unwrap_or(foreground)),
        selection: rgb(file
            .selection
            .as_deref()
            .map(color)
            .transpose()?
            .unwrap_or(0x2d4f7c)),
        ansi,
    })
}

/// Reads every `*.toml` file of the folder; returns what could not be read.
pub fn load_custom(dir: &std::path::Path) -> Vec<String> {
    let mut problems = Vec::new();
    let mut found: Vec<&'static Scheme> = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    for path in files {
        let label = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let label = label.unwrap_or_default();
        match std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| parse(&t))
        {
            Ok(scheme) => {
                if SCHEMES.iter().any(|s| s.name == scheme.name)
                    || found.iter().any(|s| s.name == scheme.name)
                {
                    problems.push(format!("{label}: the name \"{}\" is taken", scheme.name));
                } else {
                    found.push(Box::leak(Box::new(scheme)));
                }
            }
            Err(e) => problems.push(format!("{label}: {e}")),
        }
    }
    if let Ok(mut custom) = CUSTOM.lock() {
        *custom = found;
    }
    problems
}

/// Text of a theme file for `scheme`, to start a custom theme from.
pub fn template(scheme: &Scheme, name: &str) -> String {
    let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let file = ThemeFile {
        name: name.to_string(),
        background: hex(scheme.background),
        foreground: hex(scheme.foreground),
        cursor: Some(hex(scheme.cursor)),
        selection: Some(hex(scheme.selection)),
        ansi: (0..16).map(|i| hex(scheme.ansi(i))).collect(),
    };
    toml::to_string_pretty(&file).unwrap_or_default()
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
    v.menu_corner_radius = CornerRadius::same(12);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_reads_back_as_the_same_theme() {
        let text = template(find("Monokai"), "Copy of Monokai");
        let scheme = parse(&text).expect("the template parses");
        assert_eq!(scheme.name, "Copy of Monokai");
        assert_eq!(scheme.background, find("Monokai").background);
        assert_eq!(scheme.ansi, find("Monokai").ansi);
    }

    #[test]
    fn a_bad_theme_is_refused_with_a_reason() {
        assert!(
            parse("name = \"x\"\nbackground = \"#000000\"\nforeground = \"#ffffff\"\nansi = []")
                .is_err()
        );
        assert!(parse("name = \"\"\nbackground = \"#000\"").is_err());
    }
}
