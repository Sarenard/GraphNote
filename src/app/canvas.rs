use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, FontId, Key, Painter, PointerButton, Rect, Sense,
    Stroke, Ui, Vec2,
};

use crate::{
    board::{
        camera::{Background, Camera, Zoom},
        coordinates::WorldPoint,
        items::{Drawing, DrawingPath, Item, NoteKind},
    },
    document::{PaintMode, storage::Storage},
};

use super::{
    NotesGraph, Tool,
    application::{OcrWorkflow, PointerGesture},
    editor::NoteEditor,
    link_editor::LinkEditor,
    navigation::Navigation,
    ocr::{Ocr, PollState},
    selection::{SelectionEdit, SelectionView, hit_test},
    size_control::scale_size,
    theme::{ACCENT, Palette},
};

pub(super) struct DrawingGesture {
    drawing: Drawing,
    straight: bool,
    dismisses_menu: bool,
}

impl DrawingGesture {
    fn extend(&mut self, point: WorldPoint, zoom: Zoom) {
        let point = if self.straight {
            let start = match self.drawing.path_mut() {
                DrawingPath::Freehand(points) => {
                    points.truncate(1);
                    &points[0]
                }
                DrawingPath::Arrow { start, .. } => start,
            };
            snap_to_axis(start, point, zoom)
        } else {
            point
        };
        self.drawing.extend(point, zoom);
    }
}

fn snap_to_axis(start: &WorldPoint, mut end: WorldPoint, zoom: Zoom) -> WorldPoint {
    let delta = zoom.screen_delta(&end.difference(start)).abs();
    let slope = 8.0_f32.to_radians().tan();
    if delta.y <= delta.x * slope {
        end.y = start.y.clone();
    } else if delta.x <= delta.y * slope {
        end.x = start.x.clone();
    }
    end
}

pub(super) fn paint_canvas_background(
    painter: &Painter,
    camera: &Camera,
    viewport: Rect,
    background: Background,
    locked_dot_level: Option<i32>,
    palette: Palette,
) -> Palette {
    if background.is_grid() {
        camera.paint_grid(
            painter,
            viewport,
            palette.canvas,
            palette.dots,
            locked_dot_level,
        );
        palette
    } else {
        let dark = background == Background::Black;
        painter.rect_filled(
            viewport,
            0.0,
            if dark { Color32::BLACK } else { Color32::WHITE },
        );
        Palette::new(dark)
    }
}

impl NotesGraph {
    pub(super) fn show_readonly_canvas(&mut self, ui: &mut Ui, palette: Palette) {
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::hover());
        self.viewport = response.rect;
        let camera = self.document.active().camera.clone();
        let board = self.document.active();
        let palette = paint_canvas_background(
            &painter,
            &camera,
            self.viewport,
            board.background,
            board.locked_dot_level,
            palette,
        );
        self.document.active_mut().paint_items(
            &painter,
            &camera,
            self.viewport,
            palette,
            PaintMode::Batched,
            None,
        );
    }

    pub(super) fn show_canvas(&mut self, ui: &mut Ui, palette: Palette, menu_was_open: bool) {
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        self.viewport = response.rect;
        self.start_inline_note(ui, &response, menu_was_open);
        let modal_open =
            self.modal_open() || self.zoom_drag.is_dragging() || self.inline_note.is_some();
        let navigating = !modal_open
            && !self.pointer_gesture.is_drawing()
            && !self.pointer_gesture.is_erasing()
            && self.ocr_workflow.is_idle()
            && !self.selection.is_dragging()
            && self.handle_navigation(ui, &response);
        if !navigating && !modal_open && matches!(self.tool, Tool::Pen | Tool::Arrow) {
            self.handle_drawing(ui, &response, menu_was_open);
        }
        let camera = self.document.active().camera.clone();
        let selecting = !navigating && !modal_open && self.tool == Tool::Select;
        let selection_count = self.selection.len();
        if selecting
            && let Some(edit) =
                self.selection
                    .edit(ui, &camera, self.viewport, self.document.active_mut())
        {
            match edit {
                SelectionEdit::Move(origins) => self.edits.moved(&self.document, origins),
                SelectionEdit::Transform(originals) => {
                    self.edits.transformed(&self.document, originals);
                }
                SelectionEdit::Resize(originals) => {
                    self.edits.resized(&self.document, originals);
                }
                SelectionEdit::Delete(indices) => {
                    self.edits.delete_items(&mut self.document, indices)
                }
            }
            self.storage.changed();
        }
        let board = self.document.active();
        let palette = paint_canvas_background(
            &painter,
            &camera,
            self.viewport,
            board.background,
            board.locked_dot_level,
            palette,
        );

        let mode = match self.tool {
            Tool::Select if self.selection.is_dragging() => PaintMode::Interactive,
            Tool::Pen | Tool::Arrow | Tool::Ocr => PaintMode::Display,
            _ => PaintMode::Batched,
        };
        let geometry = self.document.active_mut().paint_items(
            &painter,
            &camera,
            self.viewport,
            palette,
            mode,
            match &self.pointer_gesture {
                PointerGesture::Erasing(eraser) => Some(eraser.preview()),
                _ => None,
            },
        );
        if let PointerGesture::Drawing(gesture) = &self.pointer_gesture
            && !gesture.dismisses_menu
        {
            gesture
                .drawing
                .paint(&painter, &camera, self.viewport, palette.ink);
        }
        if selecting {
            self.selection.update(
                ui,
                &response,
                self.document.active_mut(),
                &geometry,
                &camera,
            );
        }
        if !modal_open
            && self.tool == Tool::Select
            && !self.selection.is_dragging()
            && self.show_selection_menu(ui, &response, &geometry, &camera)
        {
            // The painted geometry still uses the previous item indices.
            return;
        }
        let selection_view = SelectionView {
            items: self.document.active().items(),
            geometry: &geometry,
            camera: &camera,
            viewport: self.viewport,
        };
        if self.selection.len() != selection_count {
            ui.ctx().request_repaint();
        }
        self.selection.paint(&painter, &selection_view);

        if self.document.active().background.is_grid()
            && self.document.active().items().is_empty()
            && !self.pointer_gesture.is_drawing()
            && self.inline_note.is_none()
        {
            let middle = self.viewport.center();
            painter.text(
                middle - Vec2::new(0.0, 15.0),
                Align2::CENTER_CENTER,
                "Votre tableau est vide",
                FontId::proportional(25.0),
                palette.ink,
            );
            painter.text(
                middle + Vec2::new(0.0, 19.0),
                Align2::CENTER_CENTER,
                "Tapez pour écrire ou choisissez un outil.",
                FontId::proportional(15.0),
                palette.muted,
            );
        }

        if self.inline_note.is_some() {
            self.show_inline_note(ui, &camera, palette);
            return;
        }
        if navigating || modal_open {
            return;
        }
        if self.tool == Tool::Eraser {
            self.handle_eraser(ui, &response, &painter, &camera, &geometry);
            return;
        }
        if self.tool == Tool::Bucket {
            self.handle_bucket(ui, &response, &camera, &geometry, palette);
            return;
        }
        if self.tool == Tool::Ocr {
            self.show_ocr_area(ui, &response, &painter, &camera);
            return;
        }
        let kind = self.tool.note_kind();
        if kind.is_some() || self.tool == Tool::Link {
            response.clone().on_hover_cursor(CursorIcon::Crosshair);
        }
        if self.tool == Tool::Select
            && let Some(position) = response.hover_pos()
            && hit_test(&geometry, position).is_some_and(|index| {
                matches!(
                    self.document.active().items()[index].content(),
                    Item::Link(_)
                )
            })
        {
            response
                .clone()
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Double-cliquez pour ouvrir le tableau");
        }

        let use_tool = (kind.is_some() || self.tool == Tool::Link) && response.clicked();
        let select_double = self.tool == Tool::Select && response.double_clicked();
        if (use_tool || select_double)
            && let Some(position) = response.interact_pointer_pos()
        {
            let hit = hit_test(&geometry, position);
            let world = camera.to_world(position, self.viewport);
            match hit.map(|index| (index, self.document.active().items()[index].content())) {
                Some((index, Item::Link(link))) if self.tool == Tool::Link => {
                    let mut editor = LinkEditor::edit(index, link);
                    if let Some(path) = &link.target.file {
                        match Storage::read_file(path) {
                            Ok(document) => {
                                editor.use_external(path.clone(), &document, Some(link.target.id))
                            }
                            Err(error) => editor.error = Some(error.to_string()),
                        }
                    }
                    self.link_editor = Some(editor);
                }
                Some((_, Item::Link(link))) if select_double => {
                    self.navigation = Some(Navigation::Open(link.target.clone()));
                }
                Some((index, Item::Note(note))) if self.tool != Tool::Link => {
                    self.editor = Some(NoteEditor::edit(index, note));
                }
                Some((index, Item::Image(_))) if select_double => self.open_image_editor(index),
                _ if self.tool == Tool::Link => {
                    self.link_editor = Some(LinkEditor::new(world, camera.zoom))
                }
                _ => {
                    if let Some(kind) = kind {
                        let mut editor = NoteEditor::new(None, world, String::new(), kind);
                        editor.style = self.insertion_note_style();
                        editor.scale = camera.zoom;
                        self.editor = Some(editor);
                    }
                }
            }
        }
    }

    pub(super) fn zoom_at_center(&mut self, factor: f32) {
        if self.viewport.is_positive() {
            self.document.active_mut().camera.zoom_at(
                factor,
                self.viewport.center(),
                self.viewport,
            );
        }
    }

    fn handle_drawing(&mut self, ui: &Ui, response: &egui::Response, menu_was_open: bool) {
        response.clone().on_hover_cursor(CursorIcon::Crosshair);
        let board = self.document.active();
        let camera = board.camera.clone();
        let snap_level = (self.tool == Tool::Pen && board.snap_to_dot_grid)
            .then(|| camera.dot_level(board.locked_dot_level));
        let snap = |point: WorldPoint| match snap_level {
            Some(level) => point.snapped_to_grid(level),
            None => point,
        };
        let viewport = self.viewport;
        let draw_point = |position| snap(camera.to_world(position, viewport));
        let mut close_menu = false;
        ui.input(|input| {
            if !input.focused || input.key_pressed(Key::Escape) {
                if self.pointer_gesture.is_drawing() {
                    self.pointer_gesture = PointerGesture::Idle;
                }
                self.pen_anchor = None;
                return;
            }

            for event in &input.events {
                match *event {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers,
                    } if response.contains_pointer() && self.viewport.contains(pos) => {
                        let point = draw_point(pos);
                        self.pointer_gesture = PointerGesture::Drawing(DrawingGesture {
                            straight: modifiers.shift,
                            dismisses_menu: menu_was_open,
                            drawing: Drawing::new(
                                if self.tool == Tool::Arrow {
                                    DrawingPath::Arrow {
                                        start: point.clone(),
                                        end: point,
                                    }
                                } else {
                                    DrawingPath::Freehand(vec![point])
                                },
                                self.ink_color(),
                            ),
                        });
                        if let PointerGesture::Drawing(gesture) = &mut self.pointer_gesture {
                            gesture
                                .drawing
                                .set_width(camera.zoom.world_length(self.brush_width));
                        }
                    }
                    Event::PointerMoved(pos) => {
                        if let PointerGesture::Drawing(drawing) = &mut self.pointer_gesture {
                            drawing.extend(draw_point(pos), camera.zoom);
                        }
                    }
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        ..
                    } => {
                        let PointerGesture::Drawing(mut gesture) =
                            std::mem::replace(&mut self.pointer_gesture, PointerGesture::Idle)
                        else {
                            continue;
                        };
                        {
                            if gesture.dismisses_menu && input.pointer.primary_clicked() {
                                continue;
                            }
                            close_menu |= gesture.dismisses_menu;
                            gesture.extend(draw_point(pos), camera.zoom);
                            if let DrawingPath::Freehand(points) = gesture.drawing.path_mut() {
                                let end = points.last().expect("point de départ du stylo").clone();
                                if gesture.straight
                                    && points.len() == 1
                                    && (snap_level.is_none() || input.pointer.primary_clicked())
                                    && let Some(anchor) = self.pen_anchor.take().map(snap)
                                    && anchor != end
                                {
                                    points.insert(0, anchor);
                                }
                                self.pen_anchor = Some(end);
                            }
                            if gesture.drawing.is_visible(camera.zoom) {
                                self.edits.put_item(
                                    &mut self.document,
                                    None,
                                    Item::Drawing(gesture.drawing),
                                );
                                self.storage.changed();
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let PointerGesture::Drawing(gesture) = &mut self.pointer_gesture
                && gesture.dismisses_menu
                && input.pointer.is_decidedly_dragging()
            {
                gesture.dismisses_menu = false;
                close_menu = true;
            }
        });
        if close_menu {
            egui::Popup::close_all(ui.ctx());
        }
    }

    fn handle_navigation(&mut self, ui: &Ui, response: &egui::Response) -> bool {
        let space = ui.input(|input| input.key_down(Key::Space));

        let was_panning = self.pointer_gesture.is_panning();
        let brush_changed = ui.input(|input| {
            let pointer = &input.pointer;
            if self.pointer_gesture.is_panning() {
                let mut ended = false;
                if let PointerGesture::Pan {
                    button,
                    last_position,
                } = &mut self.pointer_gesture
                {
                    if let Some(position) = pointer.interact_pos() {
                        self.document
                            .active_mut()
                            .camera
                            .pan(position - *last_position);
                        *last_position = position;
                    }
                    ended = !pointer.button_down(*button) || !input.focused;
                }
                if ended {
                    self.pointer_gesture = PointerGesture::Idle;
                }
            } else if response.contains_pointer()
                && let Some(position) = pointer.interact_pos()
                && let Some(button) = [
                    PointerButton::Middle,
                    PointerButton::Secondary,
                    PointerButton::Primary,
                ]
                .into_iter()
                .find(|&button| {
                    pointer.button_pressed(button) && (button != PointerButton::Primary || space)
                })
            {
                self.pointer_gesture = PointerGesture::Pan {
                    button,
                    last_position: position,
                };
            }

            if self.pointer_gesture.is_idle()
                && response.hovered()
                && let Some(position) = pointer.hover_pos()
            {
                if input.modifiers.ctrl && input.raw_scroll_delta.y != 0.0 {
                    let width = match self.tool {
                        Tool::Pen | Tool::Arrow => Some(&mut self.brush_width),
                        Tool::Eraser => Some(&mut self.eraser_width),
                        _ => None,
                    };
                    if let Some(width) = width {
                        *width = scale_size(*width, f64::from(input.raw_scroll_delta.y) * 0.002);
                        return true;
                    }
                }
                let pinch: f32 = input
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        Event::Zoom(factor) => Some(*factor),
                        _ => None,
                    })
                    .product();
                let factor = pinch * (input.raw_scroll_delta.y * 0.002).exp();
                if factor != 1.0 {
                    self.document
                        .active_mut()
                        .camera
                        .zoom_at(factor, position, response.rect);
                }
            }
            false
        });

        if brush_changed {
            ui.ctx().request_repaint();
        }
        if self.pointer_gesture.is_panning() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if space {
            response.clone().on_hover_cursor(CursorIcon::Grab);
        }
        was_panning || self.pointer_gesture.is_panning() || space
    }

    fn show_ocr_area(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        painter: &egui::Painter,
        camera: &Camera,
    ) {
        response.clone().on_hover_cursor(CursorIcon::Crosshair);
        let area = ui.input(|input| {
            if !input.focused || input.key_pressed(Key::Escape) {
                self.ocr_workflow = OcrWorkflow::Idle;
                return None;
            }
            if input.pointer.primary_pressed() && response.contains_pointer() {
                self.ocr_workflow = input
                    .pointer
                    .press_origin()
                    .map_or(OcrWorkflow::Idle, |start| OcrWorkflow::Selecting { start });
            }
            if let OcrWorkflow::Selecting { start } = self.ocr_workflow
                && let Some(end) = input.pointer.interact_pos()
            {
                let area = Rect::from_two_pos(start, end).intersect(response.rect);
                let released = input.pointer.primary_released();
                let recognized = released && area.width() >= 5.0 && area.height() >= 5.0;
                if released {
                    if recognized {
                        let at =
                            camera.to_world(area.right_top() + Vec2::new(12.0, 0.0), response.rect);
                        self.ocr_workflow = OcrWorkflow::Recognizing {
                            job: Ocr::start(ui.ctx(), area),
                            position: at,
                            scale: camera.zoom,
                        };
                    } else {
                        self.ocr_workflow = OcrWorkflow::Idle;
                    }
                }
                return Some((area, released));
            } else if !input.pointer.primary_down() {
                self.ocr_workflow = OcrWorkflow::Idle;
            }
            None
        });
        if let Some((area, released)) = area {
            if !released {
                painter.rect_stroke(
                    area,
                    1.0,
                    Stroke::new(1.0_f32, ACCENT),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }

    pub(super) fn poll_ocr(&mut self, ctx: &egui::Context) {
        let OcrWorkflow::Recognizing {
            job,
            position,
            scale,
        } = &mut self.ocr_workflow
        else {
            return;
        };
        if let PollState::Complete(result) = job.poll(ctx) {
            match result {
                Ok(text) => {
                    let mut editor = NoteEditor::new(None, position.clone(), text, NoteKind::Text);
                    editor.scale = *scale;
                    editor.style = self.insertion_note_style();
                    self.editor = Some(editor);
                }
                Err(error) => self.file_error = Some(error),
            }
            self.ocr_workflow = OcrWorkflow::Idle;
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    #[test]
    fn straight_lines_snap_within_eight_degrees_of_an_axis() {
        let start = WorldPoint::from_units(20.0, 30.0);
        let zoom = Zoom::default();
        for (x, y, expected_x, expected_y) in [
            (120.0, 42.0, 120.0, 30.0),
            (10.0, -70.0, 20.0, -70.0),
            (-80.0, 50.0, -80.0, 50.0),
        ] {
            assert_eq!(
                snap_to_axis(&start, WorldPoint::from_units(x, y), zoom),
                WorldPoint::from_units(expected_x, expected_y)
            );
        }
    }

    #[test]
    fn pen_snaps_samples_and_straight_line_endpoints_to_the_locked_grid() {
        let directory = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
        let ctx = egui::Context::default();
        let mut app = NotesGraph::new(&ctx, storage, document);
        app.tool = Tool::Pen;
        let board = app.document.active_mut();
        board.snap_to_dot_grid = true;
        board.locked_dot_level = Some(board.camera.dot_level(None));
        let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(500.0));
        board.camera.zoom_at(2.0, screen.center(), screen);
        let run = |app: &mut NotesGraph, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.show_canvas(ui, Palette::new(false), false);
                    });
                },
            );
        };
        run(&mut app, vec![]);
        let position = |x, y| {
            app.document
                .active()
                .camera
                .to_screen(&WorldPoint::from_units(x, y), app.viewport)
        };
        let stroke = |start, middle, end, modifiers| {
            let button = |pos, pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            };
            [
                vec![Event::PointerMoved(start), button(start, true)],
                vec![Event::PointerMoved(middle)],
                vec![button(end, false)],
            ]
        };
        let freehand = stroke(
            position(-26.0, -13.0),
            position(-1.0, 34.0),
            position(35.0, -25.0),
            egui::Modifiers::NONE,
        );
        let straight = stroke(
            position(7.0, 29.0),
            position(37.0, 90.0),
            position(70.0, 33.0),
            egui::Modifiers::SHIFT,
        );
        for events in freehand.into_iter().chain(straight) {
            run(&mut app, events);
        }
        let paths = app
            .document
            .active()
            .items()
            .iter()
            .map(|item| {
                let Item::Drawing(drawing) = item else {
                    panic!("trait de stylo attendu")
                };
                let DrawingPath::Freehand(points) = drawing.path() else {
                    panic!("trait libre attendu")
                };
                points.as_slice()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            paths,
            [
                &[
                    WorldPoint::from_units(-32.0, 0.0),
                    WorldPoint::from_units(0.0, 32.0),
                    WorldPoint::from_units(32.0, -32.0)
                ][..],
                &[
                    WorldPoint::from_units(0.0, 32.0),
                    WorldPoint::from_units(64.0, 32.0)
                ][..],
            ]
        );
    }

    #[test]
    fn clicking_outside_a_menu_dismisses_it_and_dragging_still_draws() {
        let directory = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
        let ctx = egui::Context::default();
        let mut app = NotesGraph::new(&ctx, storage, document);
        app.tool = Tool::Pen;
        let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(500.0));
        let mut menu = egui::Pos2::ZERO;
        let mut frame = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let menu_was_open = egui::Popup::is_any_open(ctx);
                    egui::TopBottomPanel::top("menu").show(ctx, |ui| {
                        menu = ui
                            .menu_button("Encre", |ui| ui.label("Options"))
                            .response
                            .rect
                            .center();
                    });
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.show_canvas(ui, Palette::new(false), menu_was_open);
                    });
                },
            );
            (menu, app.document.active().items().len())
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let menu = frame(vec![]).0;
        let click = |point| {
            vec![
                Event::PointerMoved(point),
                button(point, true),
                button(point, false),
            ]
        };
        frame(click(menu));
        assert!(egui::Popup::is_any_open(&ctx));
        assert_eq!(frame(click(screen.center())).1, 0);
        assert!(!egui::Popup::is_any_open(&ctx));
        assert_eq!(frame(click(screen.center())).1, 1);

        frame(click(menu));
        let start = screen.center();
        let end = start + Vec2::new(60.0, 0.0);
        frame(vec![Event::PointerMoved(start), button(start, true)]);
        frame(vec![Event::PointerMoved(end)]);
        assert_eq!(frame(vec![button(end, false)]).1, 2);
        assert!(!egui::Popup::is_any_open(&ctx));
    }

    #[test]
    fn control_scroll_changes_the_pen_width_without_locking_egui_or_zooming() {
        let directory = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
        let ctx = egui::Context::default();
        let mut app = NotesGraph::new(&ctx, storage, document);
        app.tool = Tool::Pen;
        let width = app.brush_width;
        let modifiers = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let screen = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(400.0));
        let mut canvas = |ctx: &egui::Context| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = ui.allocate_response(ui.available_size(), Sense::click_and_drag());
                app.handle_navigation(ui, &response);
            });
        };
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            &mut canvas,
        );
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                modifiers,
                events: vec![
                    Event::PointerMoved(screen.center()),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, 70.0),
                        modifiers,
                    },
                ],
                ..Default::default()
            },
            &mut canvas,
        );
        assert!(app.brush_width > width);
        assert!(app.document.active().camera.zoom.is_default());
    }
}
