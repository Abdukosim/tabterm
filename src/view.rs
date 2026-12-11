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

use crate::keys;
use crate::terminal::{Size, Terminal};

const BACKGROUND: Color32 = Color32::from_rgb(0x10, 0x12, 0x16);
const FOREGROUND: Color32 = Color32::from_rgb(0xd0, 0xd4, 0xda);
const SELECTION: Color32 = Color32::from_rgb(0x2d, 0x4f, 0x7c);

const ANSI: [(u8, u8, u8); 16] = [
    (0x1c, 0x1f, 0x26),
    (0xcd, 0x4a, 0x4a),
    (0x4e, 0xb0, 0x5c),
    (0xc7, 0xa2, 0x3a),
    (0x4a, 0x7f, 0xd6),
    (0xa8, 0x62, 0xc4),
    (0x3a, 0xa7, 0xb5),
    (0xc4, 0xc8, 0xd0),
    (0x68, 0x6f, 0x7d),
    (0xf0, 0x6c, 0x6c),
    (0x71, 0xd4, 0x7f),
    (0xec, 0xc8, 0x5a),
    (0x6f, 0xa3, 0xf5),
    (0xcb, 0x85, 0xe6),
    (0x5c, 0xcb, 0xda),
    (0xf4, 0xf6, 0xfa),
];

fn indexed(index: u8) -> Color32 {
    match index {
        0..=15 => {
            let (r, g, b) = ANSI[index as usize];
            Color32::from_rgb(r, g, b)
        }
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        _ => Color32::from_gray(8 + (index - 232) * 10),
    }
}

fn color(color: Color) -> Color32 {
    match color {
        Color::Spec(rgb) => Color32::from_rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(i) => indexed(i),
        Color::Named(name) => match name {
            NamedColor::Background => BACKGROUND,
            NamedColor::Foreground | NamedColor::BrightForeground => FOREGROUND,
            NamedColor::DimForeground => FOREGROUND.gamma_multiply(0.65),
            NamedColor::Cursor => FOREGROUND,
            other => {
                let i = other as usize;
                if i < 16 {
                    indexed(i as u8)
                } else {
                    // The dim variants.
                    let base = i.saturating_sub(NamedColor::DimBlack as usize);
                    indexed(base.min(7) as u8).gamma_multiply(0.65)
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

pub struct Output {
    /// Multi-line text that needs confirmation before it is sent.
    pub confirm_paste: Option<String>,
}

pub fn paste(terminal: &Terminal, text: &str) {
    let bracketed = terminal.screen().mode().contains(TermMode::BRACKETED_PASTE);
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        // An embedded end marker must not break out of the paste.
        let text = text.replace('\x1b', "");
        terminal.send(format!("\x1b[200~{text}\x1b[201~"));
    } else {
        terminal.send(text);
    }
    terminal.screen().scroll_display(Scroll::Bottom);
}

pub fn show(
    ui: &mut egui::Ui,
    terminal: &mut Terminal,
    state: &mut ViewState,
    font_size: f32,
    grab_focus: bool,
    blocked: bool,
) -> Output {
    let mut output = Output {
        confirm_paste: None,
    };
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

    let inner = rect.shrink(4.0);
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
    if response.secondary_clicked() {
        response.request_focus();
        ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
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
                        paste(terminal, &text);
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers: mods,
                    ..
                } => {
                    if mods.ctrl && mods.shift && key == Key::C {
                        if let Some(text) = terminal.screen().selection_to_string() {
                            ui.ctx().copy_text(text);
                        }
                    } else if (mods.ctrl && mods.shift && key == Key::V)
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

    draw(ui, terminal, inner, rect, cell, &font, focused);
    output
}

fn draw(
    ui: &egui::Ui,
    terminal: &Terminal,
    inner: Rect,
    outer: Rect,
    cell: Vec2,
    font: &FontId,
    focused: bool,
) {
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, 0.0, BACKGROUND);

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
    let mut run_color = FOREGROUND;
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
        let mut fg = color(fg_source);
        let mut bg = color(data.bg);
        if data.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if data.flags.contains(Flags::DIM) {
            fg = fg.gamma_multiply(0.65);
        }
        if content.selection.is_some_and(|s| s.contains(point)) {
            bg = SELECTION;
        }

        let cell_rect = Rect::from_min_size(pos, Vec2::new(cell.x * width, cell.y));
        if bg != BACKGROUND {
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
            painter.rect_stroke(rect, 0.0, Stroke::new(1.0, FOREGROUND), StrokeKind::Inside);
        } else {
            match cursor.shape {
                CursorShape::Beam => {
                    painter.vline(rect.left() + 1.0, rect.y_range(), (2.0, FOREGROUND));
                }
                CursorShape::Underline => {
                    painter.hline(rect.x_range(), rect.bottom() - 1.0, (2.0, FOREGROUND));
                }
                _ => {
                    painter.rect_filled(rect, 0.0, FOREGROUND.gamma_multiply(0.6));
                }
            }
        }
    }
}
