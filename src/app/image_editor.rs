use egui::{self, Context, DragValue, Id, Key, Modal, Modifiers, Vec2};

use crate::board::items::{ImageBlock, Item};

use super::{
    NotesGraph,
    editor::EditorAction,
    size_control::{POSITIVE_SIZE, size_control},
};

pub(super) struct ImageEditor {
    index: usize,
    dimensions: [f64; 2],
    rotation: f32,
    keep_ratio: bool,
    ratio: f64,
}

impl ImageEditor {
    const MAX_DIMENSION: f32 = f32::MAX / 4.0;

    fn new(index: usize, image: &ImageBlock) -> Self {
        let dimensions = [f64::from(image.size.x), f64::from(image.size.y)];
        Self {
            index,
            dimensions,
            rotation: image.rotation,
            keep_ratio: true,
            ratio: dimensions[0] / dimensions[1],
        }
    }

    fn show_dimension(&mut self, ui: &mut egui::Ui, axis: usize) {
        let factor = if axis == 0 {
            self.ratio.recip()
        } else {
            self.ratio
        };
        let minimum = *POSITIVE_SIZE.start();
        let range = if self.keep_ratio {
            ((f64::from(minimum) / factor) as f32).max(minimum)
                ..=((f64::from(Self::MAX_DIMENSION) / factor) as f32).min(Self::MAX_DIMENSION)
        } else {
            minimum..=Self::MAX_DIMENSION
        };
        let mut size = self.dimensions[axis] as f32;
        let previous = size;
        size_control(ui, &mut size, range, "", " px");
        if size != previous {
            self.dimensions[axis] = f64::from(size);
            if self.keep_ratio {
                self.dimensions[1 - axis] = f64::from(size) * factor;
            }
        }
    }

    fn show(&mut self, ctx: &Context) -> EditorAction {
        let confirm = ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Enter));
        let dialog = Modal::new(Id::new("image_editor")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading("Modifier l’image");
            egui::Grid::new("image_dimensions").show(ui, |ui| {
                ui.label("Largeur");
                ui.horizontal(|ui| {
                    self.show_dimension(ui, 0);
                    if ui
                        .checkbox(&mut self.keep_ratio, "Garder les proportions")
                        .changed()
                    {
                        self.ratio = self.dimensions[0] / self.dimensions[1];
                    }
                });
                ui.end_row();

                ui.label("Hauteur");
                self.show_dimension(ui, 1);
                ui.end_row();

                ui.label("Rotation");
                ui.horizontal(|ui| {
                    ui.add(
                        DragValue::new(&mut self.rotation)
                            .range(-180.0..=180.0)
                            .suffix("°"),
                    );
                    for (label, amount) in [("−90°", -90.0), ("+90°", 90.0)] {
                        if ui.button(label).clicked() {
                            self.rotation =
                                (self.rotation + amount + 180.0).rem_euclid(360.0) - 180.0;
                        }
                    }
                });
                ui.end_row();
            });

            let valid = self.dimensions.iter().all(|&value| {
                (*POSITIVE_SIZE.start()..=Self::MAX_DIMENSION).contains(&(value as f32))
            });
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let save = ui.add_enabled(valid, egui::Button::new("Valider"));
                if save.clicked() || (save.enabled() && confirm) {
                    EditorAction::Save
                } else if ui.button("Annuler").clicked() {
                    EditorAction::Cancel
                } else {
                    EditorAction::Pending
                }
            })
            .inner
        });
        if dialog.should_close() {
            EditorAction::Cancel
        } else {
            dialog.inner
        }
    }
}

impl NotesGraph {
    pub(super) fn selected_image(&self) -> Option<usize> {
        let index = self.selection.indices().next()?;
        (self.selection.len() == 1
            && matches!(
                self.document.active().items().get(index).map(Item::content),
                Some(Item::Image(_))
            ))
        .then_some(index)
    }

    pub(super) fn open_image_editor(&mut self, index: usize) {
        if let Some(Item::Image(image)) =
            self.document.active().items().get(index).map(Item::content)
        {
            self.image_editor = Some(ImageEditor::new(index, image));
        }
    }

    pub(super) fn show_image_editor(&mut self, ctx: &Context) {
        let Some(editor) = &mut self.image_editor else {
            return;
        };
        match editor.show(ctx) {
            EditorAction::Pending => {}
            EditorAction::Cancel => self.image_editor = None,
            EditorAction::Save => {
                let editor = self.image_editor.take().expect("éditeur d’image ouvert");
                if let Some(Item::Image(image)) = self
                    .document
                    .active()
                    .items()
                    .get(editor.index)
                    .map(Item::content)
                {
                    let mut image = image.clone();
                    image.size =
                        Vec2::new(editor.dimensions[0] as f32, editor.dimensions[1] as f32);
                    image.rotation = editor.rotation;
                    if self.edits.put_item(
                        &mut self.document,
                        Some(editor.index),
                        Item::Image(image),
                    ) {
                        self.storage.changed();
                    }
                }
                ctx.request_repaint();
            }
        }
    }
}
