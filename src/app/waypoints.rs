use eframe::egui::{
    self, Button, Context, Id, Key, Modal, Modifiers, RichText, ScrollArea, TextEdit, Ui, Vec2,
};

use crate::{board::camera::Camera, document::Waypoint};

use super::{editor::EditorAction, theme::Palette};

pub enum WaypointAction {
    Collapse,
    Add,
    Go(usize),
    Rename(usize),
    Remove(usize),
}

pub fn show_list(
    ui: &mut Ui,
    waypoints: &[Waypoint],
    camera: &Camera,
    palette: Palette,
) -> Option<WaypointAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Repères")
                .size(17.0)
                .strong()
                .color(palette.ink),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .button("›")
                .on_hover_text("Replier les repères")
                .clicked()
            {
                action = Some(WaypointAction::Collapse);
            }
            if ui
                .button("+ Ajouter")
                .on_hover_text("Enregistrer la vue actuelle")
                .clicked()
            {
                action = Some(WaypointAction::Add);
            }
        });
    });
    ui.add_space(12.0);

    if waypoints.is_empty() {
        ui.label(
            RichText::new(
                "Enregistrez une vue pour retrouver un chapitre, un thème ou une zone du tableau.",
            )
            .color(palette.muted),
        );
    }

    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (index, waypoint) in waypoints.iter().enumerate() {
                ui.push_id(index, |ui| {
                    ui.horizontal(|ui| {
                        let go = Button::new(&waypoint.name)
                            .truncate()
                            .selected(camera == &waypoint.camera)
                            .min_size(Vec2::new((ui.available_width() - 34.0).max(0.0), 28.0));
                        if ui.add(go).on_hover_text(&waypoint.name).clicked() {
                            action = Some(WaypointAction::Go(index));
                        }
                        ui.menu_button("…", |ui| {
                            if ui.button("Renommer").clicked() {
                                action = Some(WaypointAction::Rename(index));
                                ui.close();
                            }
                            if ui.button("Supprimer").clicked() {
                                action = Some(WaypointAction::Remove(index));
                                ui.close();
                            }
                        })
                        .response
                        .on_hover_text("Options du repère");
                    });
                });
            }
        });
    action
}

pub struct WaypointEditor {
    pub index: Option<usize>,
    pub waypoint: Waypoint,
    autofocus: bool,
}

impl WaypointEditor {
    pub fn new(index: Option<usize>, name: String, camera: Camera) -> Self {
        Self {
            index,
            waypoint: Waypoint { name, camera },
            autofocus: true,
        }
    }

    pub fn show(&mut self, ctx: &Context) -> EditorAction {
        let confirm = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let dialog = Modal::new(Id::new("waypoint_editor")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.heading(if self.index.is_some() {
                "Renommer le repère"
            } else {
                "Nouveau repère"
            });
            ui.add_space(8.0);
            let name = ui.add(
                TextEdit::singleline(&mut self.waypoint.name)
                    .desired_width(f32::INFINITY)
                    .char_limit(90)
                    .hint_text("Nom du repère"),
            );
            if std::mem::take(&mut self.autofocus) {
                name.request_focus();
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let save = ui.add_enabled(
                    !self.waypoint.name.trim().is_empty(),
                    Button::new("Valider"),
                );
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
