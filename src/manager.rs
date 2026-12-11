//! The Session Manager: group tree, filter, mouse selection and drag and drop.

use std::collections::HashSet;

use eframe::egui::{self, Sense, Stroke, StrokeKind};

use crate::app::{Action, App};

/// Icons offered for groups. All are part of egui's built-in fonts.
pub const ICONS: &[&str] = &[
    "📁", "🖥", "💻", "💾", "🌐", "📡", "🔒", "☁", "⭐", "⚙", "🔥", "🏠", "🔧", "📦", "🐧", "⚠",
    "🔌", "📊",
];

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
        // The count lives in the title so that selecting never shifts the tree.
        ui.horizontal(|ui| {
            ui.strong("Session Manager");
            if self.selected.len() > 1 {
                ui.weak(format!("{} selected", self.selected.len()));
            }
        });
        ui.horizontal(|ui| {
            if ui.button("+ Session").clicked() {
                actions.push(Action::New(String::new()));
            }
            if ui.button("+ Group").clicked() {
                // Selected sessions go into the new group.
                let members = self.selected.iter().copied().collect();
                actions.push(Action::NewFolder(String::new(), members));
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text("Filter…")
                .desired_width(f32::INFINITY),
        );
        ui.separator();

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
                    ui.weak("No sessions yet.");
                    if ui.button("Import PuTTY Sessions").clicked() {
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
            let icon = self
                .store
                .icons
                .get(folder)
                .map_or(ICONS[0], String::as_str);
            let header = egui::CollapsingHeader::new(format!("{icon} {name}"))
                .id_salt(folder)
                .default_open(true)
                .open(filtering.then_some(true))
                .show(ui, |ui| {
                    self.tree(ui, folder, folders, visible, filtering, order, actions)
                });
            if drop_target(ui, &header.header_response) {
                let moved = self.selected.iter().copied().collect();
                actions.push(Action::Move(moved, folder.clone()));
            }
            header.header_response.context_menu(|ui| {
                if ui.button("New Session…").clicked() {
                    actions.push(Action::New(folder.clone()));
                }
                if ui.button("New Subgroup…").clicked() {
                    actions.push(Action::NewFolder(folder.clone(), Vec::new()));
                }
                if ui.button("Name and Icon…").clicked() {
                    actions.push(Action::EditFolder(folder.clone()));
                }
                if ui.button("Delete Group").clicked() {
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
            let response = ui
                .add(
                    egui::Button::selectable(self.selected.contains(&i), &session.name)
                        .sense(Sense::click_and_drag()),
                )
                .on_hover_text(format!("{}:{}", session.host, session.port));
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
        if ui.button(connect).clicked() {
            actions.push(Action::Connect(sessions.clone()));
        }
        if !many {
            if ui.button("Open SFTP").clicked()
                && let Some(s) = sessions.first()
            {
                actions.push(Action::Files(s.clone()));
            }
            if ui.button("Properties…").clicked() {
                actions.push(Action::Edit(clicked));
            }
            if ui.button("Duplicate…").clicked() {
                actions.push(Action::Duplicate(clicked));
            }
        }
        ui.separator();
        if ui.button("Group Selected…").clicked() {
            actions.push(Action::NewFolder(String::new(), selected.clone()));
        }
        ui.menu_button("Move to", |ui| {
            if ui.button("(no group)").clicked() {
                actions.push(Action::Move(selected.clone(), String::new()));
            }
            for folder in folders {
                if ui.button(folder).clicked() {
                    actions.push(Action::Move(selected.clone(), folder.clone()));
                }
            }
        });
        ui.separator();
        if ui.button("Delete…").clicked() {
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
        let missing: Vec<&&str> = ICONS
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
