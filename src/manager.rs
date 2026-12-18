//! The Session Manager: group tree, filter, mouse selection and drag and drop.

use std::collections::HashSet;

use eframe::egui::{self, Color32, Sense, Stroke, StrokeKind, collapsing_header::CollapsingState};

use crate::app::{Action, App};
use crate::icons::{self, Look};

/// Marks a drag of the selected sessions.
struct Dragged;

fn drop_target(ui: &egui::Ui, response: &egui::Response) -> bool {
    if response.dnd_hover_payload::<Dragged>().is_some() {
        let stroke = Stroke::new(1.5, ui.visuals().selection.stroke.color);
        ui.painter()
            .rect_stroke(response.rect, 3.0, stroke, StrokeKind::Inside);
    }
    response.dnd_release_payload::<Dragged>().is_some()
}

impl App {
    pub fn manager(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        // The filter and the two buttons share one look: same height and
        // corners.
        const HEIGHT: f32 = 28.0;
        ui.scope(|ui| {
            let visuals = ui.visuals_mut();
            for w in [
                &mut visuals.widgets.inactive,
                &mut visuals.widgets.hovered,
                &mut visuals.widgets.active,
            ] {
                w.corner_radius = egui::CornerRadius::same(6);
            }
            visuals.widgets.inactive.bg_stroke =
                Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color);
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(crate::lang::tr("Filter…"))
                    .margin(egui::vec2(8.0, 6.0))
                    .min_size(egui::vec2(0.0, HEIGHT))
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let width = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                let size = egui::vec2(width, HEIGHT);
                if ui
                    .add(egui::Button::new(crate::lang::tr("+ Session")).min_size(size))
                    .clicked()
                {
                    actions.push(Action::New(String::new()));
                }
                if ui
                    .add(egui::Button::new(crate::lang::tr("+ Group")).min_size(size))
                    .on_hover_text(crate::lang::tr("Selected sessions go into the new group"))
                    .clicked()
                {
                    // Selected sessions go into the new group.
                    let members = self.selected.iter().copied().collect();
                    actions.push(Action::NewFolder(String::new(), members));
                }
            });
        });
        // Below the buttons, so that selecting never shifts the tree.
        if self.selected.len() > 1 {
            ui.weak(format!("{} selected", self.selected.len()));
        }
        ui.add_space(6.0);

        let filter = self.filter.trim().to_lowercase();
        let visible: HashSet<usize> = self
            .store
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                filter.is_empty()
                    || [&s.name, &s.host, &s.folder]
                        .iter()
                        .any(|v| v.to_lowercase().contains(&filter))
            })
            .map(|(i, _)| i)
            .collect();
        let folders = self.store.all_folders();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut order = Vec::new();
                let filtering = !filter.is_empty();
                self.tree(ui, "", &folders, &visible, filtering, &mut order, actions);
                self.order = order;
                if self.store.sessions.is_empty() && folders.is_empty() {
                    ui.weak(crate::lang::tr("No sessions yet."));
                    if ui
                        .button(crate::lang::tr("Import PuTTY Sessions"))
                        .clicked()
                    {
                        actions.push(Action::Import);
                    }
                }
                // The empty space below: drop here to leave all groups.
                let size = ui.available_size().max(egui::vec2(0.0, 30.0));
                let rest = ui.allocate_response(size, Sense::click());
                if rest.clicked() {
                    self.clear_selection();
                }
                if drop_target(ui, &rest) {
                    let moved = self.selected.iter().copied().collect();
                    actions.push(Action::Move(moved, String::new()));
                }
            });
    }

    fn click_session(&mut self, i: usize, modifiers: egui::Modifiers) {
        let range = self.anchor.and_then(|anchor| {
            let a = self.order.iter().position(|&x| x == anchor)?;
            let b = self.order.iter().position(|&x| x == i)?;
            Some(a.min(b)..=a.max(b))
        });
        match range {
            Some(range) if modifiers.shift => {
                self.selected = self.order[range].iter().copied().collect();
            }
            _ if modifiers.command => {
                if !self.selected.remove(&i) {
                    self.selected.insert(i);
                }
                self.anchor = Some(i);
            }
            _ => {
                self.selected = [i].into();
                self.anchor = Some(i);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tree(
        &mut self,
        ui: &mut egui::Ui,
        parent: &str,
        folders: &[String],
        visible: &HashSet<usize>,
        filtering: bool,
        order: &mut Vec<usize>,
        actions: &mut Vec<Action>,
    ) {
        let children = folders.iter().filter(|f| match f.rsplit_once('/') {
            Some((head, _)) => head == parent,
            None => parent.is_empty(),
        });
        for folder in children {
            let prefix = format!("{folder}/");
            let has_match = visible.iter().any(|&i| {
                let f = &self.store.sessions[i].folder;
                f == folder || f.starts_with(&prefix)
            });
            if filtering && !has_match {
                continue;
            }
            let name = folder.rsplit('/').next().unwrap_or(folder);
            let look = self
                .store
                .icons
                .get(folder)
                .map(|t| Look::parse(t))
                .unwrap_or_default();
            let size = self.settings.list_font_size;
            let icon_dir = icons::dir_of(&self.path);
            let id = ui.make_persistent_id(("folder", folder));
            let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, true);
            if filtering {
                state.set_open(true);
            }
            // The heading is tinted with the group's colour, when it has one.
            let color = self
                .store
                .group_styles
                .get(folder)
                .and_then(crate::tabcolor::tab_color);
            let count = self
                .store
                .sessions
                .iter()
                .filter(|s| &s.folder == folder || s.folder.starts_with(&prefix))
                .count();
            let back = ui.painter().add(egui::Shape::Noop);
            ui.add_space(2.0);
            let header = state.show_header(ui, |ui| {
                ui.set_min_height(size + 10.0);
                look.show(ui, &icon_dir, size + 2.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(name).size(size).strong())
                        .selectable(false),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(count.to_string())
                            .size(size - 2.0)
                            .color(ui.visuals().weak_text_color()),
                    );
                });
            });
            let (_, head, _) = header
                .body(|ui| self.tree(ui, folder, folders, visible, filtering, order, actions));
            {
                let mut rect = head.response.rect;
                rect.max.x = ui.max_rect().max.x;
                let visuals = ui.visuals();
                let fill = match color {
                    Some(c) => c.gamma_multiply(0.18),
                    None => visuals.widgets.inactive.weak_bg_fill.gamma_multiply(0.6),
                };
                ui.painter()
                    .set(back, egui::Shape::rect_filled(rect, 6.0, fill));
                if let Some(c) = color {
                    let bar = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height()));
                    ui.painter().rect_filled(
                        bar,
                        egui::CornerRadius {
                            nw: 6,
                            sw: 6,
                            ne: 0,
                            se: 0,
                        },
                        c,
                    );
                }
            }
            // The whole row (not the arrow) toggles, takes drops and has a menu.
            let mut rect = head.response.rect;
            rect.min.x += size + 4.0;
            rect.max.x = ui.max_rect().max.x;
            let row = ui.interact(rect, id.with("row"), Sense::click());
            if row.clicked() {
                let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, true);
                state.toggle(ui);
                state.store(ui.ctx());
            }
            if drop_target(ui, &row) {
                let moved = self.selected.iter().copied().collect();
                actions.push(Action::Move(moved, folder.clone()));
            }
            row.context_menu(|ui| {
                if crate::iconset::button(ui, "New Session…", "New Session…", true).clicked() {
                    actions.push(Action::New(folder.clone()));
                }
                if crate::iconset::button(ui, "New Subgroup", "New Subgroup…", true).clicked() {
                    actions.push(Action::NewFolder(folder.clone(), Vec::new()));
                }
                if crate::iconset::button(ui, "Name and Icon", "Name and Icon…", true).clicked() {
                    actions.push(Action::EditFolder(folder.clone()));
                }
                if crate::iconset::button(ui, "Set Color", "Set Color…", true).clicked() {
                    actions.push(Action::SetColor(crate::app::ColorTarget::Group(
                        folder.clone(),
                    )));
                }
                if crate::iconset::button(
                    ui,
                    "Login for All Sessions",
                    "Login for All Sessions…",
                    true,
                )
                .on_hover_text(crate::lang::tr(
                    "One KeePass login (and login script) for every session in the group",
                ))
                .clicked()
                {
                    actions.push(Action::GroupLogin(folder.clone()));
                }
                if !self.settings.gateways.is_empty()
                    && crate::iconset::button(
                        ui,
                        "Gateway for All Sessions",
                        "Gateway for All Sessions…",
                        true,
                    )
                    .on_hover_text(crate::lang::tr(
                        "Send every session in the group through one gateway",
                    ))
                    .clicked()
                {
                    actions.push(Action::GroupGateway(folder.clone()));
                }
                if crate::iconset::button(ui, "Delete Group", "Delete Group", true).clicked() {
                    actions.push(Action::DeleteFolder(folder.clone()));
                }
            });
        }

        let mut here: Vec<usize> = visible
            .iter()
            .copied()
            .filter(|&i| self.store.sessions[i].folder == parent)
            .collect();
        here.sort_by_key(|&i| (self.store.sessions[i].name.to_lowercase(), i));
        for i in here {
            order.push(i);
            let session = self.store.sessions[i].clone();
            let open = self.tabs.iter().any(|t| {
                t.session.name == session.name && t.session.host == session.host && t.is_running()
            });
            let size = self.settings.list_font_size;
            let selected = self.selected.contains(&i);
            // A row of its own: status dot, name, the host on the right and
            // the session's own colour as a bar at the left edge.
            let width = ui.available_width();
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(width, size + 12.0), Sense::click_and_drag());
            let response = response.on_hover_text(format!("{}:{}", session.host, session.port));
            if ui.is_rect_visible(rect) {
                let visuals = ui.visuals();
                let painter = ui.painter();
                if selected {
                    painter.rect_filled(rect, 6.0, visuals.selection.bg_fill);
                } else if response.hovered() {
                    painter.rect_filled(rect, 6.0, visuals.widgets.hovered.weak_bg_fill);
                }
                let own = !session.style.is_empty();
                if let Some(color) = own
                    .then(|| crate::tabcolor::tab_color(&self.store.style_of(&session)))
                    .flatten()
                {
                    let bar = egui::Rect::from_min_size(
                        rect.min + egui::vec2(0.0, 4.0),
                        egui::vec2(3.0, rect.height() - 8.0),
                    );
                    painter.rect_filled(bar, 1.5, color);
                }
                // While a tab of the session is in a tab group: the group's
                // colour, beside the session's own bar. Shown only.
                let group_color = self
                    .tabs
                    .iter()
                    .filter(|t| t.session.name == session.name && t.session.host == session.host)
                    .find_map(|t| t.group)
                    .and_then(|g| self.tab_groups.iter().find(|x| x.id == g))
                    .map(|g| g.color);
                if let Some(color) = group_color {
                    let bar = egui::Rect::from_min_size(
                        rect.min + egui::vec2(4.0, 4.0),
                        egui::vec2(3.0, rect.height() - 8.0),
                    );
                    painter.rect_filled(bar, 1.5, color);
                }
                let text = if selected {
                    visuals.selection.stroke.color
                } else {
                    visuals.text_color()
                };
                let weak = if selected {
                    text.gamma_multiply(0.75)
                } else {
                    visuals.weak_text_color()
                };
                let dot = rect.left_center() + egui::vec2(12.0, 0.0);
                if open {
                    painter.circle_filled(dot, 4.0, Color32::from_rgb(0x3f, 0xb9, 0x50));
                } else {
                    painter.circle_stroke(dot, 3.5, Stroke::new(1.3, weak));
                }
                let font = egui::FontId::proportional(size);
                let name = painter.layout_no_wrap(session.name.clone(), font.clone(), text);
                let name_pos = egui::pos2(dot.x + 10.0, rect.center().y - name.size().y / 2.0);
                let name_right = name_pos.x + name.size().x;
                painter.galley(name_pos, name, text);
                // The host, if there is room for it.
                let host = if session.is_local() {
                    String::new()
                } else {
                    session.host.clone()
                };
                let small = egui::FontId::proportional(size - 2.0);
                let host = painter.layout_no_wrap(host, small, weak);
                let host_x = rect.right() - 8.0 - host.size().x;
                if host_x > name_right + 12.0 {
                    painter.galley(
                        egui::pos2(host_x, rect.center().y - host.size().y / 2.0),
                        host,
                        weak,
                    );
                }
            }
            if response.clicked() {
                let modifiers = ui.input(|input| input.modifiers);
                self.click_session(i, modifiers);
            }
            // Acting on an unselected row selects just that row.
            if (response.secondary_clicked() || response.drag_started())
                && !self.selected.contains(&i)
            {
                self.selected = [i].into();
                self.anchor = Some(i);
            }
            if response.dragged() {
                response.dnd_set_drag_payload(Dragged);
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            }
            if response.double_clicked() {
                actions.push(Action::Connect(vec![session.clone()]));
            }
            response.context_menu(|ui| self.session_menu(ui, i, folders, actions));
        }
    }

    fn session_menu(
        &self,
        ui: &mut egui::Ui,
        clicked: usize,
        folders: &[String],
        actions: &mut Vec<Action>,
    ) {
        let selected: Vec<usize> = self.selected.iter().copied().collect();
        let sessions: Vec<_> = selected
            .iter()
            .filter_map(|&i| self.store.sessions.get(i).cloned())
            .collect();
        let many = selected.len() > 1;
        let connect = if many {
            format!("Connect {} Sessions", selected.len())
        } else {
            "Connect".into()
        };
        if crate::iconset::button(ui, "Connect selected session", &connect, true).clicked() {
            actions.push(Action::Connect(sessions.clone()));
        }
        if !many {
            if crate::iconset::button(ui, "Open SFTP", "Open SFTP", true).clicked()
                && let Some(s) = sessions.first()
            {
                actions.push(Action::Files(s.clone()));
            }
            if crate::iconset::button(ui, "Properties", "Properties…", true).clicked() {
                actions.push(Action::Edit(clicked));
            }
            if crate::iconset::button(ui, "Duplicate", "Duplicate…", true).clicked() {
                actions.push(Action::Duplicate(clicked));
            }
            if crate::iconset::button(ui, "Set Color", "Set Color…", true).clicked() {
                actions.push(Action::SetColor(crate::app::ColorTarget::Session(clicked)));
            }
        }
        ui.separator();
        if crate::iconset::button(ui, "Group Selected", "Group Selected…", true).clicked() {
            actions.push(Action::NewFolder(String::new(), selected.clone()));
        }
        crate::iconset::submenu(ui, "Move to", &crate::lang::tr("Move to"), |ui| {
            if ui.button(crate::lang::tr("(no group)")).clicked() {
                actions.push(Action::Move(selected.clone(), String::new()));
            }
            for folder in folders {
                if crate::iconset::button(ui, "Group", folder, true).clicked() {
                    actions.push(Action::Move(selected.clone(), folder.clone()));
                }
            }
        });
        ui.separator();
        if crate::iconset::button(ui, "Delete", "Delete…", true).clicked() {
            actions.push(Action::Delete(selected));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_exist_in_the_built_in_fonts() {
        use skrifa::MetadataProvider;

        let definitions = egui::FontDefinitions::default();
        let fonts = &definitions.families[&egui::FontFamily::Proportional];
        let missing: Vec<&&str> = crate::icons::GLYPHS
            .iter()
            .chain(&["⬆", "⟳", "➡", "⬅", "📄", "×"])
            .filter(|s| {
                let c = s.chars().next().unwrap_or(' ');
                !fonts.iter().any(|name| {
                    let data = &definitions.font_data[name];
                    skrifa::FontRef::from_index(AsRef::<[u8]>::as_ref(&*data.font), data.index)
                        .is_ok_and(|font| font.charmap().map(c).is_some())
                })
            })
            .collect();
        assert!(missing.is_empty(), "missing glyphs: {missing:?}");
    }
}
