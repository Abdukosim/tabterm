//! The look of tabterm's menus: rounded entries with a coloured hover
//! "pill", section headers, shortcuts drawn as keycaps, switches instead of
//! ticks, round marks for a choice of one, a red hover for entries that
//! close or delete things, a context header above right-click menus and a
//! thin blue-to-teal line at the top of each menu.
//!
//! Outside a menu the entries fall back to plain buttons, so the same
//! helpers can be used in a panel.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};

/// Blue of the accent line, at its left end.
pub const ACCENT: Color32 = Color32::from_rgb(0x3d, 0xae, 0xe9);
/// Teal of the accent line, at its right end.
pub const TEAL: Color32 = Color32::from_rgb(0x2e, 0xd3, 0xb7);
const RED: Color32 = Color32::from_rgb(0xe5, 0x48, 0x4d);
/// The widest a menu entry or header grows; longer names end in `…`.
pub const MAX_WIDTH: f32 = 300.0;

/// Colours of the icon badges.
const BADGES: [Color32; 6] = [
    Color32::from_rgb(0x3d, 0x8f, 0xe9),
    Color32::from_rgb(0x2f, 0xb8, 0x7a),
    Color32::from_rgb(0xe0, 0x9a, 0x2c),
    Color32::from_rgb(0x9b, 0x6b, 0xe8),
    Color32::from_rgb(0x2a, 0xb5, 0xc4),
    Color32::from_rgb(0xe0, 0x6a, 0x8a),
];

/// The badge colour of an icon: red for dangerous entries, else one of a
/// few, always the same for the same icon.
fn badge_color(key: &str, kind: Kind) -> Color32 {
    if kind == Kind::Danger {
        return RED;
    }
    let hash = key
        .bytes()
        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    BADGES[hash as usize % BADGES.len()]
}

/// `text` cut with `…` so that it fits in `max` points.
pub fn ellipsize(ui: &Ui, text: &str, font: &FontId, max: f32) -> String {
    let width = |t: &str| {
        ui.painter()
            .layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE)
            .size()
            .x
    };
    if width(text) <= max {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cut: String = chars[..mid].iter().collect::<String>() + "…";
        if width(&cut) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo]
        .iter()
        .collect::<String>()
        .trim_end()
        .to_string()
        + "…"
}

/// How an entry looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Normal,
    /// Closes, quits or deletes: red on hover.
    Danger,
    /// The main thing to do here: in the accent colour.
    Main,
}

/// What stands on the right of an entry.
#[derive(Clone, Debug, Default)]
enum Right {
    #[default]
    None,
    Keys(Vec<String>),
    Switch(bool),
    Radio(bool),
    Chevron,
}

/// An entry of a menu.
pub struct Item {
    icon: Option<String>,
    label: String,
    enabled: bool,
    kind: Kind,
    right: Right,
    dot: Option<Color32>,
}

impl Item {
    /// `icon` names the icon (see `iconset`), `label` is the text, already
    /// translated.
    pub fn new(icon: &str, label: impl Into<String>) -> Self {
        Self {
            icon: (!icon.is_empty()).then(|| icon.to_string()),
            label: label.into(),
            enabled: true,
            kind: Kind::Normal,
            right: Right::None,
            dot: None,
        }
    }

    /// A coloured dot in front of the text, like the choices of a colour menu.
    pub fn dot(mut self, color: Color32) -> Self {
        self.dot = Some(color);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    pub fn danger(self) -> Self {
        self.kind(Kind::Danger)
    }

    pub fn main(self) -> Self {
        self.kind(Kind::Main)
    }

    /// The shortcut, like `Ctrl+Shift+T`; each key becomes a keycap.
    pub fn keys(mut self, shortcut: &str) -> Self {
        let keys = split_keys(shortcut);
        if !keys.is_empty() {
            self.right = Right::Keys(keys);
        }
        self
    }

    /// A switch on the right that shows whether it is on.
    pub fn switch(mut self, on: bool) -> Self {
        self.right = Right::Switch(on);
        self
    }

    /// A round mark: one of several choices.
    pub fn radio(mut self, selected: bool) -> Self {
        self.right = Right::Radio(selected);
        self
    }

    fn chevron(mut self) -> Self {
        self.right = Right::Chevron;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        if egui::containers::menu::is_in_menu(ui) {
            self.paint(ui)
        } else {
            self.plain(ui)
        }
    }

    /// Outside a menu: an ordinary button.
    fn plain(&self, ui: &mut Ui) -> Response {
        let label = match &self.right {
            Right::Switch(true) | Right::Radio(true) => format!("✔ {}", self.label),
            _ => self.label.clone(),
        };
        let mut button = match self
            .icon
            .as_deref()
            .and_then(|key| crate::iconset::menu_icon(ui, key, self.enabled))
        {
            Some(image) => egui::Button::image_and_text(image, label),
            None => egui::Button::new(label),
        };
        if let Right::Keys(keys) = &self.right {
            button = button.shortcut_text(keys.join("+"));
        }
        ui.add_enabled(self.enabled, button)
    }

    fn paint(&self, ui: &mut Ui) -> Response {
        top_line(ui);
        let icons = crate::iconset::current(ui);
        let icon_size = icons.menu_size();
        let font = egui::TextStyle::Button.resolve(ui.style());
        let small = FontId::proportional((font.size * 0.72).max(9.0));
        let text_color = self.text_color(ui, false);
        let right_reserve = match &self.right {
            Right::None => 0.0,
            Right::Keys(_) => 110.0,
            _ => 48.0,
        };
        let label = ellipsize(ui, &self.label, &font, MAX_WIDTH - 60.0 - right_reserve);
        let galley = ui
            .painter()
            .layout_no_wrap(label.clone(), font.clone(), text_color);
        let pad = 10.0;
        let gap = 10.0;
        let right_width = match &self.right {
            Right::None => 0.0,
            Right::Keys(keys) => {
                let mut w = 0.0;
                for key in keys {
                    w += keycap_width(ui, key, &small) + 3.0;
                }
                w + 14.0
            }
            Right::Switch(_) => 30.0 + 18.0,
            Right::Radio(_) => 14.0 + 18.0,
            Right::Chevron => 10.0 + 18.0,
        };
        let badge = icon_size + 8.0;
        let height = (ui.spacing().interact_size.y + 6.0).max(badge + 6.0);
        // Entries without an icon (like the choices of a submenu) need no room for one.
        let icon_room = if self.dot.is_some() {
            22.0
        } else if self.icon.is_some() {
            badge + gap
        } else {
            4.0
        };
        let intrinsic = pad + icon_room + galley.size().x + right_width + pad;
        let width = if ui.layout().horizontal_justify() {
            ui.available_width().max(intrinsic)
        } else {
            intrinsic
        };
        let sense = if self.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let lit = self.enabled && (response.hovered() || response.has_focus());
        let painter = ui.painter();
        let dark = ui.visuals().dark_mode;
        if lit {
            let (fill, bar) = match self.kind {
                Kind::Danger => (RED.gamma_multiply(if dark { 0.32 } else { 0.18 }), RED),
                _ => (ACCENT.gamma_multiply(if dark { 0.26 } else { 0.2 }), ACCENT),
            };
            painter.rect_filled(rect, CornerRadius::same(8), fill);
            painter.rect_stroke(
                rect,
                CornerRadius::same(8),
                Stroke::new(1.0, bar.gamma_multiply(0.55)),
                StrokeKind::Inside,
            );
        }
        let mut x = rect.left() + pad;
        if let Some(image) = self
            .icon
            .as_deref()
            .and_then(|key| crate::iconset::icon(ui, &icons, key, self.enabled))
        {
            let badge_rect =
                Rect::from_center_size(pos2(x + badge / 2.0, rect.center().y), Vec2::splat(badge));
            let tint = badge_color(self.icon.as_deref().unwrap_or(""), self.kind);
            ui.painter().rect_filled(
                badge_rect,
                CornerRadius::same(7),
                tint.gamma_multiply(if self.enabled { 0.22 } else { 0.1 }),
            );
            let icon_rect = Rect::from_center_size(badge_rect.center(), Vec2::splat(icon_size));
            let image = if self.enabled {
                image
            } else {
                image.tint(Color32::from_white_alpha(120))
            };
            image.paint_at(ui, icon_rect);
        }
        if let Some(dot) = self.dot {
            ui.painter()
                .circle_filled(pos2(x + 6.0, rect.center().y), 5.0, dot);
        }
        x += icon_room;
        let color = self.text_color(ui, lit);
        let galley = ui.painter().layout_no_wrap(label, font, color);
        let text_pos = pos2(x, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(text_pos, galley, color);
        let right = rect.right() - pad;
        let painter = ui.painter();
        match &self.right {
            Right::None => {}
            Right::Keys(keys) => {
                let mut x = right;
                for key in keys.iter().rev() {
                    let w = keycap_width(ui, key, &small);
                    let cap =
                        Rect::from_min_size(pos2(x - w, rect.center().y - 9.0), vec2(w, 18.0));
                    keycap(ui, cap, key, &small, self.enabled);
                    x -= w + 3.0;
                }
            }
            Right::Switch(on) => {
                let track = Rect::from_min_size(
                    pos2(right - 30.0, rect.center().y - 8.0),
                    vec2(30.0, 16.0),
                );
                paint_switch(painter, track, *on, ui.visuals());
            }
            Right::Radio(selected) => {
                let center = pos2(right - 7.0, rect.center().y);
                let line = ui.visuals().weak_text_color();
                if *selected {
                    painter.circle_stroke(center, 6.5, Stroke::new(1.5, ACCENT));
                    painter.circle_filled(center, 3.5, ACCENT);
                } else {
                    painter.circle_stroke(center, 6.5, Stroke::new(1.2, line));
                }
            }
            Right::Chevron => {
                let c = pos2(right - 4.0, rect.center().y);
                let stroke = Stroke::new(1.5, ui.visuals().weak_text_color());
                painter.line_segment([c + vec2(-3.0, -4.5), c], stroke);
                painter.line_segment([c, c + vec2(-3.0, 4.5)], stroke);
            }
        }
        response
    }

    fn text_color(&self, ui: &Ui, lit: bool) -> Color32 {
        let v = ui.visuals();
        if !self.enabled {
            return v.weak_text_color().gamma_multiply(0.75);
        }
        match self.kind {
            Kind::Danger => {
                if v.dark_mode {
                    Color32::from_rgb(0xff, 0x8f, 0x8f)
                } else {
                    Color32::from_rgb(0xc6, 0x28, 0x28)
                }
            }
            Kind::Main => ACCENT,
            _ if lit => v.strong_text_color(),
            _ => v.text_color(),
        }
    }
}

/// `Ctrl+Shift+T` → `["Ctrl", "Shift", "T"]`; `Ctrl++` keeps the plus.
pub fn split_keys(shortcut: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut rest = shortcut.trim();
    while !rest.is_empty() {
        let first = rest.chars().next().map_or(1, char::len_utf8);
        match rest[first..].find('+') {
            Some(i) => {
                let i = i + first;
                keys.push(rest[..i].to_string());
                rest = &rest[i + 1..];
            }
            None => {
                keys.push(rest.to_string());
                break;
            }
        }
    }
    keys.retain(|k| !k.trim().is_empty());
    keys
}

fn keycap_width(ui: &Ui, key: &str, font: &FontId) -> f32 {
    let w = ui
        .painter()
        .layout_no_wrap(key.to_string(), font.clone(), Color32::WHITE)
        .size()
        .x;
    (w + 10.0).max(18.0)
}

/// A key drawn as a small keycap.
pub fn keycap(ui: &Ui, rect: Rect, key: &str, font: &FontId, enabled: bool) {
    let v = ui.visuals();
    let painter = ui.painter();
    let fill = if v.dark_mode {
        Color32::from_white_alpha(10)
    } else {
        Color32::from_black_alpha(8)
    };
    let line = v.widgets.noninteractive.bg_stroke.color;
    painter.rect_filled(rect, CornerRadius::same(4), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    // The bottom edge a little thicker, like a key.
    painter.line_segment(
        [
            pos2(rect.left() + 3.0, rect.bottom() - 0.5),
            pos2(rect.right() - 3.0, rect.bottom() - 0.5),
        ],
        Stroke::new(1.0, line),
    );
    let color = if enabled {
        v.weak_text_color()
    } else {
        v.weak_text_color().gamma_multiply(0.6)
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        key,
        font.clone(),
        color,
    );
}

/// A keycap followed by a word, as in the F-key bar: `[F5] Copy`.
pub fn key_hint(ui: &mut Ui, key: &str, label: &str, accent: bool) -> Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let small = FontId::proportional((font.size * 0.75).max(9.0));
    let cap_w = keycap_width(ui, key, &small);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, ui.visuals().text_color());
    let size = vec2(8.0 + cap_w + 6.0 + galley.size().x + 10.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let v = ui.visuals();
    let fill = if response.hovered() {
        ACCENT.gamma_multiply(0.22)
    } else {
        v.faint_bg_color
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color),
        StrokeKind::Inside,
    );
    let cap = Rect::from_min_size(
        pos2(rect.left() + 8.0, rect.center().y - 9.0),
        vec2(cap_w, 18.0),
    );
    let painter = ui.painter();
    let cap_fill = ACCENT.gamma_multiply(if accent { 0.35 } else { 0.18 });
    painter.rect_filled(cap, CornerRadius::same(4), cap_fill);
    painter.rect_stroke(
        cap,
        CornerRadius::same(4),
        Stroke::new(1.0, ACCENT.gamma_multiply(0.7)),
        StrokeKind::Inside,
    );
    painter.text(
        cap.center(),
        Align2::CENTER_CENTER,
        key,
        small,
        if v.dark_mode {
            Color32::from_rgb(0x9f, 0xd8, 0xf6)
        } else {
            Color32::from_rgb(0x1d, 0x6f, 0xa5)
        },
    );
    painter.galley(
        pos2(cap.right() + 6.0, rect.center().y - galley.size().y / 2.0),
        galley,
        v.text_color(),
    );
    response
}

fn paint_switch(painter: &egui::Painter, track: Rect, on: bool, v: &egui::Visuals) {
    let radius = CornerRadius::same((track.height() / 2.0) as u8);
    if on {
        painter.rect_filled(track, radius, ACCENT);
    } else {
        painter.rect_filled(track, radius, v.widgets.inactive.bg_fill);
    }
    let r = track.height() / 2.0 - 2.5;
    let x = if on {
        track.right() - r - 2.5
    } else {
        track.left() + r + 2.5
    };
    painter.circle_filled(pos2(x, track.center().y), r, Color32::WHITE);
}

/// A button of a tool bar: icon and text with no frame, a rounded hover;
/// `danger` gives it a red tint.
pub fn tool_button(ui: &mut Ui, icon: &str, label: &str, enabled: bool, danger: bool) -> Response {
    let mut text = egui::RichText::new(label);
    if danger && enabled {
        text = text.color(if ui.visuals().dark_mode {
            Color32::from_rgb(0xff, 0x8f, 0x8f)
        } else {
            Color32::from_rgb(0xc6, 0x28, 0x28)
        });
    }
    let mut button = match crate::iconset::menu_icon(ui, icon, enabled) {
        Some(image) => egui::Button::image_and_text(image, text),
        None => egui::Button::new(text),
    };
    button = if danger && enabled {
        button.fill(RED.gamma_multiply(0.14))
    } else {
        button.frame_when_inactive(false)
    };
    let widget = crate::theme::skin(ui.ctx()).widget;
    if widget != crate::theme::Widget::Flat && !(danger && enabled) {
        button = button.frame_when_inactive(true);
    }
    let r = ui.add_enabled(
        enabled,
        button
            .corner_radius(CornerRadius::same(6))
            .min_size(vec2(0.0, 26.0)),
    );
    if enabled {
        crate::theme::sheen(ui, r.rect, 6.0);
    }
    r
}

/// The small header above a group of entries: `NEW`, `PANES`, ...
pub fn section(ui: &mut Ui, title: &str) {
    if !egui::containers::menu::is_in_menu(ui) {
        ui.weak(crate::lang::tr(title));
        return;
    }
    top_line(ui);
    let text = crate::lang::tr(title).to_uppercase();
    let font =
        FontId::proportional((egui::TextStyle::Button.resolve(ui.style()).size * 0.74).max(9.0));
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text,
        0.0,
        egui::TextFormat {
            font_id: font,
            color: ui.visuals().weak_text_color(),
            extra_letter_spacing: 1.4,
            ..Default::default()
        },
    );
    let galley = ui.painter().layout_job(job);
    let height = galley.size().y + 10.0;
    let width = if ui.layout().horizontal_justify() {
        ui.available_width()
    } else {
        galley.size().x + 20.0
    };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let pos = pos2(rect.left() + 10.0, rect.bottom() - galley.size().y - 2.0);
    ui.painter()
        .galley(pos, galley, ui.visuals().weak_text_color());
}

/// A small uppercase title, as in menus, for a panel: `TRANSFERS`.
pub fn section_label(ui: &mut Ui, title: &str) {
    let text = crate::lang::tr(title).to_uppercase();
    let font =
        FontId::proportional((egui::TextStyle::Body.resolve(ui.style()).size * 0.78).max(9.0));
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text,
        0.0,
        egui::TextFormat {
            font_id: font,
            color: ui.visuals().weak_text_color(),
            extra_letter_spacing: 1.4,
            ..Default::default()
        },
    );
    ui.label(job);
}

/// A line between groups of entries that fades out at both ends.
pub fn separator(ui: &mut Ui) {
    if !egui::containers::menu::is_in_menu(ui) {
        ui.separator();
        return;
    }
    let width = if ui.layout().horizontal_justify() {
        ui.available_width()
    } else {
        120.0
    };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 9.0), Sense::hover());
    let line = ui.visuals().widgets.noninteractive.bg_stroke.color;
    let y = rect.center().y;
    let r = Rect::from_min_max(
        pos2(rect.left() + 4.0, y - 0.5),
        pos2(rect.right() - 4.0, y + 0.5),
    );
    let clear = Color32::TRANSPARENT;
    gradient(ui.painter(), r, &[clear, line, line, clear]);
}

/// Paints a rectangle whose colour runs from left to right through `stops`.
fn gradient(painter: &egui::Painter, rect: Rect, stops: &[Color32]) {
    let mut mesh = egui::Mesh::default();
    let n = stops.len().max(2) - 1;
    for (i, color) in stops.iter().enumerate() {
        let x = rect.left() + rect.width() * i as f32 / n as f32;
        mesh.colored_vertex(pos2(x, rect.top()), *color);
        mesh.colored_vertex(pos2(x, rect.bottom()), *color);
        if i > 0 {
            let k = (i as u32) * 2;
            mesh.add_triangle(k - 2, k - 1, k);
            mesh.add_triangle(k - 1, k, k + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The thin blue-to-teal line along the top of a menu. Every entry calls
/// it; drawing it again at the same place costs little.
fn top_line(ui: &Ui) {
    // The new look has no accent line; the call stays so that entries need no change.
    if true || !egui::containers::menu::is_in_menu(ui) {
        return;
    }
    let margin = ui.spacing().menu_margin;
    let content = ui
        .min_rect()
        .union(Rect::from_min_size(ui.max_rect().min, Vec2::ZERO));
    let top = ui.max_rect().top() - f32::from(margin.top);
    let left = content.left() - f32::from(margin.left) + 10.0;
    let right = (content.right().max(ui.max_rect().right())) + f32::from(margin.right) - 10.0;
    if right <= left {
        return;
    }
    let painter = ui.ctx().layer_painter(ui.layer_id());
    let rect = Rect::from_min_max(pos2(left, top + 1.0), pos2(right, top + 3.0));
    gradient(&painter, rect, &[ACCENT, TEAL]);
}

/// What the context header above a right-click menu shows on its left.
pub enum Mark<'a> {
    /// A coloured dot, like the colour of a tab.
    Dot(Color32),
    /// An icon.
    Icon(&'a str),
}

/// The header of a right-click menu: what the menu is about (a tab, a file),
/// with a detail on the right such as `user@host` or a size.
pub fn header(ui: &mut Ui, mark: Mark, title: &str, detail: &str) {
    if !egui::containers::menu::is_in_menu(ui) {
        ui.strong(title);
        return;
    }
    top_line(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let bold = FontId::proportional(font.size + 0.5);
    let small = FontId::proportional((font.size * 0.85).max(9.0));
    let v = ui.visuals().clone();
    // A long name (or `user@host`) ends in `…` and cannot stretch the menu.
    let detail = ellipsize(ui, detail, &small, MAX_WIDTH * 0.42);
    let detail_width = ui
        .painter()
        .layout_no_wrap(detail.clone(), small.clone(), v.weak_text_color())
        .size()
        .x;
    let icon_room = crate::iconset::current(ui).menu_size();
    let title = ellipsize(
        ui,
        title,
        &bold,
        MAX_WIDTH + 40.0 - (10.0 + icon_room + 8.0) - 24.0 - 10.0 - detail_width,
    );
    let title_galley = ui
        .painter()
        .layout_no_wrap(title, bold, v.strong_text_color());
    let detail_galley = ui
        .painter()
        .layout_no_wrap(detail, small, v.weak_text_color());
    let icon = crate::iconset::current(ui).menu_size();
    let intrinsic =
        10.0 + icon + 8.0 + title_galley.size().x + 24.0 + detail_galley.size().x + 10.0;
    let width = if ui.layout().horizontal_justify() {
        ui.available_width().max(intrinsic)
    } else {
        intrinsic
    };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
    let y = rect.center().y;
    let mut x = rect.left() + 10.0;
    match mark {
        Mark::Dot(color) => {
            ui.painter().circle_filled(pos2(x + 5.0, y), 5.0, color);
            x += 10.0 + 8.0;
        }
        Mark::Icon(key) => {
            if let Some(image) = crate::iconset::menu_icon(ui, key, true) {
                image.paint_at(
                    ui,
                    Rect::from_center_size(pos2(x + icon / 2.0, y), Vec2::splat(icon)),
                );
            }
            x += icon + 8.0;
        }
    }
    let painter = ui.painter();
    painter.galley(
        pos2(x, y - title_galley.size().y / 2.0),
        title_galley,
        v.strong_text_color(),
    );
    let dw = detail_galley.size();
    painter.galley(
        pos2(rect.right() - 10.0 - dw.x, y - dw.y / 2.0),
        detail_galley,
        v.weak_text_color(),
    );
    // A full line under the header.
    let (line, _) = ui.allocate_exact_size(vec2(width, 7.0), Sense::hover());
    let margin = f32::from(ui.spacing().menu_margin.left);
    ui.painter().line_segment(
        [
            pos2(line.left() - margin, line.center().y),
            pos2(line.right() + margin, line.center().y),
        ],
        Stroke::new(1.0, v.widgets.noninteractive.bg_stroke.color),
    );
}

/// A submenu: an entry with a chevron that opens the submenu on hover.
pub fn submenu<R>(
    ui: &mut Ui,
    icon: &str,
    label: &str,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    if !egui::containers::menu::is_in_menu(ui) {
        return ui.menu_button(label, add_contents).inner;
    }
    let response = Item::new(icon, label).chevron().show(ui);
    egui::containers::menu::SubMenu::new()
        .show(ui, &response, add_contents)
        .map(|r| r.inner)
}

/// What was picked in [`color_menu`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorChoice {
    Preset(Color32),
    /// Opens the dialog with the colour picker.
    Custom,
    /// Back to the usual colour.
    None,
}

/// The entries of a "Set Color" submenu: ready colours, `Custom…`, `No Color`.
pub fn color_menu(ui: &mut Ui) -> Option<ColorChoice> {
    let mut picked = None;
    for name in ["Green", "Red", "Orange", "Blue", "Purple", "Teal"] {
        let Some((_, color)) = crate::icons::COLORS.iter().find(|(n, _)| *n == name) else {
            continue;
        };
        if Item::new("", crate::lang::tr(name))
            .dot(*color)
            .show(ui)
            .clicked()
        {
            picked = Some(ColorChoice::Preset(*color));
        }
    }
    separator(ui);
    if Item::new("Set Color", crate::lang::tr("Custom…"))
        .show(ui)
        .clicked()
    {
        picked = Some(ColorChoice::Custom);
    }
    if Item::new("", crate::lang::tr("No Color"))
        .show(ui)
        .clicked()
    {
        picked = Some(ColorChoice::None);
    }
    if picked.is_some() {
        ui.close();
    }
    picked
}

/// A row of choices side by side, like `Name | Size | Date`. `selected`
/// marks one; gives the cell that was clicked. A cell with no `click` is a
/// plain label in the middle (like `14 pt`).
pub fn segmented(ui: &mut Ui, cells: &[Cell], selected: Option<usize>) -> Option<usize> {
    top_line(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let icon_size = crate::iconset::current(ui).menu_size();
    let widths: Vec<f32> = cells
        .iter()
        .map(|c| {
            let text = ui
                .painter()
                .layout_no_wrap(c.label.clone(), font.clone(), Color32::WHITE)
                .size()
                .x;
            text + 24.0
                + if c.icon.is_some() {
                    icon_size + 6.0
                } else {
                    0.0
                }
        })
        .collect();
    let intrinsic: f32 = widths.iter().sum();
    let width = if ui.layout().horizontal_justify() {
        ui.available_width().max(intrinsic)
    } else {
        intrinsic
    };
    let height = (ui.spacing().interact_size.y + 4.0).max(28.0);
    let (outer, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let v = ui.visuals().clone();
    let line = v.widgets.noninteractive.bg_stroke.color;
    let radius = CornerRadius::same(6);
    ui.painter().rect_filled(outer, radius, v.extreme_bg_color);
    let scale = width / intrinsic;
    let mut x = outer.left();
    let mut clicked = None;
    for (i, cell) in cells.iter().enumerate() {
        let w = widths[i] * scale;
        let rect = Rect::from_min_size(pos2(x, outer.top()), vec2(w, height));
        x += w;
        let response = ui.interact(
            rect,
            ui.scope_id().with(("segment", i, &cell.label)),
            if cell.click {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let on = selected == Some(i);
        let cell_radius = CornerRadius {
            nw: if i == 0 { 6 } else { 0 },
            sw: if i == 0 { 6 } else { 0 },
            ne: if i + 1 == cells.len() { 6 } else { 0 },
            se: if i + 1 == cells.len() { 6 } else { 0 },
        };
        if on {
            ui.painter()
                .rect_filled(rect, cell_radius, ACCENT.gamma_multiply(0.85));
        } else if cell.click && response.hovered() {
            ui.painter()
                .rect_filled(rect, cell_radius, ACCENT.gamma_multiply(0.22));
        }
        if i > 0 {
            ui.painter().line_segment(
                [
                    pos2(rect.left(), rect.top() + 1.0),
                    pos2(rect.left(), rect.bottom() - 1.0),
                ],
                Stroke::new(1.0, line),
            );
        }
        let color = if on {
            Color32::WHITE
        } else if cell.click {
            v.text_color()
        } else {
            v.weak_text_color()
        };
        let galley = ui
            .painter()
            .layout_no_wrap(cell.label.clone(), font.clone(), color);
        let content_w = galley.size().x
            + if cell.icon.is_some() {
                icon_size + 6.0
            } else {
                0.0
            };
        let mut cx = rect.center().x - content_w / 2.0;
        if let Some(key) = &cell.icon
            && let Some(image) = crate::iconset::menu_icon(ui, key, true)
        {
            if cell.icon_after {
                let r = Rect::from_min_size(
                    pos2(
                        cx + galley.size().x + 6.0,
                        rect.center().y - icon_size / 2.0,
                    ),
                    Vec2::splat(icon_size),
                );
                image.paint_at(ui, r);
            } else {
                let r = Rect::from_min_size(
                    pos2(cx, rect.center().y - icon_size / 2.0),
                    Vec2::splat(icon_size),
                );
                image.paint_at(ui, r);
                cx += icon_size + 6.0;
            }
        }
        ui.painter().galley(
            pos2(cx, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if response.clicked() {
            clicked = Some(i);
        }
    }
    ui.painter()
        .rect_stroke(outer, radius, Stroke::new(1.0, line), StrokeKind::Inside);
    clicked
}

/// A cell of [`segmented`].
pub struct Cell {
    pub label: String,
    pub icon: Option<String>,
    /// The icon stands after the text.
    pub icon_after: bool,
    pub click: bool,
}

impl Cell {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            icon_after: false,
            click: true,
        }
    }

    pub fn icon(mut self, key: &str, after: bool) -> Self {
        self.icon = Some(key.to_string());
        self.icon_after = after;
        self
    }

    /// Only shown, not clicked.
    pub fn label_only(mut self) -> Self {
        self.click = false;
        self
    }
}

/// A menu of a menu bar whose title turns into a blue pill while it is open.
pub fn bar<R>(ui: &mut Ui, title: &str, add_contents: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let id = ui.scope_id().with(("bar menu open", title));
    let was_open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let button = egui::Button::new(title)
        .selected(was_open)
        .corner_radius(CornerRadius::same(6));
    let (_, inner) = egui::containers::menu::MenuButton::from_button(button).ui(ui, add_contents);
    let open = inner.is_some();
    if open != was_open {
        ui.data_mut(|d| d.insert_temp(id, open));
        ui.ctx().request_repaint();
    }
    inner.map(|r| r.inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_split_into_keys() {
        assert_eq!(split_keys("Ctrl+Shift+T"), ["Ctrl", "Shift", "T"]);
        assert_eq!(split_keys("F5"), ["F5"]);
        assert_eq!(split_keys("Ctrl++"), ["Ctrl", "+"]);
        assert_eq!(split_keys("Ctrl+R"), ["Ctrl", "R"]);
        assert!(split_keys("").is_empty());
    }
}

/// A check box in the look of the menus: a rounded box that fills with the
/// accent colour and shows a tick.
pub fn check(ui: &mut Ui, value: &mut bool, text: impl Into<egui::WidgetText>) -> Response {
    let text: egui::WidgetText = text.into();
    let galley = text.into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let size = 18.0;
    let gap = if galley.text().is_empty() { 0.0 } else { 8.0 };
    let width = size + gap + galley.size().x;
    let height = size.max(galley.size().y) + 4.0;
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    let visuals = ui.visuals();
    let boxr = Rect::from_min_size(
        pos2(rect.left(), rect.center().y - size / 2.0),
        vec2(size, size),
    );
    let hot = response.hovered() && enabled;
    let (fill, stroke) = if *value {
        (ACCENT, ACCENT)
    } else if hot {
        (visuals.widgets.hovered.weak_bg_fill, ACCENT)
    } else {
        (
            visuals.extreme_bg_color,
            visuals.widgets.noninteractive.bg_stroke.color,
        )
    };
    let fade = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
    let painter = ui.painter();
    painter.rect(
        boxr,
        CornerRadius::same(5),
        fade(fill),
        Stroke::new(1.0, fade(stroke)),
        egui::StrokeKind::Inside,
    );
    if *value {
        let c = boxr.center();
        painter.line_segment(
            [pos2(c.x - 4.0, c.y + 0.5), pos2(c.x - 1.0, c.y + 3.5)],
            Stroke::new(2.0, fade(Color32::WHITE)),
        );
        painter.line_segment(
            [pos2(c.x - 1.0, c.y + 3.5), pos2(c.x + 4.5, c.y - 3.5)],
            Stroke::new(2.0, fade(Color32::WHITE)),
        );
    }
    let color = if enabled {
        visuals.text_color()
    } else {
        visuals.weak_text_color()
    };
    painter.galley(
        pos2(boxr.right() + gap, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    response
}

/// The title of a group of settings in a dialog: small capitals with a bar
/// of the accent colour before it.
pub fn title(ui: &mut Ui, text: impl Into<String>) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (bar, _) = ui.allocate_exact_size(vec2(3.0, 14.0), Sense::hover());
        ui.painter().rect_filled(bar, CornerRadius::same(2), ACCENT);
        let size = egui::TextStyle::Body.resolve(ui.style()).size * 0.85;
        ui.label(
            egui::RichText::new(text.into().to_uppercase())
                .size(size)
                .strong()
                .extra_letter_spacing(1.0)
                .color(ui.visuals().weak_text_color()),
        );
    });
    ui.add_space(2.0);
}

/// A small rounded chip with a coloured dot: `● Connected`.
pub fn chip(ui: &mut Ui, color: Color32, text: &str) -> Response {
    chip_detail(ui, color, text, "")
}

/// A chip with a second, weaker text after the state: `● Connected  admin@host`.
pub fn chip_detail(ui: &mut Ui, color: Color32, text: &str, detail: &str) -> Response {
    egui::Frame::new()
        .fill(color.gamma_multiply(if ui.visuals().dark_mode { 0.16 } else { 0.14 }))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.55)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(egui::Margin::symmetric(9, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, color);
                ui.label(egui::RichText::new(text).strong());
                if !detail.is_empty() {
                    ui.add(
                        egui::Label::new(egui::RichText::new(detail).weak()).truncate(),
                    );
                }
            });
        })
        .response
}
