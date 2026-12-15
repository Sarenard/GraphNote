use std::io;

use eframe::egui::{self, Button, Key, Margin, Modifiers, RichText, Theme};

use crate::{
    board::link::CanvasTarget,
    document::{CanvasId, storage::Storage},
};

use super::{
    NotesGraph, Tool,
    editor::EditorAction,
    eraser::EraserMode,
    file_loading::Destination,
    link_editor::show_choices,
    size_control::{POSITIVE_SIZE, size_control},
    theme::{Palette, chrome},
    waypoints::{self, WaypointAction, WaypointEditor},
};

pub(super) enum Navigation {
    Back,
    Open(CanvasTarget),
}

#[derive(Default)]
pub(super) struct CanvasBrowser {
    query: String,
    selected: Option<CanvasId>,
    autofocus: bool,
}

impl NotesGraph {
    pub(super) fn show_navigation(&mut self, ctx: &egui::Context, palette: Palette) {
        let available = self.controls_available();
        egui::TopBottomPanel::top("tableaux")
            .frame(chrome(palette, Margin::symmetric(16, 5)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let back = ui
                        .add_enabled(available && !self.history.is_empty(), Button::new("Retour"));
                    if back.on_hover_text("Revenir au tableau précédent").clicked()
                        || (available
                            && !self.history.is_empty()
                            && ctx.input_mut(|input| {
                                input.consume_key(Modifiers::ALT, Key::ArrowLeft)
                            }))
                    {
                        self.navigation = Some(Navigation::Back);
                    }
                    if ui
                        .add_enabled(available, Button::new("Tableaux…"))
                        .clicked()
                    {
                        self.browser = Some(CanvasBrowser {
                            query: String::new(),
                            selected: Some(self.document.active_id()),
                            autofocus: true,
                        });
                    }
                    self.show_ink_picker(ui, available, palette.ink);
                    self.show_pen_presets(ui, available);
                    if matches!(self.tool, Tool::Pen | Tool::Arrow) {
                        ui.add_enabled_ui(available, |ui| {
                            size_control(ui, &mut self.brush_width, POSITIVE_SIZE, "", " px")
                                .on_hover_text(
                                    "Épaisseur du prochain trait à l’écran · Ctrl + molette",
                                );
                        });
                    }
                    if self.tool == Tool::Eraser {
                        ui.add_enabled_ui(available, |ui| {
                            size_control(
                                ui,
                                &mut self.eraser_width,
                                POSITIVE_SIZE,
                                "Gomme ",
                                " px",
                            )
                            .on_hover_text("Diamètre de la gomme à l’écran · Ctrl + molette");
                            ui.selectable_value(
                                &mut self.eraser_mode,
                                EraserMode::Objects,
                                "Objet entier",
                            )
                            .on_hover_text("Supprimer les objets touchés par la gomme");
                            ui.selectable_value(
                                &mut self.eraser_mode,
                                EraserMode::Parts,
                                "Par zone",
                            )
                            .on_hover_text("Creuser les objets sous la gomme pour révéler le fond");
                        });
                    }
                    ui.separator();
                    let trail = self.document.ancestry();
                    let width = (ui.available_width() - 70.0) / trail.len().min(3) as f32;
                    for (index, &(id, name)) in trail.iter().enumerate() {
                        if index > 0 && index < trail.len().saturating_sub(2) {
                            if index == 1 {
                                ui.label(RichText::new(" / …").color(palette.muted));
                            }
                            continue;
                        }
                        if index > 0 {
                            ui.label(RichText::new("/").color(palette.muted));
                        }
                        let active = id == self.document.active_id();
                        let response = ui
                            .scope(|ui| {
                                ui.set_max_width(width.clamp(80.0, 210.0));
                                if active {
                                    ui.add(
                                        egui::Label::new(RichText::new(name).strong()).truncate(),
                                    )
                                } else {
                                    ui.add_enabled(available, Button::new(name).truncate())
                                }
                            })
                            .inner;
                        if response.on_hover_text(name).clicked() {
                            self.navigation = Some(Navigation::Open(CanvasTarget::local(id)));
                        }
                    }
                });
            });
    }

    pub(super) fn show_canvas_browser(&mut self, ctx: &egui::Context) {
        let Some(browser) = &mut self.browser else {
            return;
        };
        let choices = self.document.choices();
        let confirm = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let dialog = egui::Modal::new(egui::Id::new("canvas_browser")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading("Tableaux de ce fichier");
            ui.add_space(8.0);
            let result = show_choices(
                ui,
                &mut browser.query,
                &choices,
                browser.selected,
                std::mem::take(&mut browser.autofocus),
            );
            if let Some(id) = result.selected {
                browser.selected = Some(id);
            }
            ui.add_space(8.0);
            let destination = result.selected.or(result.only_match);
            let open = ui
                .add_enabled(destination.is_some(), Button::new("Ouvrir"))
                .clicked();
            if open || confirm {
                destination
            } else {
                result.opened
            }
        });
        if let Some(id) = dialog.inner {
            self.navigation = Some(Navigation::Open(CanvasTarget::local(id)));
            self.browser = None;
        } else if dialog.should_close() {
            self.browser = None;
        }
    }

    pub(super) fn show_waypoints(&mut self, ctx: &egui::Context, palette: Palette) {
        if !self.waypoints_visible {
            return;
        }

        let action = egui::SidePanel::right("waypoints")
            .default_width(228.0)
            .width_range(190.0..=340.0)
            .frame(chrome(palette, Margin::same(13)))
            .show(ctx, |ui| {
                if !self.controls_available() {
                    ui.disable();
                }
                waypoints::show_list(
                    ui,
                    &self.document.active().waypoints,
                    &self.document.active().camera,
                    palette,
                )
            })
            .inner;
        match action {
            Some(WaypointAction::Collapse) => {
                self.waypoints_visible = false;
                ctx.request_repaint();
            }
            Some(WaypointAction::Add) => {
                self.waypoint_editor = Some(WaypointEditor::new(
                    None,
                    String::new(),
                    self.document.active().camera.clone(),
                ));
            }
            Some(WaypointAction::Go(index)) => {
                self.document.active_mut().camera =
                    self.document.active().waypoints[index].camera.clone();
                self.selection.clear();
            }
            Some(WaypointAction::Rename(index)) => {
                let waypoint = &self.document.active().waypoints[index];
                self.waypoint_editor = Some(WaypointEditor::new(
                    Some(index),
                    waypoint.name.clone(),
                    waypoint.camera.clone(),
                ));
            }
            Some(WaypointAction::Remove(index)) => {
                self.edits.delete_waypoint(&mut self.document, index);
                self.storage.changed();
                ctx.request_repaint();
            }
            None => {}
        }
    }

    pub(super) fn show_waypoint_editor(&mut self, ctx: &egui::Context) {
        let Some(editor) = &mut self.waypoint_editor else {
            return;
        };
        match editor.show(ctx) {
            EditorAction::Pending => {}
            EditorAction::Cancel => self.waypoint_editor = None,
            EditorAction::Save => {
                let Some(editor) = self.waypoint_editor.take() else {
                    return;
                };
                let WaypointEditor {
                    index,
                    mut waypoint,
                    ..
                } = editor;
                waypoint.name = waypoint.name.trim().to_owned();
                if self.edits.put_waypoint(&mut self.document, index, waypoint) {
                    self.storage.changed();
                }
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn current_location(&self) -> CanvasTarget {
        CanvasTarget {
            id: self.document.active_id(),
            file: Some(self.storage.path().to_owned()),
        }
    }

    pub(super) fn navigate(&mut self, ctx: &egui::Context, action: Navigation) -> io::Result<()> {
        let previous = self.current_location();
        let (target, back) = match action {
            Navigation::Open(target) => (target, false),
            Navigation::Back => {
                let Some(target) = self.history.last() else {
                    return Ok(());
                };
                (target.clone(), true)
            }
        };
        if let Some(path) = target
            .file
            .as_deref()
            .map(Storage::canonical_path)
            .transpose()?
            && path != self.storage.path()
        {
            return self.start_file_open(
                ctx,
                path,
                Destination::Link {
                    id: target.id,
                    back,
                },
            );
        } else if target.id != previous.id {
            self.document.activate(target.id)?;
        } else {
            if back {
                self.history.pop();
            }
            return Ok(());
        }
        if back {
            self.history.pop();
        } else {
            self.history.push(previous);
        }
        self.storage.changed();
        self.refresh_canvas(ctx);
        Ok(())
    }

    pub(super) fn refresh_canvas(&mut self, ctx: &egui::Context) {
        self.paste_job = None;
        self.menu_text_paste = false;
        self.pan = None;
        self.drawing = None;
        self.eraser = None;
        self.bucket_notice = None;
        self.pen_anchor = None;
        self.selection.clear();
        self.pen_eraser_cycle.tool_selected(Tool::Select);
        self.tool = Tool::Select;
        ctx.set_theme(if self.document.dark {
            Theme::Dark
        } else {
            Theme::Light
        });
        self.update_title(ctx);
        ctx.request_repaint();
    }
}
