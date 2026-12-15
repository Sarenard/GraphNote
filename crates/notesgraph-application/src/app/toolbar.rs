use eframe::egui::{
    self, Align2, Button, Color32, CursorIcon, FontId, Key, Margin, Modifiers, PointerButton,
    RichText, Sense, Stroke, Theme, Ui, Vec2,
};

use crate::board::{
    camera::{Background, Camera},
    items::Item,
};

use super::{
    NotesGraph, Tool,
    application::ZoomDragState,
    editing::EditAction,
    eraser::EraserMode,
    files::FileAction,
    history_graph::HistoryGraph,
    settings::SettingsEditor,
    theme::{ACCENT, Palette, chrome},
};

impl NotesGraph {
    pub(super) fn choose_tool(&mut self, tool: Tool) {
        self.pen_eraser_cycle.tool_selected(tool);
        if self.tool != tool {
            self.selection.clear();
            self.bucket_notice = None;
            self.tool = tool;
        }
    }

    pub(super) fn show_toolbar(
        &mut self,
        ctx: &egui::Context,
        palette: Palette,
    ) -> (Option<FileAction>, Option<EditAction>) {
        let _timing = notesgraph_profiling::time_scope!("toolbar frame");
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
                .find(|action| {
                    action
                        .shortcut()
                        .is_some_and(|shortcut| input.consume_shortcut(&shortcut))
                });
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
                        {
                            self.choose_tool(tool);
                        }
                    }
                    ui.add_enabled(
                        available,
                        egui::Checkbox::new(&mut self.new_notes_without_box, "Texte sans boîte"),
                    )
                    .on_hover_text("Insérer les nouvelles notes en texte vectoriel directement sur le tableau.");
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
                                FileAction::ImportJourneyMap,
                                FileAction::Timelapse,
                            ] {
                                let mut button = Button::new(choice.label());
                                if let Some(shortcut) = choice.shortcut() {
                                    button = button.shortcut_text(ctx.format_shortcut(&shortcut));
                                }
                                if ui
                                    .add_enabled(available, button)
                                    .clicked()
                                {
                                    file_action = Some(choice);
                                    ui.close();
                                }
                            }
                        });
                        ui.menu_button("Édition", |ui| {
                            if ui.add_enabled(available, Button::new("Paramètres…")).clicked() {
                                self.settings = Some(SettingsEditor::new(self.preferences));
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(available, Button::new("Arbre de l’historique…"))
                                .clicked()
                            {
                                self.history_graph = Some(HistoryGraph::new(&self.edits));
                                ui.close();
                            }
                            if ui.add_enabled(
                                available,
                                Button::new("Liste de l’historique").selected(self.history_panel.open),
                            ).clicked() {
                                self.history_panel.open = !self.history_panel.open;
                                ui.close();
                            }
                            ui.separator();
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
                        ui.menu_button("Advanced", |ui| {
                            let board = self.document.active_mut();
                            let mut locked = board.locked_dot_level.is_some();
                            if ui
                                .add_enabled(available, egui::Checkbox::new(&mut locked, "Lock dots"))
                                .on_hover_text("Figer le niveau actuel de la grille de points pendant le zoom.")
                                .changed()
                            {
                                board.locked_dot_level = locked.then(|| board.camera.dot_level(None));
                                self.storage.changed();
                                ui.close();
                            }
                            if ui
                                .add_enabled(available, egui::Checkbox::new(&mut board.snap_to_dot_grid, "snap to dot grid"))
                                .on_hover_text("Accrocher le stylo aux points de la grille.")
                                .changed()
                            {
                                self.storage.changed();
                                ui.close();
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
                        _ if self.inline_note.is_some() => {
                            "Entrée pour valider · Maj + Entrée pour aller à la ligne · Échap pour annuler".into()
                        }
                        1.. if self.selection.is_transform_mode() => {
                            "Cercle pour tourner (Maj pour cranter) · Carré pour redimensionner".into()
                        }
                        0 if matches!(
                            self.ocr_workflow,
                            super::application::OcrWorkflow::Recognizing { .. }
                        ) => "Reconnaissance du texte…".to_owned(),
                        0 if self.tool == Tool::Bucket => {
                            self.bucket_notice.unwrap_or(self.tool.hint()).to_owned()
                        }
                        0 if self.tool == Tool::Eraser && self.eraser_mode == EraserMode::Parts => {
                            "Glissez pour effacer une partie des objets".into()
                        }
                        0 => self.tool.hint().to_owned(),
                        1 if self.selection.indices().next().is_some_and(|index| {
                            matches!(self.document.active().items()[index].content(), Item::Note(_))
                        }) => "Glissez une poignée pour redimensionner · Suppr pour effacer".into(),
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
                    } else if self.storage.is_saving() {
                        ui.label(RichText::new("Enregistrement…").color(palette.muted));
                    }
                    if let Some(index) = self.selected_image()
                        && ui
                            .add_enabled(available, Button::new("Modifier l’image…"))
                            .clicked()
                    {
                        self.open_image_editor(index);
                    }
                    ui.label(RichText::new(self.frame_stats.label()).monospace().color(palette.muted))
                        .on_hover_text("Images affichées par seconde et temps CPU de la dernière image, rendu compris.");
                    let hint = if self.inline_note.is_some() {
                        hint
                    } else {
                        format!("{hint}  ·  Espace + glisser  ·  Molette")
                    };
                    ui.add(egui::Label::new(RichText::new(hint).color(palette.muted)).truncate());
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
                    if !self.waypoints_visible
                        && ui
                            .add_enabled(
                                self.controls_available(),
                                Button::new("‹").min_size(Vec2::new(40.0, 24.0)),
                            )
                            .on_hover_text("Déplier les repères")
                            .clicked()
                    {
                        self.waypoints_visible = true;
                        ctx.request_repaint();
                    }
                    ui.add_space(6.0);
                    ui.add_enabled_ui(
                        self.controls_available() || self.zoom_drag.is_dragging(),
                        |ui| self.show_zoom_drag(ui, palette),
                    );
                });
            });
    }

    fn show_zoom_drag(&mut self, ui: &mut Ui, palette: Palette) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::drag());
        let response = response
            .on_hover_cursor(CursorIcon::ResizeVertical)
            .on_hover_text("Glissez vers le haut pour zoomer, vers le bas pour dézoomer");
        let (origin, position, motion, down, focused) = ui.input(|input| {
            (
                input.pointer.press_origin(),
                input.pointer.interact_pos(),
                input.pointer.motion(),
                input.pointer.primary_down(),
                input.focused,
            )
        });
        if focused && response.drag_started_by(PointerButton::Primary) {
            self.zoom_drag = origin.map_or(ZoomDragState::Idle, |point| ZoomDragState::Dragging {
                last_y: point.y,
            });
        }
        if let ZoomDragState::Dragging { last_y: previous } = self.zoom_drag {
            if focused {
                let delta = motion.map_or_else(
                    || position.map_or(0.0, |position| position.y - previous),
                    |motion| motion.y,
                );
                let doublings = (-delta / 100.0).clamp(-20.0, 20.0);
                if doublings != 0.0 {
                    self.zoom_at_center(doublings.exp2());
                }
                self.zoom_drag = ZoomDragState::Dragging {
                    last_y: position.map_or(previous, |position| position.y),
                };
            }
            if !down || !focused {
                self.zoom_drag = ZoomDragState::Idle;
            } else {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            }
        }
        if rect.height() >= 24.0 {
            let color = if response.hovered() || self.zoom_drag.is_dragging() {
                palette.ink
            } else {
                palette.muted
            };
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "↕",
                FontId::proportional(22.0),
                color,
            );
        }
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
                    let rgba = [rgb[0], rgb[1], rgb[2], 255];
                    let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(11.0), Sense::hover());
                        ui.painter().rect_filled(rect, 3.0, color);
                        if ui.selectable_label(self.ink == Some(rgba), name).clicked() {
                            self.ink = Some(rgba);
                            ui.close();
                        }
                    });
                }
            });
            let previous = self.ink.unwrap_or_else(|| default.to_srgba_unmultiplied());
            let mut current = previous;
            if ui
                .color_edit_button_srgba_unmultiplied(&mut current)
                .on_hover_text("Choisir la couleur et l’opacité de l’encre")
                .changed()
            {
                if current[3] == 0 {
                    current[..3].copy_from_slice(&previous[..3]);
                }
                self.ink = Some(current);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        board::coordinates::Coordinate,
        document::{Document, storage::Storage},
    };
    use egui::{Event, Pos2, RawInput, Rect, pos2};

    #[test]
    fn dragging_the_right_rail_zooms_around_the_canvas_center() {
        let directory = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
        let ctx = egui::Context::default();
        let mut app = NotesGraph::new(&ctx, storage, document);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::splat(600.0));
        app.viewport = Rect::from_min_max(pos2(0.0, 100.0), pos2(540.0, 560.0));
        let press = pos2(580.0, 300.0);
        let fly = pos2(470.0, 200.0);
        let release = pos2(470.0, 250.0);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut frame = |events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| app.show_zoom_controls(ctx, Palette::new(false)),
            );
        };
        frame(vec![]);
        frame(vec![Event::PointerMoved(press), button(press, true)]);
        frame(vec![Event::PointerMoved(fly)]);
        frame(vec![Event::PointerMoved(release), button(release, false)]);
        let camera = &app.document.active().camera;
        assert!(
            (camera.zoom.screen_length(&Coordinate::from_float(1.0)) - 2.0_f32.sqrt()).abs()
                < 0.001
        );
        assert!(camera.center == Camera::default().center);
        assert!(!app.zoom_drag.is_dragging());
    }
}
