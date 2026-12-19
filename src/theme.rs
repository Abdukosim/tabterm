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
#[derive(Clone)]
pub struct Palette {
    pub dark: bool,
    pub panel: Color32,
    pub window: Color32,
    pub sunken: Color32,
    pub faint: Color32,
    pub text: Color32,
    pub weak_text: Color32,
    pub line: Color32,
    pub button: Color32,
    pub button_hover: Color32,
    pub accent: Color32,
}

/// The interface themes of Options: key and name.
pub const THEMES: &[(&str, &str)] = &[
    ("dark", "Dark"),
    ("light_clean", "Light Clean"),
    ("light_soft", "Light Soft"),
    ("midnight", "Midnight"),
    ("nord", "Nord / Slate"),
    ("custom", "Custom"),
];

/// The user's own colours for the Custom theme.
#[derive(Clone, Default)]
pub struct CustomColors {
    pub accent: String,
    pub background: String,
    pub panel: String,
}

fn rgb3(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn parse_hex(text: &str) -> Option<Color32> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn luminance(c: Color32) -> f32 {
    0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b())
}

/// Whether the theme has a dark background.
pub fn is_dark(theme: &str, custom: &CustomColors) -> bool {
    palette(theme, custom).dark
}

pub fn palette(theme: &str, custom: &CustomColors) -> Palette {
    let c = rgb3;
    match theme {
        "light_clean" => Palette {
            dark: false,
            panel: c(0xe9, 0xeb, 0xee),
            window: c(0xf1, 0xf3, 0xf5),
            sunken: c(0xf4, 0xf5, 0xf7),
            faint: c(0xe0, 0xe3, 0xe8),
            text: c(0x22, 0x26, 0x2b),
            weak_text: c(0x66, 0x6e, 0x78),
            line: c(0xc3, 0xc8, 0xce),
            button: c(0xf2, 0xf3, 0xf5),
            button_hover: c(0xdf, 0xec, 0xf8),
            accent: c(0x2f, 0x8f, 0xd8),
        },
        "light_soft" => Palette {
            dark: false,
            panel: c(0xec, 0xe9, 0xe4),
            window: c(0xf3, 0xf0, 0xeb),
            sunken: c(0xf5, 0xf3, 0xef),
            faint: c(0xe3, 0xdf, 0xd8),
            text: c(0x2b, 0x28, 0x24),
            weak_text: c(0x7a, 0x74, 0x6b),
            line: c(0xcd, 0xc7, 0xbe),
            button: c(0xf4, 0xf1, 0xec),
            button_hover: c(0xec, 0xe3, 0xd4),
            accent: c(0xd1, 0x7a, 0x3a),
        },
        "midnight" => Palette {
            dark: true,
            panel: c(0x0b, 0x0e, 0x14),
            window: c(0x10, 0x14, 0x1c),
            sunken: c(0x07, 0x09, 0x0e),
            faint: c(0x0d, 0x11, 0x18),
            text: c(0xe8, 0xec, 0xf4),
            weak_text: c(0x7f, 0x8a, 0xa0),
            line: c(0x23, 0x2a, 0x3a),
            button: c(0x16, 0x1c, 0x28),
            button_hover: c(0x1f, 0x27, 0x38),
            accent: c(0x21, 0xd4, 0xfd),
        },
        "nord" => Palette {
            dark: true,
            panel: c(0x2e, 0x34, 0x40),
            window: c(0x3b, 0x42, 0x52),
            sunken: c(0x28, 0x2d, 0x37),
            faint: c(0x32, 0x39, 0x46),
            text: c(0xd8, 0xde, 0xe9),
            weak_text: c(0x8d, 0x97, 0xaa),
            line: c(0x43, 0x4c, 0x5e),
            button: c(0x3b, 0x42, 0x52),
            button_hover: c(0x43, 0x4c, 0x5e),
            accent: c(0x88, 0xc0, 0xd0),
        },
        "custom" => {
            let accent = parse_hex(&custom.accent).unwrap_or(c(0x3d, 0xae, 0xe9));
            let back = parse_hex(&custom.background).unwrap_or(c(0x20, 0x26, 0x38));
            let panel = parse_hex(&custom.panel).unwrap_or(back);
            let dark = luminance(back) < 128.0;
            let up = |x: Color32, t: f32| {
                x.lerp_to_gamma(if dark { Color32::WHITE } else { Color32::BLACK }, t)
            };
            Palette {
                dark,
                panel,
                window: back,
                sunken: panel
                    .lerp_to_gamma(if dark { Color32::BLACK } else { Color32::WHITE }, 0.35),
                faint: up(panel, 0.04),
                text: if dark {
                    c(0xe6, 0xe9, 0xf0)
                } else {
                    c(0x23, 0x26, 0x29)
                },
                weak_text: if dark {
                    c(0x8f, 0x99, 0xad)
                } else {
                    c(0x6b, 0x73, 0x7b)
                },
                line: up(panel, 0.14),
                button: up(back, 0.06),
                button_hover: up(back, 0.12),
                accent,
            }
        }
        // "dark" and anything unknown.
        _ => Palette {
            dark: true,
            panel: c(0x1b, 0x20, 0x30),
            window: c(0x20, 0x26, 0x38),
            sunken: c(0x14, 0x18, 0x24),
            faint: c(0x1a, 0x1f, 0x2d),
            text: c(0xe6, 0xe9, 0xf0),
            weak_text: c(0x8f, 0x99, 0xad),
            line: c(0x35, 0x3d, 0x54),
            button: c(0x2a, 0x31, 0x46),
            button_hover: c(0x35, 0x3e, 0x58),
            accent: c(0x3d, 0xae, 0xe9),
        },
    }
}

/// How the cards and frames look. Chosen in Options, read anywhere through
/// [`skin`].
#[derive(Clone)]
pub struct Skin {
    pub dark: bool,
    pub accent: Color32,
    pub line: Color32,
    pub panel: Color32,
    /// 1..=5, see [`FRAME_STYLES`].
    pub frame_style: u8,
    pub thickness: f32,
    pub radius: f32,
    /// `None`: the colour follows the session or the theme.
    pub frame_color: Option<Color32>,
    pub widget: Widget,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Widget {
    Flat,
    Soft,
    Curve,
}

impl Widget {
    pub fn from_key(key: &str) -> Self {
        match key {
            "soft" => Widget::Soft,
            "curve" => Widget::Curve,
            _ => Widget::Flat,
        }
    }
}

pub const WIDGET_STYLES: &[(&str, &str)] =
    &[("flat", "Flat"), ("soft", "Soft"), ("curve", "Curve")];

pub const FRAME_STYLES: &[&str] = &[
    "Thin soft line",
    "Card with shadow, no line",
    "Two layers",
    "Accent line on top",
    "Active panel in the session color",
];

impl Default for Skin {
    fn default() -> Self {
        let p = palette("dark", &CustomColors::default());
        Skin {
            dark: true,
            accent: p.accent,
            line: p.line,
            panel: p.panel,
            frame_style: 1,
            thickness: 1.0,
            radius: 10.0,
            frame_color: None,
            widget: Widget::Flat,
        }
    }
}

fn skin_id() -> egui::Id {
    egui::Id::NULL
}

pub fn set_skin(ctx: &egui::Context, skin: Skin) {
    ctx.data_mut(|d| d.insert_temp(skin_id(), skin));
}

pub fn skin(ctx: &egui::Context) -> Skin {
    ctx.data(|d| d.get_temp::<Skin>(skin_id()))
        .unwrap_or_default()
}

/// A card for a pane or a panel. `tint` is the colour of the session or side
/// (the frame colour of Options wins over it); `fill` is the background.
pub fn card<R>(
    ui: &mut egui::Ui,
    tint: Option<Color32>,
    fill: Color32,
    active: bool,
    margin: egui::Margin,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    use egui::{CornerRadius, Frame, Shadow, Stroke};
    let skin = skin(ui.ctx());
    let color = skin.frame_color.or(tint).unwrap_or(skin.line);
    let accent = skin.frame_color.or(tint).unwrap_or(skin.accent);
    let radius = CornerRadius::same(skin.radius.round().clamp(0.0, 30.0) as u8);
    let t = skin.thickness.max(0.0);
    let soft = |c: Color32, k: f32| c.gamma_multiply(k);
    match skin.frame_style {
        2 => Frame::new()
            .fill(fill)
            .corner_radius(radius)
            .inner_margin(margin)
            .shadow(Shadow {
                offset: [0, 2],
                blur: 10,
                spread: 0,
                color: Color32::from_black_alpha(if skin.dark { 140 } else { 55 }),
            })
            .show(ui, add),
        3 => {
            let r = Frame::new()
                .fill(skin.panel.lerp_to_gamma(color, 0.1))
                .stroke(Stroke::new(t, soft(color, if active { 0.9 } else { 0.5 })))
                .corner_radius(radius)
                .inner_margin(egui::Margin::same(3))
                .show(ui, |ui| {
                    Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(t, soft(color, 0.3)))
                        .corner_radius(CornerRadius::same(
                            skin.radius.round().clamp(0.0, 30.0).max(3.0) as u8 - 2,
                        ))
                        .inner_margin(margin)
                        .show(ui, add)
                        .inner
                });
            egui::InnerResponse::new(r.inner, r.response)
        }
        4 => {
            let r = Frame::new()
                .fill(fill)
                .stroke(Stroke::new(t, soft(color, if active { 0.9 } else { 0.45 })))
                .corner_radius(radius)
                .inner_margin(margin)
                .show(ui, add);
            let rect = r.response.rect;
            let w = (t * 2.0).max(2.0);
            ui.painter().rect_filled(
                egui::Rect::from_min_max(
                    rect.left_top() + egui::vec2(radius.nw as f32 * 0.6, 0.0),
                    egui::pos2(rect.right() - radius.ne as f32 * 0.6, rect.top() + w),
                ),
                CornerRadius::same(1),
                accent,
            );
            r
        }
        5 => Frame::new()
            .fill(fill)
            .stroke(if active {
                Stroke::new((t * 1.6).max(1.0), accent)
            } else {
                Stroke::new(t, soft(skin.line, 0.8))
            })
            .corner_radius(radius)
            .inner_margin(margin)
            .show(ui, add),
        // 1, and anything unknown.
        _ => Frame::new()
            .fill(fill)
            .stroke(Stroke::new(
                if active { t * 1.5 } else { t },
                soft(color, if active { 0.95 } else { 0.45 }),
            ))
            .corner_radius(radius)
            .inner_margin(margin)
            .show(ui, add),
    }
}

/// The frame around a terminal in the colour of its session.
pub fn paint_terminal_frame(ui: &egui::Ui, rect: egui::Rect, session: Color32) {
    use egui::{CornerRadius, Stroke, StrokeKind};
    let skin = skin(ui.ctx());
    let color = skin.frame_color.unwrap_or(session);
    let radius = CornerRadius::same(skin.radius.round().clamp(0.0, 30.0) as u8);
    let t = skin.thickness.max(0.5);
    let rect = rect.shrink(1.0);
    let painter = ui.painter();
    match skin.frame_style {
        2 => {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(t, color.gamma_multiply(0.25)),
                StrokeKind::Inside,
            );
        }
        3 => {
            painter.rect_stroke(rect, radius, Stroke::new(t, color), StrokeKind::Inside);
            painter.rect_stroke(
                rect.shrink(t + 2.0),
                CornerRadius::same(radius.nw.saturating_sub(2)),
                Stroke::new(t, color.gamma_multiply(0.35)),
                StrokeKind::Inside,
            );
        }
        4 => {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(t, color.gamma_multiply(0.5)),
                StrokeKind::Inside,
            );
            painter.rect_filled(
                egui::Rect::from_min_max(
                    rect.left_top() + egui::vec2(8.0, 0.0),
                    egui::pos2(rect.right() - 8.0, rect.top() + (t * 2.0).max(2.0)),
                ),
                CornerRadius::same(1),
                color,
            );
        }
        _ => {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(if skin.frame_style == 5 { t * 1.6 } else { t }, color),
                StrokeKind::Inside,
            );
        }
    }
}

/// The light of the Soft and Curve widget styles: a gentle sheen over the
/// upper half of `rect` (already painted), and for Curve a dark edge below.
pub fn sheen(ui: &egui::Ui, rect: egui::Rect, radius: f32) {
    use egui::epaint::{Mesh, Vertex};
    let skin = skin(ui.ctx());
    if skin.widget == Widget::Flat || rect.height() < 6.0 {
        return;
    }
    let k = if skin.widget == Widget::Curve {
        1.0
    } else {
        0.5
    };
    let top = if skin.dark { 34.0 } else { 120.0 } * k;
    let inset = (radius * 0.6).min(rect.width() / 2.0);
    let r = egui::Rect::from_min_max(
        egui::pos2(rect.left() + inset, rect.top() + 1.0),
        egui::pos2(rect.right() - inset, rect.top() + rect.height() * 0.55),
    );
    let hi = Color32::from_white_alpha(top as u8);
    let lo = Color32::from_white_alpha(0);
    let uv = egui::epaint::WHITE_UV;
    let mut mesh = Mesh::default();
    for (pos, color) in [
        (r.left_top(), hi),
        (r.right_top(), hi),
        (r.right_bottom(), lo),
        (r.left_bottom(), lo),
    ] {
        mesh.vertices.push(Vertex { pos, uv, color });
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    ui.painter().add(egui::Shape::mesh(mesh));
    if skin.widget == Widget::Curve {
        let y = rect.bottom() - 1.5;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + inset, y),
                egui::pos2(rect.right() - inset, y),
            ],
            egui::Stroke::new(
                1.0,
                Color32::from_black_alpha(if skin.dark { 70 } else { 38 }),
            ),
        );
    }
}

/// The look of tabterm: rounded, soft colours.
pub fn style_interface(style: &mut egui::Style, p: &Palette, size: f32, widget: Widget) {
    use egui::{CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};
    let dark = p.dark;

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
    v.window_corner_radius = CornerRadius::same(12);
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
    v.selection.stroke = Stroke::new(
        1.0,
        if luminance(p.accent) > 150.0 {
            Color32::BLACK
        } else {
            Color32::WHITE
        },
    );
    v.text_cursor.stroke = Stroke::new(1.5, p.accent);

    let radius = CornerRadius::same(match widget {
        Widget::Flat => 6,
        Widget::Soft => 8,
        Widget::Curve => 5,
    });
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
    if widget == Widget::Curve {
        // A little relief: darker edges, a lit hover.
        let edge = p
            .line
            .lerp_to_gamma(Color32::BLACK, if dark { 0.35 } else { 0.18 });
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, edge);
        v.widgets.open.bg_stroke = Stroke::new(1.0, edge);
        v.widgets.hovered.weak_bg_fill = p.button_hover.lerp_to_gamma(Color32::WHITE, 0.06);
        style.spacing.scroll.bar_width = 12.0;
    }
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

    #[test]
    fn light_themes_are_never_pure_white() {
        for name in ["light_clean", "light_soft"] {
            let p = palette(name, &CustomColors::default());
            assert!(!p.dark);
            for c in [p.panel, p.window, p.sunken, p.faint, p.button] {
                assert_ne!(c, Color32::WHITE, "{name}");
                assert!(c.r() < 0xfa || c.g() < 0xfa || c.b() < 0xfa, "{name}");
            }
        }
    }

    #[test]
    fn a_custom_theme_follows_its_background() {
        let mut custom = CustomColors {
            accent: "#ff8800".into(),
            background: "#f0f0f0".into(),
            panel: "#e8e8e8".into(),
        };
        assert!(!is_dark("custom", &custom));
        custom.background = "#101820".into();
        assert!(is_dark("custom", &custom));
        assert!(is_dark("midnight", &custom));
    }
}
