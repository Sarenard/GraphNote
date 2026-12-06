use std::{io, path::PathBuf};

use eframe::egui::{
    self, Align2, Button, Color32, CursorIcon, Event, FontId, Frame, Key, Margin, Modifiers,
    PointerButton, Pos2, Rect, RichText, Sense, Stroke, Theme, Ui, Vec2,
};

use crate::{
    canvas::{Background, Camera, Zoom},
    clipboard,
    document::{CanvasId, Document, ROOT},
    editor::{EditorAction, NoteEditor},
    file_picker::{FilePicker, Pick, PickerMode},
    history::EditHistory,
    items::{ACCENT, Drawing, DrawingPath, Item, NoteKind, TextNote},
    links::{CanvasTarget, LinkAction, LinkEditor, show_choices},
    ocr::Ocr,
    selection::{Selection, SelectionEdit, hit_test},
    storage::Storage,
    waypoints::{self, WaypointAction, WaypointEditor},
    world::WorldPoint,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Text,
    Latex,
    Pen,
    Arrow,
    Link,
    Ocr,
}

impl Tool {
    fn hint(self) -> &'static str {
        match self {
            Self::Select => "Glissez pour sélectionner ou déplacer",
            Self::Latex => "Cliquez sur le tableau pour ajouter une formule",
            Self::Arrow => "Glissez du départ vers la pointe de la flèche",
            Self::Pen => "Glissez pour dessiner · Maj pour tracer une droite",
            Self::Text => "Cliquez sur le tableau pour écrire",
            Self::Link => "Cliquez pour créer ou modifier un lien",
            Self::Ocr => "Encadrez le texte à reconnaître",
        }
    }

    fn note_kind(self) -> Option<NoteKind> {
        match self {
            Self::Select | Self::Pen | Self::Arrow | Self::Link | Self::Ocr => None,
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
enum EditAction {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
}

impl EditAction {
    fn label(self) -> &'static str {
        match self {
            Self::Undo => "Annuler",
            Self::Redo => "Rétablir",
            Self::Cut => "Couper",
            Self::Copy => "Copier",
            Self::Paste => "Coller",
        }
    }

    fn shortcut(self) -> egui::KeyboardShortcut {
        let key = match self {
            Self::Undo => Key::Z,
            Self::Redo => Key::Y,
            Self::Cut => Key::X,
            Self::Copy => Key::C,
            Self::Paste => Key::V,
        };
        egui::KeyboardShortcut::new(Modifiers::COMMAND, key)
    }

    fn available(self, edits: &EditHistory, selection: &Selection) -> bool {
        match self {
            Self::Undo => edits.can_undo(),
            Self::Redo => edits.can_redo(),
            Self::Cut | Self::Copy => selection.len() > 0,
            Self::Paste => true,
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

enum Navigation {
    Back,
    Open(CanvasTarget),
}

#[derive(Default)]
struct CanvasBrowser {
    query: String,
    selected: Option<CanvasId>,
    autofocus: bool,
}

struct DrawingGesture {
    drawing: Drawing,
    straight: bool,
}

impl DrawingGesture {
    fn extend(&mut self, point: WorldPoint, zoom: Zoom) {
        if self.straight
            && let DrawingPath::Freehand(points) = &mut self.drawing.path
        {
            points.truncate(1);
        }
        self.drawing.extend(point, zoom);
    }
}

pub struct NotesGraph {
    document: Document,
    storage: Storage,
    pan: Option<(PointerButton, Pos2)>,
    viewport: Rect,
    drawing: Option<DrawingGesture>,
    selection: Selection,
    ocr_area: Option<Pos2>,
    ocr_job: Option<(Ocr, WorldPoint, Zoom)>,
    tool: Tool,
    ink: Option<Color32>,
    brush_width: f32,
    editor: Option<NoteEditor>,
    link_editor: Option<LinkEditor>,
    browser: Option<CanvasBrowser>,
    history: Vec<CanvasTarget>,
    edits: EditHistory,
    navigation: Option<Navigation>,
    waypoints_visible: bool,
    waypoint_editor: Option<WaypointEditor>,
    file_picker: Option<FilePicker>,
    file_error: Option<String>,
    close_warning: bool,
    discard_changes: bool,
}

impl NotesGraph {
    pub fn new(cc: &eframe::CreationContext<'_>, storage: Storage, document: Document) -> Self {
        cc.egui_ctx.set_theme(if document.dark {
            Theme::Dark
        } else {
            Theme::Light
        });
        let app = Self {
            document,
            storage,
            pan: None,
            viewport: Rect::NOTHING,
            drawing: None,
            selection: Selection::default(),
            ocr_area: None,
            ocr_job: None,
            tool: Tool::Select,
            ink: None,
            brush_width: 2.6,
            editor: None,
            link_editor: None,
            browser: None,
            history: Vec::new(),
            edits: EditHistory::default(),
            navigation: None,
            waypoints_visible: true,
            waypoint_editor: None,
            file_picker: None,
            file_error: None,
            close_warning: false,
            discard_changes: false,
        };
        app.update_title(&cc.egui_ctx);
        app
    }
}

impl eframe::App for NotesGraph {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_ocr(ctx);
        let (camera, dark) = (self.document.active().camera.clone(), self.document.dark);
        let palette = Palette::new(dark);
        let (file_action, edit_action) = self.show_toolbar(ctx, palette);
        if let Some(action) = edit_action {
            self.handle_edit_action(ctx, action);
        }
        if self.controls_available() && !ctx.wants_keyboard_input() {
            self.handle_clipboard_events(ctx);
        }
        self.show_navigation(ctx, palette);
        self.show_status(ctx, palette);
        self.show_waypoints(ctx, palette);
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ctx, |ui| self.show_canvas(ui, palette));
        self.show_editor(ctx, palette);
        self.show_waypoint_editor(ctx);
        if self.file_picker.is_none() {
            self.show_link_editor(ctx);
        }
        self.show_file_picker(ctx);
        self.show_canvas_browser(ctx);
        if self.document.active().camera != camera || self.document.dark != dark {
            self.storage.changed();
        }
        let result = if let Some(action) = file_action {
            self.handle_file_action(action)
        } else if let Some(navigation) = self.navigation.take() {
            self.navigate(ctx, navigation)
        } else {
            Ok(())
        };
        if let Err(error) = result {
            self.file_error = Some(error.to_string());
            ctx.request_repaint();
        }
        if !self.selection.is_moving() {
            self.storage.autosave(ctx, &self.document);
        }
        self.show_file_error(ctx);
        self.handle_close(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.selection
            .cancel_move(&mut self.document.active_mut().items);
        if !self.discard_changes
            && !self.storage.flush(&self.document)
            && let Some(error) = &self.storage.error
        {
            eprintln!("{error}");
        }
    }
}

impl NotesGraph {
    fn show_toolbar(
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
                            self.tool = tool;
                        }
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

    fn show_navigation(&mut self, ctx: &egui::Context, palette: Palette) {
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
                    if matches!(self.tool, Tool::Pen | Tool::Arrow) {
                        ui.add_enabled(
                            available,
                            egui::DragValue::new(&mut self.brush_width)
                                .range(0.5..=64.0)
                                .speed(0.25)
                                .fixed_decimals(1)
                                .suffix(" px"),
                        )
                        .on_hover_text("Épaisseur du prochain trait à l’écran · Ctrl + molette");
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

    fn show_ink_picker(&mut self, ui: &mut Ui, available: bool, default: Color32) {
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
                    ("Rouge", [190, 53, 65]),
                    ("Orange", [199, 101, 28]),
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
            let current = self.ink.unwrap_or(default);
            let mut rgb = [current.r(), current.g(), current.b()];
            if ui
                .color_edit_button_srgb(&mut rgb)
                .on_hover_text("Choisir une couleur d’encre personnalisée")
                .changed()
            {
                self.ink = Some(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
            }
        });
    }

    fn show_canvas_browser(&mut self, ctx: &egui::Context) {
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

    fn show_status(&mut self, ctx: &egui::Context, palette: Palette) {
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
                    if ui
                        .add_enabled(available, Button::new("+"))
                        .on_hover_text("Zoom avant")
                        .clicked()
                    {
                        self.zoom_at_center(1.25);
                    }
                    ui.label(
                        RichText::new(self.document.active().camera.zoom.label())
                            .monospace()
                            .color(palette.ink),
                    );
                    if ui
                        .add_enabled(available, Button::new("−"))
                        .on_hover_text("Zoom arrière")
                        .clicked()
                    {
                        self.zoom_at_center(0.8);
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

    fn show_waypoints(&mut self, ctx: &egui::Context, palette: Palette) {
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
                if self.edits.put_waypoint(&mut self.document, index, waypoint) {
                    self.storage.changed();
                }
                ctx.request_repaint();
            }
        }
    }

    fn zoom_at_center(&mut self, factor: f32) {
        if self.viewport.is_positive() {
            self.document.active_mut().camera.zoom_at(
                factor,
                self.viewport.center(),
                self.viewport,
            );
        }
    }

    fn show_canvas(&mut self, ui: &mut Ui, palette: Palette) {
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        self.viewport = response.rect;
        let modal_open = self.modal_open();
        let navigating = !modal_open
            && self.drawing.is_none()
            && self.ocr_area.is_none()
            && !self.selection.is_dragging()
            && self.handle_navigation(ui, &response);
        if !navigating && !modal_open && matches!(self.tool, Tool::Pen | Tool::Arrow) {
            self.handle_drawing(ui, &response);
        }
        let camera = self.document.active().camera.clone();
        let selecting = !navigating && !modal_open && self.tool == Tool::Select;
        let selection_count = self.selection.len();
        if selecting
            && let Some(edit) =
                self.selection
                    .edit(ui, &camera, &mut self.document.active_mut().items)
        {
            match edit {
                SelectionEdit::Move(origins) => {
                    self.edits.moved(self.document.active_id(), origins)
                }
                SelectionEdit::Delete(indices) => {
                    self.edits.delete_items(&mut self.document, indices)
                }
            }
            self.storage.changed();
        }
        let mut palette = palette;
        match self.document.active().background {
            Background::Grid => {
                camera.paint_grid(&painter, self.viewport, palette.canvas, palette.dots)
            }
            background => {
                let dark = background == Background::Black;
                palette = Palette::new(dark);
                let color = if dark { Color32::BLACK } else { Color32::WHITE };
                painter.rect_filled(self.viewport, 0.0, color);
            }
        }

        let geometry: Vec<_> = self
            .document
            .active_mut()
            .items
            .iter_mut()
            .map(|item| item.paint(&painter, &camera, self.viewport, palette))
            .collect();
        if let Some(gesture) = &self.drawing {
            gesture
                .drawing
                .paint(&painter, &camera, self.viewport, palette.ink);
        }
        if selecting {
            self.selection.update(ui, &response, &geometry);
        }
        if self.selection.len() != selection_count {
            ui.ctx().request_repaint();
        }
        self.selection.paint(&painter, &geometry);

        if self.document.active().background.is_grid()
            && self.document.active().items.is_empty()
            && self.drawing.is_none()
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
                "Choisissez un outil pour écrire ou dessiner.",
                FontId::proportional(15.0),
                palette.muted,
            );
        }

        if navigating || modal_open {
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
            && hit_test(&geometry, position)
                .is_some_and(|index| matches!(&self.document.active().items[index], Item::Link(_)))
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
            match hit.map(|index| (index, &self.document.active().items[index])) {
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
                _ if self.tool == Tool::Link => {
                    self.link_editor = Some(LinkEditor::new(world, camera.zoom))
                }
                _ => {
                    if let Some(kind) = kind {
                        let mut editor = NoteEditor::new(None, world, String::new(), kind);
                        editor.style.color = self.ink;
                        editor.scale = camera.zoom;
                        self.editor = Some(editor);
                    }
                }
            }
        }
    }

    fn show_ocr_area(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        painter: &egui::Painter,
        camera: &Camera,
    ) {
        response.clone().on_hover_cursor(CursorIcon::Crosshair);
        ui.input(|input| {
            if !input.focused || input.key_pressed(Key::Escape) {
                self.ocr_area = None;
                return;
            }
            if input.pointer.primary_pressed() && response.contains_pointer() {
                self.ocr_area = input.pointer.press_origin();
            }
            if let Some(start) = self.ocr_area
                && let Some(end) = input.pointer.interact_pos()
            {
                let area = Rect::from_two_pos(start, end).intersect(response.rect);
                if input.pointer.primary_released() {
                    self.ocr_area = None;
                    if area.width() >= 5.0 && area.height() >= 5.0 {
                        let at =
                            camera.to_world(area.right_top() + Vec2::new(12.0, 0.0), response.rect);
                        self.ocr_job = Some((Ocr::start(ui.ctx(), area), at, camera.zoom));
                    }
                } else {
                    painter.rect_stroke(
                        area,
                        1.0,
                        Stroke::new(1.0_f32, ACCENT),
                        egui::StrokeKind::Inside,
                    );
                }
            } else if !input.pointer.primary_down() {
                self.ocr_area = None;
            }
        });
    }

    fn poll_ocr(&mut self, ctx: &egui::Context) {
        let Some((job, position, scale)) = &mut self.ocr_job else {
            return;
        };
        if let Some(result) = job.poll(ctx) {
            match result {
                Ok(text) => {
                    let mut editor = NoteEditor::new(None, position.clone(), text, NoteKind::Text);
                    editor.style.color = self.ink;
                    editor.scale = *scale;
                    self.editor = Some(editor);
                }
                Err(error) => self.file_error = Some(error),
            }
            self.ocr_job = None;
            ctx.request_repaint();
        }
    }

    fn show_link_editor(&mut self, ctx: &egui::Context) {
        let Some(editor) = &mut self.link_editor else {
            return;
        };
        match editor.show(ctx, &self.document) {
            LinkAction::Pending => {}
            LinkAction::Cancel => self.link_editor = None,
            LinkAction::Browse => {
                self.file_picker = Some(FilePicker::new(PickerMode::Link, self.storage.path()));
                ctx.request_repaint();
            }
            LinkAction::Save(destination, label) => {
                match self.edits.put_link(
                    &mut self.document,
                    editor.index,
                    editor.position.clone(),
                    editor.scale,
                    label,
                    destination,
                ) {
                    Ok(changed) => {
                        self.link_editor = None;
                        if changed {
                            self.storage.changed();
                        }
                    }
                    Err(error) => editor.error = Some(error.to_string()),
                }
                ctx.request_repaint();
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
                let source = if editor.kind == NoteKind::Latex {
                    editor.source.trim()
                } else {
                    editor.source.as_str()
                };
                let mut note =
                    TextNote::new(editor.position.clone(), source.to_owned(), editor.kind);
                note.style = editor.style;
                note.scale = editor.scale;
                if let Err(error) = note.prepare_formula(ctx, palette.ink) {
                    editor.error =
                        Some(format!("Formule invalide ou non prise en charge. {error}"));
                    ctx.request_repaint();
                    return;
                }
                if self
                    .edits
                    .put_item(&mut self.document, editor.index, Item::Note(note))
                {
                    self.storage.changed();
                }
                self.editor = None;
                ctx.request_repaint();
            }
        }
    }

    fn handle_drawing(&mut self, ui: &Ui, response: &egui::Response) {
        response.clone().on_hover_cursor(CursorIcon::Crosshair);
        let camera = self.document.active().camera.clone();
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
                        modifiers,
                    } if response.contains_pointer() && self.viewport.contains(pos) => {
                        let point = camera.to_world(pos, self.viewport);
                        self.drawing = Some(DrawingGesture {
                            straight: modifiers.shift && self.tool == Tool::Pen,
                            drawing: Drawing::new(
                                if self.tool == Tool::Arrow {
                                    DrawingPath::Arrow {
                                        start: point.clone(),
                                        end: point,
                                    }
                                } else {
                                    DrawingPath::Freehand(vec![point])
                                },
                                self.ink,
                            ),
                        });
                        if let Some(gesture) = &mut self.drawing {
                            gesture.drawing.width =
                                Some(camera.zoom.world_length(self.brush_width));
                        }
                    }
                    Event::PointerMoved(pos) => {
                        if let Some(drawing) = &mut self.drawing {
                            drawing.extend(camera.to_world(pos, self.viewport), camera.zoom);
                        }
                    }
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        ..
                    } => {
                        if let Some(mut gesture) = self.drawing.take() {
                            gesture.extend(camera.to_world(pos, self.viewport), camera.zoom);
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
        });
    }

    fn controls_available(&self) -> bool {
        !self.modal_open()
            && !self.selection.is_dragging()
            && self.drawing.is_none()
            && self.pan.is_none()
            && self.ocr_area.is_none()
    }

    fn handle_edit_action(&mut self, ctx: &egui::Context, action: EditAction) {
        let active = self.document.active_id();
        let changed = match action {
            EditAction::Undo => self.edits.undo(&mut self.document),
            EditAction::Redo => self.edits.redo(&mut self.document),
            EditAction::Copy | EditAction::Cut => {
                self.copy_selection(ctx, matches!(action, EditAction::Cut));
                return;
            }
            EditAction::Paste => {
                ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                return;
            }
        };
        if !changed {
            return;
        }

        self.history.retain(|location| {
            location.file.as_deref() != Some(self.storage.path())
                || self.document.contains(location.id)
        });
        self.storage.changed();
        if self.document.active_id() != active {
            self.refresh_canvas(ctx);
        } else {
            self.selection.clear();
            ctx.request_repaint();
        }
    }

    fn handle_clipboard_events(&mut self, ctx: &egui::Context) {
        let events = ctx.input_mut(|input| {
            input
                .events
                .extract_if(.., |event| {
                    matches!(event, Event::Cut | Event::Copy | Event::Paste(_))
                })
                .collect::<Vec<_>>()
        });
        for event in events {
            match event {
                Event::Copy => self.copy_selection(ctx, false),
                Event::Cut => self.copy_selection(ctx, true),
                Event::Paste(text) if self.viewport.is_positive() => {
                    let position = ctx
                        .pointer_hover_pos()
                        .filter(|&point| self.viewport.contains(point))
                        .unwrap_or_else(|| self.viewport.center());
                    let at = self
                        .document
                        .active()
                        .camera
                        .to_world(position, self.viewport);
                    let items =
                        match clipboard::paste(&text, self.storage.path(), &self.document, &at) {
                            Ok(Some(items)) => items,
                            Ok(None) if !text.trim().is_empty() => {
                                let mut note = TextNote::new(at, text, NoteKind::Text);
                                note.scale = self.document.active().camera.zoom;
                                vec![Item::Note(note)]
                            }
                            Ok(None) => continue,
                            Err(error) => {
                                self.file_error = Some(error);
                                ctx.request_repaint();
                                return;
                            }
                        };
                    if !items.is_empty() {
                        let start = self.document.active().items.len();
                        let end = start + items.len();
                        self.edits.append_items(&mut self.document, items);
                        self.selection.select(start..end);
                        self.tool = Tool::Select;
                        self.storage.changed();
                        ctx.request_repaint();
                    }
                }
                _ => {}
            }
        }
    }

    fn copy_selection(&mut self, ctx: &egui::Context, cut: bool) {
        if self.selection.len() == 0 {
            return;
        }
        let items = self
            .selection
            .indices()
            .map(|index| &self.document.active().items[index])
            .collect();
        match clipboard::copy(self.storage.path(), items) {
            Ok(text) => {
                ctx.copy_text(text);
                if cut {
                    self.edits
                        .delete_items(&mut self.document, self.selection.indices().collect());
                    self.selection.clear();
                    self.storage.changed();
                    ctx.request_repaint();
                }
            }
            Err(error) => self.file_error = Some(error.to_string()),
        }
    }

    fn modal_open(&self) -> bool {
        self.editor.is_some()
            || self.link_editor.is_some()
            || self.browser.is_some()
            || self.waypoint_editor.is_some()
            || self.ocr_job.is_some()
            || self.file_picker.is_some()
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
        let title = if self.document.active_id() == ROOT {
            format!("{name} — NotesGraph")
        } else {
            format!("{} · {name} — NotesGraph", self.document.active().name)
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
    }

    fn handle_file_action(&mut self, action: FileAction) -> io::Result<()> {
        let mode = match action {
            FileAction::Save => {
                self.storage.changed();
                return self.flush_current();
            }
            FileAction::New => PickerMode::New,
            FileAction::Open => PickerMode::Open,
            FileAction::SaveAs => PickerMode::SaveAs,
        };
        self.file_picker = Some(FilePicker::new(mode, self.storage.path()));
        Ok(())
    }

    fn show_file_picker(&mut self, ctx: &egui::Context) {
        let Some(picker) = &mut self.file_picker else {
            return;
        };
        match picker.show(ctx) {
            Pick::Pending => return,
            Pick::Cancel => self.file_picker = None,
            Pick::Ready { path, replace } => {
                let mode = picker.mode;
                self.file_picker = None;
                if let Err(error) = self.use_file(ctx, mode, path, replace) {
                    if mode == PickerMode::Link
                        && let Some(editor) = &mut self.link_editor
                    {
                        editor.error = Some(error.to_string());
                    } else {
                        self.file_error = Some(error.to_string());
                    }
                }
            }
        }
        ctx.request_repaint();
    }

    fn use_file(
        &mut self,
        ctx: &egui::Context,
        mode: PickerMode,
        path: PathBuf,
        replace: bool,
    ) -> io::Result<()> {
        let path = Storage::canonical_path(&path)?;
        match mode {
            PickerMode::Open => {
                if path != self.storage.path() {
                    let (storage, document) = Storage::open_file(path)?;
                    self.flush_current()?;
                    self.change_file(ctx, storage, document);
                }
            }
            PickerMode::New => {
                if path == self.storage.path() {
                    return Err(io::Error::other("Choisissez un nouveau nom de fichier."));
                }
                self.flush_current()?;
                let document = Document::default();
                let storage = Storage::save_as(path, &document, false)?;
                self.change_file(ctx, storage, document);
            }
            PickerMode::SaveAs => {
                if path == self.storage.path() {
                    self.storage.changed();
                    self.flush_current()?;
                } else {
                    let storage = Storage::save_as(path, &self.document, replace)?;
                    for location in &mut self.history {
                        if location.file.as_deref() == Some(self.storage.path()) {
                            location.file = Some(storage.path().to_path_buf());
                        }
                    }
                    self.storage = storage;
                    self.update_title(ctx);
                }
            }
            PickerMode::Link => {
                if let Some(editor) = &mut self.link_editor {
                    if path == self.storage.path() {
                        editor.use_local(None);
                    } else {
                        let document = Storage::read_file(&path)?;
                        editor.use_external(path, &document, None);
                    }
                }
            }
        }
        Ok(())
    }

    fn flush_current(&mut self) -> io::Result<()> {
        if self.storage.flush(&self.document) {
            Ok(())
        } else {
            Err(io::Error::other(
                self.storage.error.clone().unwrap_or_default(),
            ))
        }
    }

    fn current_location(&self) -> CanvasTarget {
        CanvasTarget {
            id: self.document.active_id(),
            file: Some(self.storage.path().to_owned()),
        }
    }

    fn navigate(&mut self, ctx: &egui::Context, action: Navigation) -> io::Result<()> {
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
            let (storage, mut document) = Storage::open_file(path)?;
            document.activate(target.id)?;
            self.flush_current()?;
            self.storage = storage;
            self.document = document;
            self.edits = EditHistory::default();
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

    fn change_file(&mut self, ctx: &egui::Context, storage: Storage, document: Document) {
        if self.storage.path().is_file() {
            self.history.push(self.current_location());
        }
        self.storage = storage;
        self.document = document;
        self.edits = EditHistory::default();
        self.refresh_canvas(ctx);
    }

    fn refresh_canvas(&mut self, ctx: &egui::Context) {
        self.pan = None;
        self.drawing = None;
        self.selection.clear();
        self.tool = Tool::Select;
        ctx.set_theme(if self.document.dark {
            Theme::Dark
        } else {
            Theme::Light
        });
        self.update_title(ctx);
        ctx.request_repaint();
    }

    fn show_file_error(&mut self, ctx: &egui::Context) {
        let Some(error) = &self.file_error else {
            return;
        };
        let dialog = egui::Modal::new(egui::Id::new("file_error")).show(ctx, |ui| {
            ui.set_width(410.0);
            ui.heading("NotesGraph");
            ui.label(error);
            ui.add_space(8.0);
            ui.button("Fermer").clicked()
        });
        if dialog.inner || dialog.should_close() {
            self.file_error = None;
        }
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if !self.discard_changes && ctx.input(|input| input.viewport().close_requested()) {
            self.selection
                .cancel_move(&mut self.document.active_mut().items);
            if !self.storage.flush(&self.document) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.close_warning = true;
            }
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
                    self.document.active_mut().camera.pan(position - previous);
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
                if matches!(self.tool, Tool::Pen | Tool::Arrow)
                    && input.modifiers.ctrl
                    && input.raw_scroll_delta.y != 0.0
                {
                    let factor = (input.raw_scroll_delta.y * 0.002).exp();
                    self.brush_width = (self.brush_width * factor).clamp(0.5, 64.0);
                    ui.ctx().request_repaint();
                    return;
                }
                let zoom = input.zoom_delta();
                let factor = if zoom != 1.0 {
                    zoom
                } else {
                    (input.raw_scroll_delta.y * 0.002).exp()
                };
                if factor != 1.0 {
                    self.document
                        .active_mut()
                        .camera
                        .zoom_at(factor, position, response.rect);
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

fn chrome(palette: Palette, margin: Margin) -> Frame {
    Frame::NONE
        .fill(palette.chrome)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .inner_margin(margin)
}
