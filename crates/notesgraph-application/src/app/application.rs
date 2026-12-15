use std::{collections::VecDeque, sync::Arc};

use eframe::egui::{self, Color32, Frame, PointerButton, Pos2, Rect, Theme};

use crate::{
    board::{camera::Zoom, coordinates::WorldPoint, link::CanvasTarget},
    document::{
        Document,
        history::EditHistory,
        storage::{CachedDocument, Storage},
    },
};

use super::{
    canvas::DrawingGesture,
    editor::NoteEditor,
    eraser::{Eraser, EraserMode},
    file_loading::OpeningFile,
    file_picker::FilePicker,
    frame_stats::FrameStats,
    history_graph::HistoryGraph,
    history_panel::HistoryPanel,
    host::{ApplicationHost, NullHost},
    image_editor::ImageEditor,
    inline_note::InlineNote,
    journey_map::JourneyMapImport,
    link_editor::LinkEditor,
    native_clipboard::{PasteJob, PasteKeys},
    navigation::{CanvasBrowser, Navigation},
    ocr::Ocr,
    pdf::PdfImport,
    pen_presets::PenPresets,
    selection::Selection,
    settings::{Preferences, SettingsEditor},
    theme::Palette,
    timelapse::TimelapseStudio,
    tool::{PenEraserCycle, Tool},
    waypoints::WaypointEditor,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CloseState {
    Open,
    Saving,
    SaveFailed,
    Discarding,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ModalState {
    None,
    HistoryLoading,
    SaveError,
    FileError,
    HistoryGraph,
    Timelapse,
    Editor,
    Settings,
    PenPresets,
    ImageEditor,
    LinkEditor,
    CanvasBrowser,
    WaypointEditor,
    Ocr,
    FilePicker,
    OpeningFile,
    PdfImport,
    JourneyMapImport,
}

pub(super) enum PointerGesture {
    Idle,
    Pan {
        button: PointerButton,
        last_position: Pos2,
    },
    Drawing(DrawingGesture),
    Erasing(Eraser),
}

fn undo_for_extra1_button(
    pressed: bool,
    controls_available: bool,
) -> Option<super::editing::EditAction> {
    (pressed && controls_available).then_some(super::editing::EditAction::Undo)
}

fn tool_for_extra2_button(
    cycle: &mut PenEraserCycle,
    pressed: bool,
    controls_available: bool,
) -> Option<Tool> {
    (pressed && controls_available).then(|| cycle.cycle_tool())
}

#[derive(Clone, Copy, Default)]
pub(super) enum ZoomDragState {
    #[default]
    Idle,
    Dragging {
        last_y: f32,
    },
}

pub(super) enum OcrWorkflow {
    Idle,
    Selecting {
        start: Pos2,
    },
    Recognizing {
        job: Ocr,
        position: WorldPoint,
        scale: Zoom,
    },
}

impl Default for OcrWorkflow {
    fn default() -> Self {
        Self::Idle
    }
}

impl OcrWorkflow {
    pub(super) fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }
}

impl ZoomDragState {
    pub(super) fn is_dragging(self) -> bool {
        matches!(self, Self::Dragging { .. })
    }
}

impl PointerGesture {
    pub(super) fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub(super) fn is_drawing(&self) -> bool {
        matches!(self, Self::Drawing(_))
    }

    pub(super) fn is_erasing(&self) -> bool {
        matches!(self, Self::Erasing(_))
    }

    pub(super) fn is_panning(&self) -> bool {
        matches!(self, Self::Pan { .. })
    }
}

pub struct NotesGraph {
    pub(super) host: Arc<dyn ApplicationHost>,
    pub(super) document: Document,
    pub(super) storage: Storage,
    pub(super) opening_file: Option<OpeningFile>,
    pub(super) recent_files: VecDeque<CachedDocument>,
    pub(super) pointer_gesture: PointerGesture,
    pub(super) zoom_drag: ZoomDragState,
    pub(super) viewport: Rect,
    pub(super) eraser_mode: EraserMode,
    pub(super) bucket_notice: Option<&'static str>,
    pub(super) pen_anchor: Option<WorldPoint>,
    pub(super) selection: Selection,
    pub(super) paste_keys: PasteKeys,
    pub(super) paste_job: Option<PasteJob>,
    pub(super) menu_text_paste: bool,
    pub(super) ocr_workflow: OcrWorkflow,
    pub(super) tool: Tool,
    pub(super) pen_eraser_cycle: PenEraserCycle,
    pub(super) ink: Option<[u8; 4]>,
    pub(super) pen_presets: PenPresets,
    pub(super) new_notes_without_box: bool,
    pub(super) brush_width: f32,
    pub(super) eraser_width: f32,
    pub(super) editor: Option<NoteEditor>,
    pub(super) preferences: Preferences,
    pub(super) settings: Option<SettingsEditor>,
    pub(super) inline_note: Option<InlineNote>,
    pub(super) image_editor: Option<ImageEditor>,
    pub(super) link_editor: Option<LinkEditor>,
    pub(super) browser: Option<CanvasBrowser>,
    pub(super) history: Vec<CanvasTarget>,
    pub(super) edits: EditHistory,
    pub(super) history_load_error: Option<String>,
    pub(super) history_panel: HistoryPanel,
    pub(super) history_graph: Option<HistoryGraph>,
    pub(super) timelapse: Option<TimelapseStudio>,
    pub(super) navigation: Option<Navigation>,
    pub(super) waypoints_visible: bool,
    pub(super) waypoint_editor: Option<WaypointEditor>,
    pub(super) file_picker: Option<FilePicker>,
    pub(super) pdf_import: Option<PdfImport>,
    pub(super) journey_map_import: Option<JourneyMapImport>,
    pub(super) file_error: Option<String>,
    pub(super) close_state: CloseState,
    pub(super) frame_stats: FrameStats,
}

impl NotesGraph {
    pub fn new(ctx: &egui::Context, storage: Storage, document: Document) -> Self {
        Self::new_with_host(ctx, storage, document, Arc::new(NullHost))
    }

    pub fn new_with_host(
        ctx: &egui::Context,
        mut storage: Storage,
        mut document: Document,
        host: Arc<dyn ApplicationHost>,
    ) -> Self {
        document.preload_images();
        ctx.set_theme(if document.dark {
            Theme::Dark
        } else {
            Theme::Light
        });
        let edits = document.take_history();
        let preferences = Preferences::load(host.config_dir());
        storage.set_save_compression(preferences.compress_saves);
        let app = Self {
            host,
            document,
            storage,
            opening_file: None,
            recent_files: VecDeque::new(),
            pointer_gesture: PointerGesture::Idle,
            zoom_drag: ZoomDragState::Idle,
            viewport: Rect::NOTHING,
            eraser_mode: EraserMode::default(),
            bucket_notice: None,
            pen_anchor: None,
            selection: Selection::default(),
            paste_keys: PasteKeys::default(),
            paste_job: None,
            menu_text_paste: false,
            ocr_workflow: OcrWorkflow::Idle,
            tool: Tool::Select,
            pen_eraser_cycle: PenEraserCycle::default(),
            ink: None,
            pen_presets: PenPresets::default(),
            new_notes_without_box: true,
            brush_width: super::pen_presets::DEFAULT_WIDTH,
            eraser_width: super::eraser::DEFAULT_DIAMETER,
            editor: None,
            preferences,
            settings: None,
            inline_note: None,
            image_editor: None,
            link_editor: None,
            browser: None,
            history: Vec::new(),
            edits,
            history_load_error: None,
            history_panel: HistoryPanel::default(),
            history_graph: None,
            timelapse: None,
            navigation: None,
            waypoints_visible: false,
            waypoint_editor: None,
            file_picker: None,
            pdf_import: None,
            journey_map_import: None,
            file_error: None,
            close_state: CloseState::Open,
            frame_stats: FrameStats::default(),
        };
        app.update_title(ctx);
        app
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_mouse_side_button_undoes_only_when_application_controls_are_available() {
        assert!(matches!(
            undo_for_extra1_button(true, true),
            Some(super::super::editing::EditAction::Undo)
        ));
        assert!(undo_for_extra1_button(false, true).is_none());
        assert!(undo_for_extra1_button(true, false).is_none());
    }

    #[test]
    fn second_mouse_side_button_cycles_between_pen_and_eraser() {
        let mut cycle = PenEraserCycle::default();
        cycle.tool_selected(Tool::Pen);
        assert!(matches!(
            tool_for_extra2_button(&mut cycle, true, true),
            Some(Tool::Eraser)
        ));
        assert!(matches!(
            tool_for_extra2_button(&mut cycle, true, true),
            Some(Tool::Pen)
        ));
        assert!(tool_for_extra2_button(&mut cycle, true, false).is_none());
    }
}

impl NotesGraph {
    fn update_frame(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let extra1_pressed = ctx.input(|input| input.pointer.button_pressed(PointerButton::Extra1));
        let extra2_pressed = ctx.input(|input| input.pointer.button_pressed(PointerButton::Extra2));
        let controls_available = self.controls_available();
        if let Some(tool) = tool_for_extra2_button(
            &mut self.pen_eraser_cycle,
            extra2_pressed,
            controls_available,
        ) {
            self.choose_tool(tool);
        }
        if let Some(result) = self.storage.take_loaded_history() {
            match result {
                Ok(history) => self.edits = history,
                Err(error) => self.history_load_error = Some(error.to_string()),
            }
        }
        if self.storage.history_is_loading() || self.history_load_error.is_some() {
            self.handle_close(ctx);
            let palette = Palette::new(self.document.dark);
            egui::CentralPanel::default()
                .frame(Frame::NONE)
                .show(ctx, |ui| self.show_readonly_canvas(ui, palette));
            let dialog = egui::Modal::new(egui::Id::new("history_loading")).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.history_load_error.is_none() {
                        ui.spinner();
                        ui.label("Préparation de l’historique…");
                    } else {
                        ui.label(format!(
                            "Impossible de charger l’historique : {}",
                            self.history_load_error.as_deref().unwrap_or_default()
                        ));
                    }
                });
                if self.history_load_error.is_some() {
                    ui.button("Fermer").clicked()
                } else {
                    false
                }
            });
            if dialog.inner || dialog.should_close() {
                self.close_state = CloseState::Discarding;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if self.storage.history_is_loading() {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
            return;
        }

        self.frame_stats.update(ctx, frame);
        self.poll_file_open(ctx);
        self.poll_ocr(ctx);
        let menu_was_open = egui::Popup::is_any_open(ctx);
        let (camera, dark) = (self.document.active().camera.clone(), self.document.dark);
        let palette = Palette::new(dark);
        let (file_action, edit_action) = self.show_toolbar(ctx, palette);
        let edit_action = edit_action
            .or_else(|| undo_for_extra1_button(extra1_pressed, self.controls_available()));
        if let Some(action) = edit_action {
            self.handle_edit_action(ctx, action);
        }
        if self.controls_available() && !ctx.wants_keyboard_input() {
            self.handle_clipboard_events(ctx);
            self.poll_paste(ctx);
        } else {
            self.paste_keys.take_image_paste();
            self.menu_text_paste = false;
        }
        self.show_navigation(ctx, palette);
        self.show_status(ctx, palette);
        self.show_zoom_controls(ctx, palette);
        self.show_waypoints(ctx, palette);
        self.show_history(ctx, palette);
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ctx, |ui| self.show_canvas(ui, palette, menu_was_open));
        self.show_history_graph(ctx, palette);
        self.show_timelapse(ctx, frame);
        self.show_editor(ctx, palette);
        self.show_settings(ctx);
        self.pen_presets.show_editor(ctx);
        self.show_image_editor(ctx);
        self.show_waypoint_editor(ctx);
        if self.file_picker.is_none() {
            self.show_link_editor(ctx);
        }
        self.show_file_picker(ctx);
        self.show_pdf_import(ctx);
        self.show_journey_map_import(ctx);
        self.show_canvas_browser(ctx);
        if self.document.active().camera != camera || self.document.dark != dark {
            self.storage.changed();
        }
        let result = if let Some(action) = file_action {
            self.handle_file_action(ctx, action)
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
            self.storage
                .autosave(ctx, &self.document, Some(&self.edits));
        }
        self.show_file_error(ctx);
        self.show_file_open(ctx);
        self.handle_close(ctx);
    }
}

impl eframe::App for NotesGraph {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.host.append_platform_events(ctx.zoom_factor(), input);
        if !self.storage.history_is_loading() && self.history_load_error.is_none() {
            self.paste_keys.observe(input, self.menu_text_paste);
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        {
            let _timing = notesgraph_profiling::time_scope!("application frame");
            self.update_frame(ctx, frame);
        }
        notesgraph_profiling::report_if_due();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.timelapse = None;
        self.finish_inline_note(Palette::new(self.document.dark).ink);
        self.selection.cancel_move(self.document.active_mut());
        if !matches!(self.close_state, CloseState::Discarding | CloseState::Ready)
            && self.history_load_error.is_none()
        {
            match self.storage.wait_for_history() {
                Ok(Some(history)) => self.edits = history,
                Ok(None) => {}
                Err(error) => self.history_load_error = Some(error.to_string()),
            }
        }
        if !matches!(self.close_state, CloseState::Discarding | CloseState::Ready)
            && self.history_load_error.is_none()
            && !self.storage.flush(&self.document, Some(&self.edits))
            && let Some(error) = &self.storage.error
        {
            eprintln!("{error}");
        }
        if let Err(error) = self.storage.remember_last_file() {
            eprintln!("NotesGraph : impossible de mémoriser le dernier tableau. {error}");
        }
    }
}

impl NotesGraph {
    pub(super) fn ink_color(&self) -> Option<Color32> {
        self.ink
            .map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a))
    }

    pub(super) fn controls_available(&self) -> bool {
        !self.modal_open()
            && self.inline_note.is_none()
            && !self.selection.is_dragging()
            && self.pointer_gesture.is_idle()
            && !self.zoom_drag.is_dragging()
            && self.ocr_workflow.is_idle()
    }

    pub(super) fn modal_open(&self) -> bool {
        self.modal_state() != ModalState::None
    }

    pub(super) fn modal_state(&self) -> ModalState {
        if self.storage.history_is_loading() || self.history_load_error.is_some() {
            ModalState::HistoryLoading
        } else if self.close_state == CloseState::SaveFailed {
            ModalState::SaveError
        } else if self.file_error.is_some() {
            ModalState::FileError
        } else if self.history_graph.is_some() {
            ModalState::HistoryGraph
        } else if self.file_picker.is_some() {
            ModalState::FilePicker
        } else if self.timelapse.is_some() {
            ModalState::Timelapse
        } else if self.editor.is_some() {
            ModalState::Editor
        } else if self.settings.is_some() {
            ModalState::Settings
        } else if self.pen_presets.is_editing() {
            ModalState::PenPresets
        } else if self.image_editor.is_some() {
            ModalState::ImageEditor
        } else if self.link_editor.is_some() {
            ModalState::LinkEditor
        } else if self.browser.is_some() {
            ModalState::CanvasBrowser
        } else if self.waypoint_editor.is_some() {
            ModalState::WaypointEditor
        } else if matches!(self.ocr_workflow, OcrWorkflow::Recognizing { .. }) {
            ModalState::Ocr
        } else if self.opening_file.is_some() {
            ModalState::OpeningFile
        } else if self.pdf_import.is_some() {
            ModalState::PdfImport
        } else if self.journey_map_import.is_some() {
            ModalState::JourneyMapImport
        } else {
            ModalState::None
        }
    }
}
