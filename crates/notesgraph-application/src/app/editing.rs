use std::sync::Arc;

use eframe::egui::{self, Event, Key, Modifiers};

use crate::{
    board::{
        formula::has_latex_syntax,
        items::{ImageBlock, Item, NoteColor, NoteKind, NoteStyle, TextNote},
    },
    document::{CanvasId, clipboard, history::EditHistory},
};

use super::{
    NotesGraph, Tool,
    editor::{EditorAction, NoteEditor},
    file_picker::PickerMode,
    link_editor::LinkAction,
    native_clipboard::{PasteFallback, PasteJob, PasteLocation, PastePoll},
    selection::Selection,
    theme::Palette,
};

#[derive(Clone, Copy)]
pub(super) enum EditAction {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
}

impl EditAction {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Undo => "Annuler",
            Self::Redo => "Rétablir",
            Self::Cut => "Couper",
            Self::Copy => "Copier",
            Self::Paste => "Coller",
        }
    }

    pub(super) fn shortcut(self) -> egui::KeyboardShortcut {
        let key = match self {
            Self::Undo => Key::Z,
            Self::Redo => Key::Y,
            Self::Cut => Key::X,
            Self::Copy => Key::C,
            Self::Paste => Key::V,
        };
        egui::KeyboardShortcut::new(Modifiers::COMMAND, key)
    }

    pub(super) fn available(self, edits: &EditHistory, selection: &Selection) -> bool {
        match self {
            Self::Undo => edits.can_undo(),
            Self::Redo => edits.can_redo(),
            Self::Cut | Self::Copy => selection.len() > 0,
            Self::Paste => true,
        }
    }
}

impl NotesGraph {
    pub(super) fn insertion_note_style(&self) -> NoteStyle {
        NoteStyle {
            color: self.ink.map(NoteColor::from_rgba),
            ..NoteStyle::for_insertion(self.new_notes_without_box)
        }
    }

    pub(super) fn insertion_note_kind(&self, source: &str) -> NoteKind {
        self.tool.note_kind().unwrap_or_else(|| {
            if self.preferences.writing == NoteKind::Latex && has_latex_syntax(source) {
                NoteKind::Latex
            } else {
                NoteKind::Text
            }
        })
    }

    pub(super) fn show_link_editor(&mut self, ctx: &egui::Context) {
        let Some(editor) = &mut self.link_editor else {
            return;
        };
        match editor.show(ctx, &self.document) {
            LinkAction::Pending => {}
            LinkAction::Cancel => self.link_editor = None,
            LinkAction::Browse => {
                if let Err(error) = self.choose_file(ctx, PickerMode::Link) {
                    self.link_editor
                        .as_mut()
                        .expect("éditeur de lien ouvert")
                        .error = Some(error.to_string());
                }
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

    pub(super) fn show_editor(&mut self, ctx: &egui::Context, palette: Palette) {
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
                if let Err(error) = note.prepare_formula(palette.ink) {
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

    pub(super) fn handle_edit_action(&mut self, ctx: &egui::Context, action: EditAction) {
        let active = self.document.active_id();
        let changed = match action {
            EditAction::Undo => self.edits.undo(&mut self.document),
            EditAction::Redo => self.edits.redo(&mut self.document),
            EditAction::Copy | EditAction::Cut => {
                self.copy_selection(ctx, matches!(action, EditAction::Cut));
                return;
            }
            EditAction::Paste => {
                self.start_paste(ctx, PasteFallback::ReadText);
                return;
            }
        };
        if changed {
            self.after_history_change(ctx, active);
        }
    }

    pub(super) fn after_history_change(&mut self, ctx: &egui::Context, previous_canvas: CanvasId) {
        self.paste_job = None;
        self.menu_text_paste = false;
        self.pen_anchor = None;
        self.history.retain(|location| {
            location.file.as_deref() != Some(self.storage.path())
                || self.document.contains(location.id)
        });
        self.storage.changed();
        if self.document.active_id() != previous_canvas {
            self.refresh_canvas(ctx);
        } else {
            self.selection.clear();
            ctx.request_repaint();
        }
    }

    pub(super) fn handle_clipboard_events(&mut self, ctx: &egui::Context) {
        let menu_text = std::mem::take(&mut self.menu_text_paste);
        let image_shortcut = self.paste_keys.take_image_paste();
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
                Event::Paste(text) if menu_text || clipboard::is_selection(&text) => {
                    if let Some(location) = self.paste_location(ctx) {
                        self.paste_text(ctx, text, location);
                    }
                }
                Event::Paste(text) => self.start_paste(ctx, PasteFallback::Text(text)),
                _ => {}
            }
        }
        if image_shortcut {
            self.start_paste(ctx, PasteFallback::None);
        }
    }

    fn paste_location(&self, ctx: &egui::Context) -> Option<PasteLocation> {
        if !self.viewport.is_positive() {
            return None;
        }
        let pointer = ctx
            .pointer_hover_pos()
            .filter(|&point| self.viewport.contains(point))
            .unwrap_or_else(|| self.viewport.center());
        let camera = &self.document.active().camera;
        Some(PasteLocation {
            position: camera.to_world(pointer, self.viewport),
            scale: camera.zoom,
            size_limit: self.viewport.size() * 0.75,
        })
    }

    fn start_paste(&mut self, ctx: &egui::Context, fallback: PasteFallback) {
        if self.paste_job.is_none()
            && let Some(location) = self.paste_location(ctx)
        {
            let host = Arc::clone(&self.host);
            match PasteJob::start(ctx, location, fallback, move || host.read_clipboard_image()) {
                Ok(job) => self.paste_job = Some(job),
                Err(error) => {
                    self.file_error = Some(error.to_string());
                    ctx.request_repaint();
                }
            }
        }
    }

    pub(super) fn poll_paste(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.paste_job else {
            return;
        };
        let PastePoll::Complete(result) = job.poll() else {
            return;
        };
        let job = self.paste_job.take().expect("collage en cours");
        if let Ok(Some(image)) = result {
            let size = image.pixel_size();
            let fit = (job.location.size_limit / size).min_elem().min(1.0);
            let image =
                ImageBlock::new(job.location.position, job.location.scale, size * fit, image);
            self.insert_pasted_items(ctx, vec![Item::Image(image)]);
        } else {
            match job.fallback {
                PasteFallback::Text(text) => self.paste_text(ctx, text, job.location),
                PasteFallback::ReadText => {
                    self.menu_text_paste = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                PasteFallback::None => {
                    if let Err(error) = result {
                        self.file_error = Some(error);
                        ctx.request_repaint();
                    }
                }
            }
        }
    }

    fn paste_text(&mut self, ctx: &egui::Context, text: String, location: PasteLocation) {
        let items = match clipboard::paste(
            &text,
            self.storage.path(),
            &self.document,
            &location.position,
        ) {
            Ok(Some(items)) => items,
            Ok(None) if !text.trim().is_empty() => {
                let kind = self.insertion_note_kind(&text);
                let mut note = TextNote::new(location.position, text, kind);
                note.scale = location.scale;
                note.style = NoteStyle::for_insertion(self.new_notes_without_box);
                if let Err(error) = note.prepare_formula(Palette::new(self.document.dark).ink) {
                    let mut editor = NoteEditor::new(None, note.position, note.source, note.kind);
                    editor.style = note.style;
                    editor.scale = note.scale;
                    editor.error = Some(error);
                    self.editor = Some(editor);
                    ctx.request_repaint();
                    return;
                }
                vec![Item::Note(note)]
            }
            Ok(None) => return,
            Err(error) => {
                self.file_error = Some(error);
                ctx.request_repaint();
                return;
            }
        };
        self.insert_pasted_items(ctx, items);
    }

    fn insert_pasted_items(&mut self, ctx: &egui::Context, items: Vec<Item>) {
        if items.is_empty() {
            return;
        }
        let start = self.document.active().items().len();
        let end = start + items.len();
        self.edits.append_items(&mut self.document, items);
        self.selection.select(start..end);
        self.pen_eraser_cycle.tool_selected(Tool::Select);
        self.tool = Tool::Select;
        self.storage.changed();
        ctx.request_repaint();
    }

    fn copy_selection(&mut self, ctx: &egui::Context, cut: bool) {
        if self.selection.len() == 0 {
            return;
        }
        let items = self
            .selection
            .indices()
            .map(|index| &self.document.active().items()[index])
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
}
