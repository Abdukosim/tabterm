//! Colours of tabs: a theme, a background and a tab colour for each session
//! or group, so that two servers are not mistaken for each other.

use eframe::egui::{self, Color32};

use crate::config::TabStyle;
use crate::theme::{self, Scheme};

/// Reads `#rrggbb`.
pub fn parse(text: &str) -> Option<Color32> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub fn hex(color: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
}

/// Black or white, whichever reads better on `back`.
pub fn text_on(back: Color32) -> Color32 {
    let lum =
        0.299 * f32::from(back.r()) + 0.587 * f32::from(back.g()) + 0.114 * f32::from(back.b());
    if lum > 150.0 {
        Color32::from_rgb(0x1a, 0x1a, 0x1a)
    } else {
        Color32::WHITE
    }
}

/// The terminal colours for a style; `global` is the scheme of the Options.
pub fn scheme(style: &TabStyle, global: &str) -> Scheme {
    let name = if style.theme.is_empty() {
        global
    } else {
        &style.theme
    };
    let mut scheme = theme::find(name).clone();
    if let Some(back) = parse(&style.background) {
        scheme.background = back;
    }
    scheme
}

/// The colour of the tab: its own, else the background chosen for it, else
/// the background of a theme chosen for it. `None` keeps the usual look.
pub fn tab_color(style: &TabStyle) -> Option<Color32> {
    parse(&style.tab)
        .or_else(|| parse(&style.background))
        .or_else(|| (!style.theme.is_empty()).then(|| theme::find(&style.theme).background))
}

/// A row of ready colours and a picker; `None` when the colour is inherited.
fn color_row(
    ui: &mut egui::Ui,
    value: &mut String,
    inherited: Option<Color32>,
    start: Color32,
    unset: &str,
) {
    ui.horizontal_wrapped(|ui| {
        let mut own = !value.is_empty();
        if crate::menu::check(ui, &mut own, crate::lang::tr("Own")).changed() {
            *value = if own {
                hex(inherited.unwrap_or(start))
            } else {
                String::new()
            };
        }
        if let Some(mut color) = parse(value) {
            if egui::color_picker::color_edit_button_srgba(
                ui,
                &mut color,
                egui::color_picker::Alpha::Opaque,
            )
            .changed()
            {
                *value = hex(color);
            }
            for (name, choice) in crate::icons::COLORS {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                ui.painter().rect_filled(rect.shrink(1.0), 3.0, *choice);
                if *choice == color {
                    ui.painter().rect_stroke(
                        rect,
                        3.0,
                        egui::Stroke::new(2.0, ui.visuals().text_color()),
                        egui::StrokeKind::Inside,
                    );
                }
                if response.on_hover_text(crate::lang::tr(name)).clicked() {
                    *value = hex(*choice);
                }
            }
        } else {
            match inherited {
                Some(color) => {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect.shrink(1.0), 3.0, color);
                    ui.weak(crate::lang::tr("from the group"));
                }
                None => {
                    ui.weak(crate::lang::tr(unset));
                }
            }
        }
    });
}

/// The form for a style. `inherited` is what the groups (or the Options)
/// give when a field is left empty; `global` is the scheme of the Options.
pub fn editor(
    ui: &mut egui::Ui,
    salt: &str,
    style: &mut TabStyle,
    inherited: &TabStyle,
    global: &str,
) {
    egui::Grid::new(("tab style", salt))
        .num_columns(2)
        .spacing(egui::vec2(10.0, 8.0))
        .show(ui, |ui| {
            ui.label(crate::lang::tr("Theme"));
            let default_name = if inherited.theme.is_empty() {
                global
            } else {
                inherited.theme.as_str()
            };
            let default_label = format!("{} ({default_name})", crate::lang::tr("Inherited"));
            let shown = if style.theme.is_empty() {
                default_label.clone()
            } else {
                style.theme.clone()
            };
            egui::ComboBox::from_id_salt(("tab theme", salt))
                .width(240.0)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut style.theme, String::new(), default_label);
                    for scheme in theme::all() {
                        ui.selectable_value(&mut style.theme, scheme.name.to_string(), scheme.name);
                    }
                });
            ui.end_row();

            let effective = style.or(inherited);
            ui.label(crate::lang::tr("Background"));
            let theme_back = scheme(
                &TabStyle {
                    background: String::new(),
                    ..effective.clone()
                },
                global,
            )
            .background;
            color_row(
                ui,
                &mut style.background,
                // A theme chosen here brings its own background.
                parse(&inherited.background).filter(|_| style.theme.is_empty()),
                theme_back,
                "the theme's own",
            );
            ui.end_row();

            ui.label(crate::lang::tr("Tab color"));
            color_row(
                ui,
                &mut style.tab,
                parse(&inherited.tab),
                crate::icons::COLORS[2].1,
                "automatic",
            );
            ui.end_row();
        });

    // How it will look.
    let effective = style.or(inherited);
    let scheme = scheme(&effective, global);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let tab = tab_color(&effective);
        let fill = tab.unwrap_or(ui.visuals().faint_bg_color);
        let text = if tab.is_some() {
            text_on(fill)
        } else {
            ui.visuals().text_color()
        };
        egui::Frame::new()
            .fill(fill)
            .corner_radius(egui::CornerRadius {
                nw: 5,
                ne: 5,
                sw: 0,
                se: 0,
            })
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(crate::lang::tr("Tab"))
                        .color(text)
                        .strong(),
                );
            });
        egui::Frame::new()
            .fill(scheme.background)
            .inner_margin(egui::Margin::symmetric(10, 4))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("user@server:~$ ")
                        .monospace()
                        .color(scheme.foreground),
                );
                ui.label(egui::RichText::new("ls").monospace().color(scheme.ansi(2)));
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let c = Color32::from_rgb(0x12, 0xab, 0xff);
        assert_eq!(parse(&hex(c)), Some(c));
        assert_eq!(parse("12abff"), None);
        assert_eq!(parse("#12abf"), None);
    }

    #[test]
    fn tab_color_falls_back() {
        let mut style = TabStyle::default();
        assert_eq!(tab_color(&style), None);
        style.background = "#102030".into();
        assert_eq!(tab_color(&style), parse("#102030"));
        style.tab = "#ff0000".into();
        assert_eq!(tab_color(&style), Some(Color32::RED));
    }
}
