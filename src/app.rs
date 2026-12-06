use std::{io, path::PathBuf};

use eframe::egui::{
    self, Align2, Button, Color32, CursorIcon, Event, FontId, Frame, Key, Margin, Modifiers,
    PointerButton, Pos2, Rect, RichText, Sense, Stroke, Theme, Ui, Vec2,
};

use crate::{
    canvas::Camera,
    editor::{EditorAction, NoteEditor},
    items::{ACCENT, Drawing, Item, NoteKind, TextNote},
    selection::{Selection, hit_test},
    storage::{Board, EXTENSION, Storage},
    waypoints::{self, WaypointAction, WaypointEditor},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Text,
    Latex,
    Pen,
    Arrow,
}

impl Tool {
    fn hint(self) -> &'static str {
        match self {
            Self::Select => "Glissez pour sélectionner ou déplacer",
            Self::Latex => "Cliquez sur le tableau pour ajouter une formule",
            Self::Arrow => "Glissez du départ vers la pointe de la flèche",
            Self::Pen => "Glissez pour dessiner à main levée",
            Self::Text => "Cliquez sur le tableau pour écrire",
        }
    }

    fn note_kind(self) -> Option<NoteKind> {
        match self {
            Self::Select | Self::Pen | Self::Arrow => None,
            Self::Text => Some(NoteKind::Text),
            Self::Latex => Some(NoteKind::Latex),
        }
    }
}

#[derive(Clone, Copy)]
enum FileAction {
    New,
    Open,
    Save,
    SaveAs,
}

impl FileAction {
    fn label(self) -> &'static str {
        match self {
            Self::New => "Nouveau…",
            Self::Open => "Ouvrir…",
            Self::Save => "Enregistrer",
            Self::SaveAs => "Enregistrer sous…",
        }
    }

    fn shortcut(self) -> egui::KeyboardShortcut {
        let command = Modifiers::COMMAND;
        match self {
            Self::New => egui::KeyboardShortcut::new(command, Key::N),
            Self::Open => egui::KeyboardShortcut::new(command, Key::O),
            Self::Save => egui::KeyboardShortcut::new(command, Key::S),
            Self::SaveAs => egui::KeyboardShortcut::new(command | Modifiers::SHIFT, Key::S),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub canvas: Color32,
    pub chrome: Color32,
    pub border: Color32,
    pub dots: Color32,
    pub ink: Color32,
    pub muted: Color32,
}

impl Palette {
    fn new(dark: bool) -> Self {
        let rgb = Color32::from_rgb;
        if dark {
            Self {
                canvas: rgb(23, 25, 30),
                chrome: rgb(31, 34, 41),
                border: rgb(55, 62, 70),
                dots: rgb(63, 70, 79),
                ink: rgb(238, 241, 238),
                muted: rgb(165, 176, 182),
            }
        } else {
            Self {
                canvas: rgb(251, 250, 246),
                chrome: rgb(242, 241, 235),
                border: rgb(214, 218, 210),
                dots: rgb(201, 208, 198),
                ink: rgb(33, 43, 41),
                muted: rgb(93, 105, 99),
            }
        }
    }
}

pub struct NotesGraph {
    board: Board,
    storage: Storage,
    pan: Option<(PointerButton, Pos2)>,
    viewport: Rect,
    drawing: Option<Drawing>,
    selection: Selection,
    tool: Tool,
    editor: Option<NoteEditor>,
    waypoints_visible: bool,
    waypoint_editor: Option<WaypointEditor>,
    file_error: Option<String>,
    close_warning: bool,
    discard_changes: bool,
}

impl NotesGraph {
    pub fn new(cc: &eframe::CreationContext<'_>, storage: Storage, board: Board) -> Self {
        cc.egui_ctx.set_theme(if board.dark {
            Theme::Dark
        } else {
            Theme::Light
        });
        let app = Self {
            board,
            storage,
            pan: None,
            viewport: Rect::NOTHING,
            drawing: None,
            selection: Selection::default(),
            tool: Tool::Select,
            editor: None,
            waypoints_visible: true,
            waypoint_editor: None,
            file_error: None,
            close_warning: false,
            discard_changes: false,
        };
        app.update_title(&cc.egui_ctx);
        app
    }
}

impl eframe::App for NotesGraph {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let (camera, dark) = (self.board.camera, self.board.dark);
        let palette = Palette::new(dark);
        let file_action = self.show_toolbar(ctx, palette);
        self.show_status(ctx, palette);
        self.show_waypoints(ctx, palette);
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ctx, |ui| self.show_canvas(ui, palette));
        self.show_editor(ctx, palette);
        self.show_waypoint_editor(ctx);
        if self.board.camera != camera || self.board.dark != dark {
            self.storage.changed();
        }
        if let Some(action) = file_action {
            if let Err(error) = self.handle_file_action(ctx, frame, action) {
                self.file_error = Some(error.to_string());
            }
            ctx.request_repaint();
        }
        self.storage.autosave(ctx, &self.board);
        self.show_file_error(ctx);
        self.handle_close(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if !self.discard_changes
            && !self.storage.flush(&self.board)
            && let Some(error) = &self.storage.error
        {
            eprintln!("{error}");
        }
    }
}

impl NotesGraph {
    fn show_toolbar(&mut self, ctx: &egui::Context, palette: Palette) -> Option<FileAction> {
        let mut action = None;
        let actions = [
            FileAction::New,
            FileAction::Open,
            FileAction::SaveAs,
            FileAction::Save,
        ];
        if !self.modal_open()
            && !self.selection.is_dragging()
            && self.drawing.is_none()
            && self.pan.is_none()
        {
            action = ctx.input_mut(|input| {
                actions
                    .into_iter()
                    .find(|action| input.consume_shortcut(&action.shortcut()))
            });
        }
        egui::TopBottomPanel::top("toolbar")
            .frame(chrome(palette, Margin::symmetric(16, 10)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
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
                        (Tool::Arrow, "Flèche"),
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

                        if ui.add(button).on_hover_text(tool.hint()).clicked() && !selected {
                            self.selection.clear();
                            self.tool = tool;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if self.board.dark {
                            "Mode clair"
                        } else {
                            "Mode sombre"
                        };
                        if ui.button(label).clicked() {
                            self.board.dark = !self.board.dark;
                            ctx.set_theme(if self.board.dark {
                                Theme::Dark
                            } else {
                                Theme::Light
                            });
                            ctx.request_repaint();
                        }
                        if ui
                            .selectable_label(self.waypoints_visible, "Repères")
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
                                    .add(Button::new(choice.label()).shortcut_text(shortcut))
                                    .clicked()
                                {
                                    action = Some(choice);
                                    ui.close();
                                }
                            }
                        });
                    });
                });
            });
        action
    }

    fn show_status(&mut self, ctx: &egui::Context, palette: Palette) {
        egui::TopBottomPanel::bottom("status")
            .frame(chrome(palette, Margin::symmetric(16, 6)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let hint = match self.selection.len() {
                        0 => self.tool.hint().to_owned(),
                        1 => "1 objet sélectionné  ·  Suppr pour effacer".to_owned(),
                        count => format!("{count} objets sélectionnés  ·  Suppr pour effacer"),
                    };
                    ui.label(
                        RichText::new(format!("{hint}  ·  Espace + glisser  ·  Molette"))
                            .color(palette.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("Origine")
                            .on_hover_text("Recentrer le tableau et rétablir le zoom")
                            .clicked()
                        {
                            self.board.camera = Camera::default();
                        }
                        if ui.button("+").on_hover_text("Zoom avant").clicked() {
                            self.zoom_at_center(1.25);
                        }
                        ui.label(
                            RichText::new(format!("{:.0} %", self.board.camera.zoom * 100.0))
                                .monospace()
                                .color(palette.ink),
                        );
                        if ui.button("−").on_hover_text("Zoom arrière").clicked() {
                            self.zoom_at_center(0.8);
                        }
                        if let Some(error) = &self.storage.error {
                            ui.colored_label(ui.visuals().error_fg_color, "Sauvegarde en échec")
                                .on_hover_text(error);
                        }
                    });
                });
            });
    }

    fn show_waypoints(&mut self, ctx: &egui::Context, palette: Palette) {
        if !self.waypoints_visible {
            return;
        }

        let action = egui::SidePanel::right("waypoints")
            .default_width(228.0)
            .width_range(190.0..=340.0)
            .frame(chrome(palette, Margin::same(13)))
            .show(ctx, |ui| {
                waypoints::show_list(ui, &self.board.waypoints, self.board.camera, palette)
            })
            .inner;
        match action {
            Some(WaypointAction::Add) => {
                self.waypoint_editor =
                    Some(WaypointEditor::new(None, String::new(), self.board.camera));
            }
            Some(WaypointAction::Go(index)) => {
                self.board.camera = self.board.waypoints[index].camera;
                self.selection.clear();
            }
            Some(WaypointAction::Rename(index)) => {
                let waypoint = &self.board.waypoints[index];
                self.waypoint_editor = Some(WaypointEditor::new(
                    Some(index),
                    waypoint.name.clone(),
                    waypoint.camera,
                ));
            }
            Some(WaypointAction::Remove(index)) => {
                self.board.waypoints.remove(index);
                self.storage.changed();
                ctx.request_repaint();
            }
            None => {}
        }
    }

    fn show_waypoint_editor(&mut self, ctx: &egui::Context) {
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
                if let Some(index) = index {
                    self.board.waypoints[index] = waypoint;
                } else {
                    self.board.waypoints.push(waypoint);
                }
                self.storage.changed();
                ctx.request_repaint();
            }
        }
    }

    fn zoom_at_center(&mut self, factor: f32) {
        if self.viewport.is_positive() {
            self.board
                .camera
                .zoom_at(factor, self.viewport.center(), self.viewport);
        }
    }

    fn show_canvas(&mut self, ui: &mut Ui, palette: Palette) {
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        self.viewport = response.rect;
        let modal_open = self.modal_open();
        let navigating = !modal_open
            && self.drawing.is_none()
            && !self.selection.is_dragging()
            && self.handle_navigation(ui, &response);
        if !navigating && !modal_open && matches!(self.tool, Tool::Pen | Tool::Arrow) {
            self.handle_drawing(ui, &response);
        }
        let selecting = !navigating && !modal_open && self.tool == Tool::Select;
        let selection_count = self.selection.len();
        if selecting
            && self
                .selection
                .translate(ui, self.board.camera, &mut self.board.items)
        {
            self.storage.changed();
        }
        self.board
            .camera
            .paint_grid(&painter, self.viewport, palette.canvas, palette.dots);

        let geometry: Vec<_> = self
            .board
            .items
            .iter_mut()
            .map(|item| item.paint(&painter, self.board.camera, self.viewport, palette))
            .collect();
        if let Some(drawing) = &self.drawing {
            drawing.paint(&painter, self.board.camera, self.viewport, palette.ink);
        }
        if selecting {
            self.selection.update(ui, &response, &geometry);
        }
        if self.selection.len() != selection_count {
            ui.ctx().request_repaint();
        }
        self.selection.paint(&painter, &geometry);

        if self.board.items.is_empty() && self.drawing.is_none() {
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
                "Choisissez un outil pour écrire ou dessiner.",
                FontId::proportional(15.0),
                palette.muted,
            );
        }

        if !navigating && !modal_open {
            let kind = self.tool.note_kind();
            if kind.is_some() {
                response.clone().on_hover_cursor(CursorIcon::Crosshair);
            }
            if (kind.is_some() && response.clicked())
                || (self.tool == Tool::Select && response.double_clicked())
            {
                let pointer = response.interact_pointer_pos();
                if let Some(index) = pointer.and_then(|position| hit_test(&geometry, position))
                    && let Item::Note(note) = &self.board.items[index]
                {
                    self.editor = Some(NoteEditor::new(
                        Some(index),
                        note.position,
                        note.source.clone(),
                        note.kind,
                    ));
                } else if let (Some(kind), Some(position)) = (kind, pointer) {
                    let world = self.board.camera.to_world(position, self.viewport);
                    self.editor = Some(NoteEditor::new(None, world, String::new(), kind));
                }
            }
        }
    }

    fn show_editor(&mut self, ctx: &egui::Context, palette: Palette) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        match editor.show(ctx) {
            EditorAction::Pending => {}
            EditorAction::Cancel => self.editor = None,
            EditorAction::Save => {
                let source = editor.source.trim();
                let source = if editor.kind == NoteKind::Latex {
                    source
                        .strip_prefix("$$")
                        .and_then(|inner| inner.strip_suffix("$$"))
                        .or_else(|| {
                            source
                                .strip_prefix('$')
                                .and_then(|inner| inner.strip_suffix('$'))
                        })
                        .unwrap_or(source)
                        .trim()
                } else {
                    editor.source.as_str()
                };
                let mut note = TextNote::new(editor.position, source.to_owned(), editor.kind);
                if let Err(error) = note.prepare_formula(ctx, palette.ink) {
                    editor.error =
                        Some(format!("Formule invalide ou non prise en charge. {error}"));
                    ctx.request_repaint();
                    return;
                }
                if let Some(index) = editor.index {
                    self.board.items[index] = Item::Note(note);
                } else {
                    self.board.items.push(Item::Note(note));
                }
                self.editor = None;
                self.storage.changed();
                ctx.request_repaint();
            }
        }
    }

    fn handle_drawing(&mut self, ui: &Ui, response: &egui::Response) {
        response.clone().on_hover_cursor(CursorIcon::Crosshair);
        ui.input(|input| {
            if !input.focused || input.key_pressed(Key::Escape) {
                self.drawing = None;
                return;
            }

            for event in &input.events {
                match *event {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        ..
                    } if response.contains_pointer() && self.viewport.contains(pos) => {
                        let point = self.board.camera.to_world(pos, self.viewport);
                        self.drawing = Some(if self.tool == Tool::Arrow {
                            Drawing::Arrow {
                                start: point,
                                end: point,
                            }
                        } else {
                            Drawing::Freehand(vec![point])
                        });
                    }
                    Event::PointerMoved(pos) => {
                        if let Some(drawing) = &mut self.drawing {
                            drawing.extend(
                                self.board.camera.to_world(pos, self.viewport),
                                self.board.camera.zoom,
                            );
                        }
                    }
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        ..
                    } => {
                        if let Some(mut drawing) = self.drawing.take() {
                            drawing.extend(
                                self.board.camera.to_world(pos, self.viewport),
                                self.board.camera.zoom,
                            );
                            if drawing.is_visible(self.board.camera.zoom) {
                                self.board.items.push(Item::Drawing(drawing));
                                self.storage.changed();
                            }
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    fn modal_open(&self) -> bool {
        self.editor.is_some()
            || self.waypoint_editor.is_some()
            || self.file_error.is_some()
            || self.close_warning
    }

    fn update_title(&self, ctx: &egui::Context) {
        let name = self
            .storage
            .path()
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{name} — NotesGraph")));
    }

    fn handle_file_action(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        action: FileAction,
    ) -> io::Result<()> {
        if matches!(action, FileAction::Save) {
            self.storage.changed();
            return self.flush_current();
        }

        let dialog = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title(action.label())
            .add_filter("Tableau NotesGraph", &[EXTENSION]);
        let dialog = if let Some(folder) = self.storage.path().parent() {
            dialog.set_directory(folder)
        } else {
            dialog
        };

        match action {
            FileAction::Open => {
                let Some(path) = dialog.pick_file() else {
                    return Ok(());
                };
                let path = Storage::canonical_path(&path)?;
                if path != self.storage.path() {
                    let (storage, board) = Storage::open_file(path)?;
                    self.flush_current()?;
                    self.switch_board(ctx, storage, board);
                }
            }
            FileAction::New => {
                let Some(path) = dialog
                    .set_file_name("Nouveau tableau.notesgraph")
                    .save_file()
                else {
                    return Ok(());
                };
                let (path, _) = save_destination(path)?;
                if path == self.storage.path() {
                    return Err(io::Error::other("Choisissez un nouveau nom de fichier."));
                }
                self.flush_current()?;
                let board = Board::default();
                let storage = Storage::save_as(path, &board, false)?;
                self.switch_board(ctx, storage, board);
            }
            FileAction::SaveAs => {
                let Some(path) = dialog.set_file_name("Copie.notesgraph").save_file() else {
                    return Ok(());
                };
                let (path, replace) = save_destination(path)?;
                if path == self.storage.path() {
                    self.storage.changed();
                    self.flush_current()?;
                } else {
                    self.storage = Storage::save_as(path, &self.board, replace)?;
                    self.update_title(ctx);
                }
            }
            FileAction::Save => {}
        }
        Ok(())
    }

    fn flush_current(&mut self) -> io::Result<()> {
        if self.storage.flush(&self.board) {
            Ok(())
        } else {
            Err(io::Error::other(
                self.storage.error.clone().unwrap_or_default(),
            ))
        }
    }

    fn switch_board(&mut self, ctx: &egui::Context, storage: Storage, board: Board) {
        self.storage = storage;
        self.board = board;
        self.pan = None;
        self.drawing = None;
        self.selection.clear();
        self.tool = Tool::Select;
        ctx.set_theme(if self.board.dark {
            Theme::Dark
        } else {
            Theme::Light
        });
        self.update_title(ctx);
    }

    fn show_file_error(&mut self, ctx: &egui::Context) {
        let Some(error) = &self.file_error else {
            return;
        };
        let dialog = egui::Modal::new(egui::Id::new("file_error")).show(ctx, |ui| {
            ui.set_width(410.0);
            ui.heading("Fichier de tableau");
            ui.label(error);
            ui.add_space(8.0);
            ui.button("Fermer").clicked()
        });
        if dialog.inner || dialog.should_close() {
            self.file_error = None;
        }
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if !self.discard_changes
            && ctx.input(|input| input.viewport().close_requested())
            && !self.storage.flush(&self.board)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_warning = true;
        }
        if !self.close_warning {
            return;
        }

        let Some(error) = self.storage.error.as_deref() else {
            self.close_warning = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        let dialog = egui::Modal::new(egui::Id::new("save_error")).show(ctx, |ui| {
            ui.set_width(410.0);
            ui.heading("Sauvegarde en échec");
            ui.label(error);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let keep_open = ui.button("Continuer le travail").clicked();
                let discard = ui.button("Quitter sans enregistrer").clicked();
                (keep_open, discard)
            })
            .inner
        });
        if dialog.inner.1 {
            self.discard_changes = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if dialog.inner.0 || dialog.should_close() {
            self.close_warning = false;
        }
    }

    fn handle_navigation(&mut self, ui: &Ui, response: &egui::Response) -> bool {
        let space = ui.input(|input| input.key_down(Key::Space));

        let was_panning = self.pan.is_some();
        ui.input(|input| {
            let pointer = &input.pointer;
            if let Some((button, previous)) = self.pan {
                if let Some(position) = pointer.interact_pos() {
                    self.board.camera.pan(position - previous);
                    self.pan = Some((button, position));
                }
                if !pointer.button_down(button) || !input.focused {
                    self.pan = None;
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
                self.pan = Some((button, position));
            }

            if self.pan.is_none()
                && response.hovered()
                && let Some(position) = pointer.hover_pos()
            {
                let zoom = input.zoom_delta();
                let factor = if zoom != 1.0 {
                    zoom
                } else {
                    (input.raw_scroll_delta.y * 0.002).exp()
                };
                if factor != 1.0 {
                    self.board.camera.zoom_at(factor, position, response.rect);
                }
            }
        });

        if self.pan.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if space {
            response.clone().on_hover_cursor(CursorIcon::Grab);
        }
        was_panning || self.pan.is_some() || space
    }
}

fn save_destination(mut path: PathBuf) -> io::Result<(PathBuf, bool)> {
    let replace = match path.extension().and_then(|extension| extension.to_str()) {
        Some(extension) if extension.eq_ignore_ascii_case(EXTENSION) => path.try_exists()?,
        Some(_) => return Err(io::Error::other("Utilisez l’extension .notesgraph.")),
        None => {
            path.set_extension(EXTENSION);
            false
        }
    };
    Ok((Storage::canonical_path(&path)?, replace))
}

fn chrome(palette: Palette, margin: Margin) -> Frame {
    Frame::NONE
        .fill(palette.chrome)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .inner_margin(margin)
}
