use eframe::egui::{
    self, Button, Color32, Key, Margin, Modifiers, RichText, Sense, Stroke, Theme, Ui, Vec2,
};

use crate::board::camera::{Background, Camera};

use super::{
    NotesGraph, Tool,
    editing::EditAction,
    files::FileAction,
    theme::{ACCENT, Palette, chrome},
};

impl NotesGraph {
    pub(super) fn show_toolbar(
        &mut self,
        ctx: &egui::Context,
        palette: Palette,
    ) -> (Option<FileAction>, Option<EditAction>) {
        let available = self.controls_available();
        let mut file_action = None;
        let mut edit_action = None;
        if available {
            ctx.input_mut(|input| {
                file_action = [
                    FileAction::New,
                    FileAction::Open,
                    FileAction::SaveAs,
                    FileAction::Save,
                ]
                .into_iter()
                .find(|action| input.consume_shortcut(&action.shortcut()));
                edit_action = if input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) {
                    Some(EditAction::Redo)
                } else {
                    [EditAction::Undo, EditAction::Redo]
                        .into_iter()
                        .find(|action| input.consume_shortcut(&action.shortcut()))
                };
            });
        }
        egui::TopBottomPanel::top("toolbar")
            .frame(chrome(palette, Margin::symmetric(16, 10)))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("NotesGraph")
                            .size(21.0)
                            .strong()
                            .color(palette.ink),
                    );
                    ui.add_space(16.0);
                    ui.separator();
                    ui.add_space(8.0);
                    for (tool, label) in [
                        (Tool::Select, "Sélection"),
                        (Tool::Text, "Texte"),
                        (Tool::Latex, "LaTeX"),
                        (Tool::Pen, "Stylo"),
                        (Tool::Eraser, "Gomme"),
                        (Tool::Bucket, "Seau"),
                        (Tool::Arrow, "Flèche"),
                        (Tool::Link, "Lien"),
                        (Tool::Ocr, "OCR"),
                    ] {
                        let selected = self.tool == tool;
                        let mut button = Button::new(label)
                            .selected(selected)
                            .min_size(Vec2::new(0.0, 30.0));
                        if selected {
                            button = button
                                .stroke(Stroke::new(1.0_f32, ACCENT))
                                .fill(palette.canvas);
                        }

                        if ui
                            .add_enabled(available, button)
                            .on_hover_text(tool.hint())
                            .clicked()
                            && !selected
                        {
                            self.selection.clear();
                            self.bucket_notice = None;
                            self.tool = tool;
                        }
                    }
                    if ui.available_width() < 260.0 {
                        ui.end_row();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if self.document.dark {
                            "Mode clair"
                        } else {
                            "Mode sombre"
                        };
                        if ui.add_enabled(available, Button::new(label)).clicked() {
                            self.document.dark = !self.document.dark;
                            ctx.set_theme(if self.document.dark {
                                Theme::Dark
                            } else {
                                Theme::Light
                            });
                            ctx.request_repaint();
                        }
                        if ui
                            .add_enabled(
                                available,
                                Button::new("Repères").selected(self.waypoints_visible),
                            )
                            .clicked()
                        {
                            self.waypoints_visible = !self.waypoints_visible;
                            ctx.request_repaint();
                        }
                        ui.menu_button("Fichier", |ui| {
                            for choice in [
                                FileAction::New,
                                FileAction::Open,
                                FileAction::Save,
                                FileAction::SaveAs,
                            ] {
                                let shortcut = ctx.format_shortcut(&choice.shortcut());
                                if ui
                                    .add_enabled(
                                        available,
                                        Button::new(choice.label()).shortcut_text(shortcut),
                                    )
                                    .clicked()
                                {
                                    file_action = Some(choice);
                                    ui.close();
                                }
                            }
                        });
                        ui.menu_button("Édition", |ui| {
                            for choice in [
                                EditAction::Undo,
                                EditAction::Redo,
                                EditAction::Cut,
                                EditAction::Copy,
                                EditAction::Paste,
                            ] {
                                let shortcut = ctx.format_shortcut(&choice.shortcut());
                                if ui
                                    .add_enabled(
                                        available && choice.available(&self.edits, &self.selection),
                                        Button::new(choice.label()).shortcut_text(shortcut),
                                    )
                                    .clicked()
                                {
                                    edit_action = Some(choice);
                                    ui.close();
                                }
                            }
                        });
                    });
                });
            });
        (file_action, edit_action)
    }

    pub(super) fn show_status(&mut self, ctx: &egui::Context, palette: Palette) {
        let available = self.controls_available();
        let recenter = available
            && !ctx.wants_keyboard_input()
            && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        egui::TopBottomPanel::bottom("status")
            .frame(chrome(palette, Margin::symmetric(16, 6)))
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let hint = match self.selection.len() {
                        0 if self.ocr_job.is_some() => "Reconnaissance du texte…".to_owned(),
                        0 if self.tool == Tool::Bucket => {
                            self.bucket_notice.unwrap_or(self.tool.hint()).to_owned()
                        }
                        0 => self.tool.hint().to_owned(),
                        1 => "1 objet sélectionné  ·  Suppr pour effacer".to_owned(),
                        count => format!("{count} objets sélectionnés  ·  Suppr pour effacer"),
                    };
                    if ui
                        .add_enabled(available, Button::new("Origine"))
                        .on_hover_text("Recentrer le tableau et rétablir le zoom (Entrée)")
                        .clicked()
                        || recenter
                    {
                        self.document.active_mut().camera = Camera::default();
                    }
                    ui.add_enabled_ui(available, |ui| {
                        let background = &mut self.document.active_mut().background;
                        ui.menu_button(format!("Fond · {}", background.label()), |ui| {
                            for choice in [Background::Grid, Background::White, Background::Black] {
                                if ui
                                    .selectable_value(background, choice, choice.label())
                                    .clicked()
                                {
                                    self.storage.changed();
                                    ui.close();
                                }
                            }
                        });
                    });
                    if let Some(error) = &self.storage.error {
                        ui.colored_label(ui.visuals().error_fg_color, "Sauvegarde en échec")
                            .on_hover_text(error);
                    }
                    if let Some(index) = self.selected_image()
                        && ui
                            .add_enabled(available, Button::new("Modifier l’image…"))
                            .clicked()
                    {
                        self.open_image_editor(index);
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("{hint}  ·  Espace + glisser  ·  Molette"))
                                .color(palette.muted),
                        )
                        .truncate(),
                    );
                });
            });
    }

    pub(super) fn show_zoom_controls(&mut self, ctx: &egui::Context, palette: Palette) {
        egui::SidePanel::right("zoom_controls")
            .exact_width(52.0)
            .frame(chrome(palette, Margin::same(6)))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    for (label, hint, factor) in
                        [("+", "Zoom avant", 1.25), ("−", "Zoom arrière", 0.8)]
                    {
                        let button = Button::new(RichText::new(label).size(24.0))
                            .min_size(Vec2::splat(40.0));
                        if ui
                            .add_enabled(self.controls_available(), button)
                            .on_hover_text(hint)
                            .clicked()
                        {
                            self.zoom_at_center(factor);
                        }
                    }
                    let zoom = self.document.active().camera.zoom.label();
                    ui.add(egui::Label::new(&zoom).truncate())
                        .on_hover_text(zoom);
                });
            });
    }

    pub(super) fn show_ink_picker(&mut self, ui: &mut Ui, available: bool, default: Color32) {
        ui.add_enabled_ui(available, |ui| {
            ui.menu_button("Encre", |ui| {
                if ui
                    .selectable_label(self.ink.is_none(), "Automatique")
                    .clicked()
                {
                    self.ink = None;
                    ui.close();
                }
                for (name, rgb) in [
                    ("Blanc", [255, 255, 255]),
                    ("Rouge", [190, 53, 65]),
                    ("Orange", [199, 101, 28]),
                    ("Jaune", [255, 218, 66]),
                    ("Vert", [47, 150, 103]),
                    ("Bleu", [56, 117, 207]),
                    ("Violet", [148, 83, 188]),
                ] {
                    let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(11.0), Sense::hover());
                        ui.painter().rect_filled(rect, 3.0, color);
                        if ui.selectable_label(self.ink == Some(color), name).clicked() {
                            self.ink = Some(color);
                            ui.close();
                        }
                    });
                }
            });
            let mut current = self.ink.unwrap_or(default);
            if egui::color_picker::color_edit_button_srgba(
                ui,
                &mut current,
                egui::color_picker::Alpha::OnlyBlend,
            )
            .on_hover_text("Choisir la couleur et l’opacité de l’encre")
            .changed()
            {
                self.ink = Some(current);
            }
        });
    }
}
