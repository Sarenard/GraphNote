use egui::{Response, Ui};

use crate::board::{
    camera::Camera,
    items::{Item, ItemGeometry},
};

use super::{
    NotesGraph,
    selection::{SelectionView, pick_item},
};

#[derive(Clone, Copy)]
enum Action {
    Group,
    Ungroup,
    Transform,
    Pixelated(bool),
}

impl NotesGraph {
    pub(super) fn show_selection_menu(
        &mut self,
        ui: &Ui,
        response: &Response,
        geometry: &[(usize, ItemGeometry)],
        camera: &Camera,
    ) {
        if response.secondary_clicked()
            && let Some(position) = response.interact_pointer_pos()
        {
            let hit = pick_item(
                self.document.active_mut(),
                geometry,
                camera,
                self.viewport,
                position,
                ui.pixels_per_point(),
            );
            let items = self.document.active().items();
            let view = SelectionView {
                items,
                geometry,
                camera,
                viewport: self.viewport,
            };
            if !hit.is_some_and(|index| self.selection.contains(index))
                && !self
                    .selection
                    .bounds(&view)
                    .expand(7.0 / ui.pixels_per_point())
                    .contains(position)
            {
                if let Some(index) = hit {
                    self.selection.select_hit(items, index, false);
                } else {
                    return;
                }
            }
        }
        if self.selection.len() == 0 {
            return;
        }
        let mut action = None;
        response.context_menu(|ui| {
            let items = self.document.active().items();
            let mut ids = self
                .selection
                .indices()
                .map(|index| items[index].group_id());
            let first = ids.next().flatten();
            let single_group = first.is_some() && ids.all(|id| id == first);
            let has_group = first.is_some()
                || self
                    .selection
                    .indices()
                    .any(|index| items[index].group_id().is_some());
            for (enabled, label, choice) in [
                (
                    self.selection.len() > 1 && !single_group,
                    "Grouper",
                    Action::Group,
                ),
                (has_group, "Dégrouper", Action::Ungroup),
                (
                    true,
                    if self.selection.transform_mode {
                        "Fermer les poignées"
                    } else {
                        "Transformer…"
                    },
                    Action::Transform,
                ),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                    action = Some(choice);
                    ui.close();
                }
            }
            let mut images =
                self.selection
                    .indices()
                    .filter_map(|index| match items[index].content() {
                        Item::Image(image) if !image.is_pdf_page() => Some(image.pixelated),
                        _ => None,
                    });
            if let Some(first) = images.next() {
                let pixelated = first && images.all(|state| state);
                let label = if pixelated {
                    "Lisser les images"
                } else {
                    "Pixels nets"
                };
                if ui.button(label).clicked() {
                    action = Some(Action::Pixelated(!pixelated));
                    ui.close();
                }
            }
        });
        if let Some(action) = action {
            let board = self.document.active();
            let id = match action {
                Action::Pixelated(pixelated) => {
                    if self.edits.set_image_sampling(
                        &mut self.document,
                        self.selection.indices(),
                        pixelated,
                    ) {
                        self.storage.changed();
                        ui.ctx().request_repaint();
                    }
                    return;
                }
                Action::Transform => {
                    self.selection.transform_mode = !self.selection.transform_mode;
                    ui.ctx().request_repaint();
                    return;
                }
                Action::Group => {
                    let Some(id) = board.last_group_id().checked_add(1) else {
                        self.file_error =
                            Some("Impossible d’ajouter un identifiant de groupe.".into());
                        return;
                    };
                    Some(id)
                }
                Action::Ungroup => None,
            };
            let changes = self
                .selection
                .indices()
                .filter_map(|index| {
                    let item = &board.items()[index];
                    (item.group_id() != id).then(|| (index, item.clone().with_group(id)))
                })
                .collect();
            if self.edits.group_items(&mut self.document, changes) {
                self.storage.changed();
                ui.ctx().request_repaint();
            }
        }
    }
}
