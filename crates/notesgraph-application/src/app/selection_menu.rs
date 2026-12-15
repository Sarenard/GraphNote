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
    Timelapse,
    Pixelated(bool),
    Reorder { front: bool },
}

impl NotesGraph {
    pub(super) fn show_selection_menu(
        &mut self,
        ui: &Ui,
        response: &Response,
        geometry: &[(usize, ItemGeometry)],
        camera: &Camera,
    ) -> bool {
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
                && (hit.is_some_and(|index| matches!(items[index].content(), Item::Image(_)))
                    || !self
                        .selection
                        .bounds(&view)
                        .expand(7.0 / ui.pixels_per_point())
                        .contains(position))
            {
                if let Some(index) = hit {
                    self.selection.select_hit(items, index, false);
                } else {
                    return false;
                }
            }
        }
        if self.selection.len() == 0 {
            return false;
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
                    if self.selection.is_transform_mode() {
                        "Fermer les poignées"
                    } else {
                        "Transformer…"
                    },
                    Action::Transform,
                ),
                (true, "Timelapse de la sélection", Action::Timelapse),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                    action = Some(choice);
                    ui.close();
                }
            }
            if self
                .selection
                .indices()
                .any(|index| matches!(items[index].content(), Item::Image(_)))
            {
                for (label, front) in [
                    ("Mettre au premier plan", true),
                    ("Mettre à l’arrière-plan", false),
                ] {
                    if ui.button(label).clicked() {
                        action = Some(Action::Reorder { front });
                        ui.close();
                    }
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
            if matches!(action, Action::Timelapse) {
                self.open_timelapse_for_items(ui.ctx(), self.selection.indices().collect());
                return false;
            }
            let board = self.document.active();
            let id = match action {
                Action::Timelapse => unreachable!("le timelapse est traité avant les éditions"),
                Action::Pixelated(pixelated) => {
                    if self.edits.set_image_sampling(
                        &mut self.document,
                        self.selection.indices(),
                        pixelated,
                    ) {
                        self.storage.changed();
                        ui.ctx().request_repaint();
                    }
                    return false;
                }
                Action::Reorder { front } => {
                    let indices = self.selection.indices().collect();
                    if let Some(range) =
                        self.edits.reorder_items(&mut self.document, indices, front)
                    {
                        self.selection.select(range);
                        self.storage.changed();
                        ui.ctx().request_repaint();
                        return true;
                    }
                    return false;
                }
                Action::Transform => {
                    self.selection.toggle_transform_mode();
                    ui.ctx().request_repaint();
                    return false;
                }
                Action::Group => {
                    let Some(id) = board.last_group_id().checked_add(1) else {
                        self.file_error =
                            Some("Impossible d’ajouter un identifiant de groupe.".into());
                        return false;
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
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::theme::Palette,
        board::{
            camera::Zoom,
            coordinates::WorldPoint,
            items::{ImageBlock, RasterImage},
        },
        document::{Document, storage::Storage},
    };
    use egui::{
        Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2,
    };

    #[test]
    fn image_menu_reorders_the_group_and_keeps_undo_after_reopening() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Images.notesgraph");
        let document = Document::default();
        let storage = Storage::save_as(path.clone(), &document, false).unwrap();
        let ctx = Context::default();
        let mut app = NotesGraph::new(&ctx, storage, document);
        let raster = RasterImage::from_rgba(1, 1, &[200, 80, 20, 255]).unwrap();
        let image = |x, group| {
            Item::Image(ImageBlock::new(
                WorldPoint::from_units(x, 0.0),
                Zoom::default(),
                Vec2::splat(100.0),
                raster.clone(),
            ))
            .with_group(group)
        };
        let a = image(-30.0, Some(1));
        let b = image(30.0, None);
        let c = image(180.0, Some(1));
        app.edits
            .append_items(&mut app.document, vec![a.clone(), b.clone(), c.clone()]);

        let frame = |app: &mut NotesGraph, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(600.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let menu_was_open = egui::Popup::is_any_open(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.show_canvas(ui, Palette::new(true), menu_was_open);
                    });
                },
            )
        };
        let click = |app: &mut NotesGraph, pos, button| {
            let event = |pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            frame(app, vec![Event::PointerMoved(pos)]);
            frame(app, vec![event(true)]);
            frame(app, vec![event(false)])
        };
        let command = |app: &mut NotesGraph, output: FullOutput, label| {
            let position = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    Shape::Text(text) if text.galley.text() == label => {
                        Some(text.visual_bounding_rect().center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("commande introuvable {label}"));
            click(app, position, PointerButton::Primary);
        };

        frame(&mut app, vec![]);
        let center = app.viewport.center();
        click(&mut app, center - Vec2::X * 50.0, PointerButton::Secondary);
        assert!(app.selection.indices().eq([0, 2]));
        assert!(egui::Popup::is_any_open(&ctx));
        let menu = frame(&mut app, vec![]);
        command(&mut app, menu, "Mettre au premier plan");
        assert!(app.document.active().items() == [b.clone(), a.clone(), c.clone()]);
        assert!(app.selection.indices().eq(1..3));

        click(&mut app, center, PointerButton::Secondary);
        assert!(egui::Popup::is_any_open(&ctx));
        let menu = frame(&mut app, vec![]);
        command(&mut app, menu, "Mettre à l’arrière-plan");
        assert!(app.document.active().items() == [a.clone(), c.clone(), b.clone()]);
        assert!(app.selection.indices().eq(0..2));

        app.flush_current().unwrap();
        drop(app);
        let mut document = Storage::read_file(&path).unwrap();
        let mut edits = document.take_history();
        assert!(edits.undo(&mut document));
        assert!(document.active().items() == [b.clone(), a.clone(), c.clone()]);
        assert!(edits.undo(&mut document));
        assert!(document.active().items() == [a.clone(), b.clone(), c.clone()]);
        assert!(edits.redo(&mut document));
        assert!(edits.redo(&mut document));
        assert!(document.active().items() == [a, c, b]);
    }
}
