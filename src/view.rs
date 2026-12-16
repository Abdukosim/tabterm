//! Draws a terminal and turns user input into PTY bytes.

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, EventFilter, FontId, Key, Modifiers, Pos2, Rect,
    Sense, Stroke, StrokeKind, Vec2, ViewportCommand,
};

use std::path::Path;

use crate::keys;
use crate::terminal::{Size, Terminal};
use crate::theme::Scheme;

fn indexed(scheme: &Scheme, index: u8) -> Color32 {
    match index {
        0..=15 => scheme.ansi(index as usize),
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        _ => Color32::from_gray(8 + (index - 232) * 10),
    }
}

fn color(scheme: &Scheme, color: Color) -> Color32 {
    let dim = |c: Color32| c.lerp_to_gamma(scheme.background, 0.35);
    match color {
        Color::Spec(rgb) => Color32::from_rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(i) => indexed(scheme, i),
        Color::Named(name) => match name {
            NamedColor::Background => scheme.background,
            NamedColor::Foreground | NamedColor::BrightForeground => scheme.foreground,
            NamedColor::DimForeground => dim(scheme.foreground),
            NamedColor::Cursor => scheme.cursor,
            other => {
                let i = other as usize;
                if i < 16 {
                    scheme.ansi(i)
                } else {
                    // The dim variants.
                    let base = i.saturating_sub(NamedColor::DimBlack as usize);
                    dim(scheme.ansi(base.min(7)))
                }
            }
        },
    }
}

#[derive(Default)]
pub struct ViewState {
    /// Fractions of a line left over from smooth wheel scrolling.
    scroll: f32,
}

/// What the right-click menu asked for besides copying and pasting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    /// `true`: side by side; `false`: one above the other.
    Split(bool),
    Rename,
    Settings,
    Paste,
    Reconnect,
    Log,
    ClosePane,
}

pub struct Output {
    pub menu: Option<Menu>,
    /// Multi-line text that needs confirmation before it is sent.
    pub confirm_paste: Option<String>,
    /// The pointer pressed in the terminal: it wants the keyboard.
    pub clicked: bool,
}

/// `plain`: no paste markers (the shell does not highlight the text) and the
/// last line break is left out, so one Enter runs what was pasted.
pub fn paste(terminal: &Terminal, text: &str, plain: bool, delay_ms: u32) {
    let bracketed = !plain && terminal.screen().mode().contains(TermMode::BRACKETED_PASTE);
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    let text = if plain {
        text.trim_end_matches('\r').to_string()
    } else {
        text
    };
    if bracketed {
        // An embedded end marker must not break out of the paste.
        let text = text.replace('\x1b', "");
        terminal.send(format!("\x1b[200~{text}\x1b[201~"));
    } else if delay_ms > 0 && text.contains('\r') {
        // One line at a time, for devices that drop what comes too fast.
        terminal.send_slowly(&text, delay_ms);
    } else {
        terminal.send(text);
    }
    terminal.screen().scroll_display(Scroll::Bottom);
}

/// The items of the terminal menu, for which an icon can be chosen.
pub const MENU_ITEMS: &[&str] = &[
    "Copy",
    "Paste",
    "Split Horizontally",
    "Split Vertically",
    "Close Pane",
    "Rename Tab",
    "Session Settings",
    "Reconnect",
    "Connection Log",
];

/// The icon folder and the icon chosen for each menu item; the main window
/// keeps it in the egui memory.
#[derive(Clone, Default)]
pub struct MenuIcons {
    pub dir: std::path::PathBuf,
    pub map: std::collections::BTreeMap<String, String>,
}

/// The built-in line pictures of the menu (white strokes, tinted when drawn).
fn builtin_icon(name: &str) -> Option<&'static str> {
    Some(match name {
        "Copy" => {
            r#"<rect x="5.5" y="5.5" width="8" height="8" rx="1.5"/><path d="M10.5 3.5v-.5a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h.5"/>"#
        }
        "Paste" => {
            r#"<rect x="3" y="3.5" width="10" height="10.5" rx="1.5"/><rect x="5.5" y="1.8" width="5" height="3" rx="1"/>"#
        }
        "Split Horizontally" => {
            r#"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M2 8h12"/>"#
        }
        "Split Vertically" => {
            r#"<rect x="2" y="2" width="12" height="12" rx="1.5"/><path d="M8 2v12"/>"#
        }
        "Close Pane" => r#"<path d="M4 4l8 8M12 4l-8 8"/>"#,
        "Rename Tab" => {
            r#"<path d="M3 13l.7-3L11 2.7l2.3 2.3L6 12.3z"/><path d="M9.8 4l2.3 2.3"/>"#
        }
        "Session Settings" => {
            r#"<circle cx="8" cy="8" r="2.3"/><path d="M8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M12.6 3.4l-1.4 1.4M4.8 11.2l-1.4 1.4"/>"#
        }
        "Reconnect" => r#"<path d="M13 8a5 5 0 1 1-1.5-3.6"/><path d="M13 2.5v3h-3"/>"#,
        "Connection Log" => {
            r#"<rect x="3" y="2" width="10" height="12" rx="1.5"/><path d="M5.5 5.5h5M5.5 8h5M5.5 10.5h3"/>"#
        }
        _ => return None,
    })
}

/// A menu entry; `name` is the key of its icon, `label` what is shown. An
/// icon chosen in Options wins over the built-in picture.
fn item(ui: &mut egui::Ui, icons: &MenuIcons, name: &str, label: &str, enabled: bool) -> bool {
    let chosen = icons
        .map
        .get(name)
        .filter(|f| Path::new(f).file_name().and_then(|n| n.to_str()) == Some(f.as_str()))
        .map(|file| egui::Image::new(format!("file://{}", icons.dir.join(file).display())));
    let image = chosen.or_else(|| {
        let body = builtin_icon(name)?;
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 16 16\" fill=\"none\" \
             stroke=\"white\" stroke-width=\"1.3\" stroke-linecap=\"round\" \
             stroke-linejoin=\"round\">{body}</svg>"
        );
        let tint = if enabled {
            ui.visuals().text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        Some(
            egui::Image::from_bytes(format!("bytes://tabterm-menu-{name}.svg"), svg.into_bytes())
                .tint(tint),
        )
    });
    let label = crate::lang::tr(label);
    let button = match image {
        Some(image) => {
            egui::Button::image_and_text(image.fit_to_exact_size(Vec2::splat(16.0)), label)
        }
        None => egui::Button::new(label),
    };
    ui.add_enabled(enabled, button).clicked()
}

/// The menu of the right mouse button, like the one of Terminator.
fn context_menu(ui: &mut egui::Ui, selected: Option<String>, output: &mut Output) {
    // Room around the words, so that they do not touch the edges.
    ui.spacing_mut().button_padding = Vec2::new(14.0, 5.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.set_min_width(210.0);
    let icons: MenuIcons = ui
        .ctx()
        .data(|d| d.get_temp(egui::Id::NULL))
        .unwrap_or_default();
    let selected = selected.filter(|t| !t.is_empty());
    if item(ui, &icons, "Copy", "Copy", selected.is_some()) {
        if let Some(text) = selected {
            ui.ctx().copy_text(text);
        }
        ui.close();
    }
    if item(ui, &icons, "Paste", "Paste", true) {
        // The terminal loses the keyboard when the menu closes; the main
        // window gives it back and asks for the text.
        output.menu = Some(Menu::Paste);
        ui.close();
    }
    ui.separator();
    for (name, menu) in [
        ("Split Horizontally", Menu::Split(false)),
        ("Split Vertically", Menu::Split(true)),
        ("Close Pane", Menu::ClosePane),
    ] {
        if item(ui, &icons, name, name, true) {
            output.menu = Some(menu);
            ui.close();
        }
    }
    ui.separator();
    for (name, label, menu) in [
        ("Rename Tab", "Rename Tab…", Menu::Rename),
        ("Session Settings", "Session Settings…", Menu::Settings),
        ("Reconnect", "Reconnect", Menu::Reconnect),
        ("Connection Log", "Connection Log…", Menu::Log),
    ] {
        if item(ui, &icons, name, label, true) {
            output.menu = Some(menu);
            ui.close();
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    terminal: &mut Terminal,
    state: &mut ViewState,
    font_size: f32,
    scheme: &Scheme,
    grab_focus: bool,
    blocked: bool,
) -> Output {
    let mut output = Output {
        menu: None,
        confirm_paste: None,
        clicked: false,
    };
    let view_keys: crate::keybind::ViewKeys = ui
        .ctx()
        .data(|d| d.get_temp(egui::Id::NULL))
        .unwrap_or_else(|| crate::keybind::ViewKeys {
            copy: crate::keybind::Combo::parse("ctrl+shift+c"),
            paste: crate::keybind::Combo::parse("ctrl+shift+v"),
            right_paste: false,
            plain_paste: true,
            paste_delay: 0,
        });
    let font = FontId::monospace(font_size);
    let (cell_w, cell_h) = ui
        .ctx()
        .fonts_mut(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
    let cell = Vec2::new(cell_w, cell_h.ceil());

    let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    if blocked {
        // A dialog is open: nothing typed there may reach the server.
        response.surrender_focus();
    } else if grab_focus || response.clicked() || response.drag_started() {
        response.request_focus();
    }
    output.clicked = response.clicked() || response.drag_started() || response.secondary_clicked();
    let focused = response.has_focus();
    if focused {
        // Keep Tab, arrows and Escape for the remote shell.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
    }
    let response = response.on_hover_cursor(CursorIcon::Text);

    // The right edge is kept free for the scroll bar.
    let inner = Rect::from_min_max(
        rect.min + Vec2::splat(4.0),
        Pos2::new(rect.max.x - 14.0, rect.max.y - 4.0),
    );
    terminal.resize(Size {
        cols: ((inner.width() / cell.x) as usize).max(10),
        rows: ((inner.height() / cell.y) as usize).max(2),
    });
    let size = terminal.size();

    let point_at = |pos: Pos2, display_offset: usize| -> (Point, Side) {
        let x = ((pos.x - inner.left()) / cell.x).max(0.0);
        let y = ((pos.y - inner.top()) / cell.y).max(0.0);
        let column = (x as usize).min(size.cols - 1);
        let line = (y as usize).min(size.rows - 1);
        let side = if x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        (
            viewport_to_point(display_offset, Point::new(line, Column(column))),
            side,
        )
    };

    // Mouse selection. Releasing copies, right click pastes.
    {
        let mut term = terminal.screen();
        let offset = term.grid().display_offset();
        if let Some(pos) = response.interact_pointer_pos() {
            let (point, side) = point_at(pos, offset);
            if response.triple_clicked() {
                term.selection = Some(Selection::new(SelectionType::Lines, point, side));
            } else if response.double_clicked() {
                term.selection = Some(Selection::new(SelectionType::Semantic, point, side));
            } else if response.drag_started_by(egui::PointerButton::Primary) {
                // The drag is detected a few pixels late: anchor at the press.
                let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                let (start, start_side) = point_at(origin, offset);
                let mut selection = Selection::new(SelectionType::Simple, start, start_side);
                selection.update(point, side);
                term.selection = Some(selection);
            } else if response.dragged_by(egui::PointerButton::Primary) {
                // Dragging past the top or bottom edge scrolls on, so a long
                // result can be selected.
                let beyond = if pos.y < inner.top() {
                    inner.top() - pos.y
                } else if pos.y > inner.bottom() {
                    inner.bottom() - pos.y
                } else {
                    0.0
                };
                if beyond != 0.0 {
                    let lines = (beyond / cell.y).signum() * (1.0 + beyond.abs() / cell.y).min(8.0);
                    term.scroll_display(Scroll::Delta(lines as i32));
                    ui.ctx().request_repaint();
                }
                let offset = term.grid().display_offset();
                let (point, side) = point_at(pos, offset);
                if let Some(selection) = &mut term.selection {
                    selection.update(point, side);
                }
            } else if response.clicked() {
                term.selection = None;
            }
        }
        if (response.drag_stopped() || response.double_clicked() || response.triple_clicked())
            && let Some(text) = term.selection_to_string().filter(|t| !t.is_empty())
        {
            ui.ctx().copy_text(text);
        }
    }
    if response.middle_clicked() {
        response.request_focus();
        ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
    }
    if response.secondary_clicked() {
        response.request_focus();
    }
    if view_keys.right_paste {
        if response.secondary_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
        }
    } else {
        let selected = terminal.screen().selection_to_string();
        response.context_menu(|ui| {
            context_menu(ui, selected, &mut output);
        });
    }

    // Wheel: scrollback, or arrow keys inside full screen programs.
    if response.hovered() {
        let delta = ui.input(|i| i.smooth_scroll_delta().y);
        state.scroll += delta / cell.y;
        let lines = state.scroll.trunc() as i32;
        if lines != 0 {
            state.scroll -= lines as f32;
            let mode = *terminal.screen().mode();
            if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
                let key = if lines > 0 {
                    Key::ArrowUp
                } else {
                    Key::ArrowDown
                };
                if let Some(bytes) = keys::encode(key, Modifiers::NONE, mode) {
                    terminal.send(bytes.repeat(lines.unsigned_abs() as usize));
                }
            } else {
                terminal.screen().scroll_display(Scroll::Delta(lines));
            }
        }
    }

    if focused {
        let (events, modifiers) = ui.input(|i| (i.events.clone(), i.modifiers));
        let mode = *terminal.screen().mode();
        let mut typed = Vec::new();
        for event in events {
            match event {
                // Alt combinations are encoded from the key event.
                Event::Text(text) if !(modifiers.alt && !modifiers.ctrl) => {
                    typed.extend_from_slice(text.as_bytes())
                }
                Event::Ime(egui::ImeEvent::Commit(text)) => {
                    typed.extend_from_slice(text.as_bytes())
                }
                // egui turns Ctrl+C and Ctrl+X into clipboard events.
                Event::Copy if modifiers.ctrl && !modifiers.shift => typed.push(3),
                Event::Cut if modifiers.ctrl && !modifiers.shift => typed.push(24),
                Event::Paste(text) => {
                    if modifiers.ctrl && !modifiers.shift {
                        // Plain Ctrl+V belongs to the remote program.
                        typed.push(22);
                    } else if text.trim_end().contains('\n') {
                        output.confirm_paste = Some(text);
                    } else {
                        paste(
                            terminal,
                            &text,
                            view_keys.plain_paste,
                            view_keys.paste_delay,
                        );
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers: mods,
                    ..
                } => {
                    if view_keys.copy.is_some_and(|c| c.matches(mods, key)) {
                        if let Some(text) = terminal.screen().selection_to_string() {
                            ui.ctx().copy_text(text);
                        }
                    } else if view_keys.paste.is_some_and(|c| c.matches(mods, key))
                        || (mods.shift && key == Key::Insert)
                    {
                        ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
                    } else if mods.shift && matches!(key, Key::PageUp | Key::PageDown) {
                        let scroll = if key == Key::PageUp {
                            Scroll::PageUp
                        } else {
                            Scroll::PageDown
                        };
                        terminal.screen().scroll_display(scroll);
                    } else if let Some(bytes) = keys::encode(key, mods, mode) {
                        typed.extend(bytes);
                    }
                }
                _ => {}
            }
        }
        if !typed.is_empty() {
            let mut term = terminal.screen();
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
            drop(term);
            terminal.send(typed);
        }
    }

    draw(ui, terminal, scheme, inner, rect, cell, &font, focused);
    // After the drawing, so that the terminal's background does not cover it.
    // Scroll bar of the scrollback: drag the thumb or click the track.
    {
        let (history, offset) = {
            let term = terminal.screen();
            (term.grid().history_size(), term.grid().display_offset())
        };
        if history > 0 {
            const ARROW: f32 = 14.0;
            let column = Rect::from_min_max(
                Pos2::new(rect.max.x - 12.0, rect.min.y + 2.0),
                Pos2::new(rect.max.x - 2.0, rect.max.y - 2.0),
            );
            let track = Rect::from_min_max(
                Pos2::new(column.left(), column.top() + ARROW),
                Pos2::new(column.right(), column.bottom() - ARROW),
            );
            let rows = size.rows as f32;
            let thumb_h = (track.height() * rows / (rows + history as f32)).max(24.0);
            let room = (track.height() - thumb_h).max(1.0);
            let bar = ui.interact(
                track,
                response.id.with("scrollbar"),
                Sense::click_and_drag(),
            );
            if let Some(pos) = bar.interact_pointer_pos() {
                let fraction = ((pos.y - track.top() - thumb_h / 2.0) / room).clamp(0.0, 1.0);
                let target = ((1.0 - fraction) * history as f32).round() as i32;
                terminal
                    .screen()
                    .scroll_display(Scroll::Delta(target - offset as i32));
            }
            // The arrows move one line; held down they repeat.
            for (up, arrow_rect) in [
                (
                    true,
                    Rect::from_min_size(column.min, Vec2::new(column.width(), ARROW)),
                ),
                (
                    false,
                    Rect::from_min_size(
                        Pos2::new(column.left(), column.bottom() - ARROW),
                        Vec2::new(column.width(), ARROW),
                    ),
                ),
            ] {
                let arrow = ui.interact(
                    arrow_rect,
                    response.id.with(("scroll arrow", up)),
                    Sense::click(),
                );
                if arrow.is_pointer_button_down_on() {
                    let line = if up { 1 } else { -1 };
                    terminal.screen().scroll_display(Scroll::Delta(line));
                    ui.request_repaint();
                }
                let visuals = ui.visuals();
                let color = if arrow.hovered() {
                    visuals.widgets.hovered.bg_stroke.color
                } else {
                    visuals.weak_text_color()
                };
                let c = arrow_rect.center();
                let tip = if up { -3.0 } else { 3.0 };
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        Pos2::new(c.x, c.y + tip),
                        Pos2::new(c.x - 3.5, c.y - tip),
                        Pos2::new(c.x + 3.5, c.y - tip),
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
            let offset = terminal.screen().grid().display_offset();
            let top = track.top() + (1.0 - offset as f32 / history as f32) * room;
            let visuals = ui.visuals();
            let color = if bar.hovered() || bar.dragged() {
                visuals.widgets.hovered.bg_stroke.color
            } else {
                visuals.widgets.inactive.bg_stroke.color
            };
            let painter = ui.painter();
            painter.rect_filled(track, 3.0, Color32::from_white_alpha(10));
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(track.left(), top),
                    Vec2::new(track.width(), thumb_h),
                ),
                3.0,
                color,
            );
        }
    }
    output
}

#[allow(clippy::too_many_arguments)]
fn draw(
    ui: &egui::Ui,
    terminal: &Terminal,
    scheme: &Scheme,
    inner: Rect,
    outer: Rect,
    cell: Vec2,
    font: &FontId,
    focused: bool,
) {
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, 0.0, scheme.background);

    let term = terminal.screen();
    let content = term.renderable_content();
    let offset = content.display_offset as i32;
    let rows = term.screen_lines() as i32;
    let at = |line: Line, column: Column| -> Option<Pos2> {
        let row = line.0 + offset;
        (0..rows)
            .contains(&row)
            .then(|| inner.min + Vec2::new(column.0 as f32 * cell.x, row as f32 * cell.y))
    };

    // Neighbouring cells with the same colour are drawn in one call.
    let mut run = String::new();
    let mut run_pos = Pos2::ZERO;
    let mut run_color = scheme.foreground;
    let mut run_end = Pos2::ZERO;
    let flush = |run: &mut String, pos: Pos2, color: Color32| {
        if !run.trim().is_empty() {
            painter.text(pos, Align2::LEFT_TOP, &*run, font.clone(), color);
        }
        run.clear();
    };

    for indexed_cell in content.display_iter {
        let point = indexed_cell.point;
        let data = indexed_cell.cell;
        let Some(pos) = at(point.line, point.column) else {
            continue;
        };
        if data
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            continue;
        }
        let width = if data.flags.contains(Flags::WIDE_CHAR) {
            2.0
        } else {
            1.0
        };

        let mut fg_source = data.fg;
        // Bold text uses the bright variant of the first eight colours.
        if data.flags.contains(Flags::BOLD) {
            fg_source = match fg_source {
                Color::Named(n) if (n as usize) < 8 => Color::Indexed(n as u8 + 8),
                Color::Indexed(i) if i < 8 => Color::Indexed(i + 8),
                other => other,
            };
        }
        let mut fg = color(scheme, fg_source);
        let mut bg = color(scheme, data.bg);
        if data.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if data.flags.contains(Flags::DIM) {
            fg = fg.lerp_to_gamma(scheme.background, 0.35);
        }
        if content.selection.is_some_and(|s| s.contains(point)) {
            bg = scheme.selection;
        }

        let cell_rect = Rect::from_min_size(pos, Vec2::new(cell.x * width, cell.y));
        if bg != scheme.background {
            painter.rect_filled(cell_rect.expand2(Vec2::new(0.5, 0.0)), 0.0, bg);
        }
        if data.flags.intersects(Flags::ALL_UNDERLINES) {
            painter.hline(cell_rect.x_range(), cell_rect.bottom() - 1.0, (1.0, fg));
        }
        if data.flags.contains(Flags::STRIKEOUT) {
            painter.hline(cell_rect.x_range(), cell_rect.center().y, (1.0, fg));
        }

        let c = if data.flags.contains(Flags::HIDDEN) {
            ' '
        } else {
            data.c
        };
        let batchable = c.is_ascii() && !c.is_ascii_control() && width == 1.0;
        let continues = batchable
            && !run.is_empty()
            && fg == run_color
            && pos.y == run_end.y
            && (pos.x - run_end.x).abs() < 0.1;
        if !continues {
            flush(&mut run, run_pos, run_color);
            run_pos = pos;
            run_color = fg;
        }
        if batchable {
            run.push(c);
            run_end = pos + Vec2::new(cell.x, 0.0);
        } else if c != ' ' && c != '\t' {
            painter.text(pos, Align2::LEFT_TOP, c, font.clone(), fg);
        }
    }
    flush(&mut run, run_pos, run_color);

    let cursor = content.cursor;
    if cursor.shape != CursorShape::Hidden
        && let Some(pos) = at(cursor.point.line, cursor.point.column)
        && terminal.is_running()
    {
        let rect = Rect::from_min_size(pos, cell);
        if !focused {
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, scheme.cursor),
                StrokeKind::Inside,
            );
        } else {
            match cursor.shape {
                CursorShape::Beam => {
                    painter.vline(rect.left() + 1.0, rect.y_range(), (2.0, scheme.cursor));
                }
                CursorShape::Underline => {
                    painter.hline(rect.x_range(), rect.bottom() - 1.0, (2.0, scheme.cursor));
                }
                _ => {
                    painter.rect_filled(rect, 0.0, scheme.cursor.gamma_multiply(0.6));
                }
            }
        }
    }
}
