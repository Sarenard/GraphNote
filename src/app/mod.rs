mod canvas;
pub(crate) mod desktop;
mod editing;
mod editor;
mod file_picker;
mod files;
mod link_editor;
mod navigation;
mod ocr;
mod selection;
pub(crate) mod theme;
mod toolbar;
mod waypoints;

use eframe::egui::{self, Color32, Frame, PointerButton, Pos2, Rect, Theme};

use crate::{
    board::{camera::Zoom, coordinates::WorldPoint, items::NoteKind, link::CanvasTarget},
    document::{Document, history::EditHistory, storage::Storage},
};

use self::{
    canvas::DrawingGesture,
    editor::NoteEditor,
    file_picker::FilePicker,
    link_editor::LinkEditor,
    navigation::{CanvasBrowser, Navigation},
    ocr::Ocr,
    selection::Selection,
    theme::Palette,
    waypoints::WaypointEditor,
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

pub struct NotesGraph {
    document: Document,
    storage: Storage,
    pan: Option<(PointerButton, Pos2)>,
    viewport: Rect,
    drawing: Option<DrawingGesture>,
    pen_anchor: Option<WorldPoint>,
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
            pen_anchor: None,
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
    fn controls_available(&self) -> bool {
        !self.modal_open()
            && !self.selection.is_dragging()
            && self.drawing.is_none()
            && self.pan.is_none()
            && self.ocr_area.is_none()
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
}
