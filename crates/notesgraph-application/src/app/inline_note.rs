use egui::{
    Align, Color32, Event, FontId, Id, ImeEvent, Key, Layout, Margin, Modifiers, Rect, Response,
    ScrollArea, TextBuffer, TextEdit, Ui, UiBuilder, Vec2, text::LayoutJob,
};

use crate::board::{
    camera::{Camera, Zoom},
    coordinates::WorldPoint,
    items::{Item, NoteStyle, TextNote},
};

use super::{
    NotesGraph, Tool,
    editor::{NOTE_NEWLINE, consume_note_confirmation},
    theme::Palette,
};

pub(super) struct InlineNote {
    position: WorldPoint,
    scale: Zoom,
    style: NoteStyle,
    source: String,
    error: Option<String>,
}

fn field_id() -> Id {
    Id::new("canvas_inline_note")
}

fn editor_size(style: NoteStyle) -> Vec2 {
    Vec2::new(style.min_width, style.min_height).max(Vec2::new(32.0, 24.0))
}

impl NotesGraph {
    pub(super) fn start_inline_note(&mut self, ui: &Ui, canvas: &Response, menu_was_open: bool) {
        if !self.controls_available()
            || self.navigation.is_some()
            || menu_was_open
            || egui::Popup::is_any_open(ui.ctx())
            || ui.memory(|memory| memory.focused().is_some_and(|id| id != canvas.id))
        {
            return;
        }
        let starts_typing = ui.input(|input| {
            input.focused
                && !input.pointer.any_down()
                && !input.pointer.any_pressed()
                && input.events.iter().any(|event| match event {
                    Event::Text(text)
                    | Event::Ime(ImeEvent::Preedit(text) | ImeEvent::Commit(text)) => text
                        .chars()
                        .any(|character| !character.is_whitespace() && !character.is_control()),
                    _ => false,
                })
        });
        if !starts_typing {
            return;
        }

        let style = self.insertion_note_style();
        let room = canvas.rect.shrink(8.0);
        let min_size = editor_size(style);
        if room.width() < min_size.x || room.height() < min_size.y {
            return;
        }
        let pointer = ui
            .ctx()
            .pointer_hover_pos()
            .filter(|&p| canvas.rect.contains(p))
            .unwrap_or_else(|| canvas.rect.center());
        let at = Rect::from_min_max(room.min, room.max - min_size).clamp(pointer);
        let camera = &self.document.active().camera;
        self.inline_note = Some(InlineNote {
            position: camera.to_world(at, canvas.rect),
            scale: camera.zoom,
            style,
            source: String::new(),
            error: None,
        });
        self.selection.clear();
        ui.ctx()
            .data_mut(|data| data.remove::<egui::text_edit::TextEditState>(field_id()));
        ui.memory_mut(|memory| memory.request_focus(field_id()));
    }

    pub(super) fn show_inline_note(&mut self, ui: &mut Ui, camera: &Camera, palette: Palette) {
        let Some(draft) = &mut self.inline_note else {
            return;
        };
        let cancel = ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if cancel {
            self.inline_note = None;
            ui.memory_mut(|memory| memory.surrender_focus(field_id()));
            ui.ctx().request_repaint();
            return;
        }
        let confirm = consume_note_confirmation(ui.ctx());
        let room = self.viewport.shrink(8.0);
        let min_size = editor_size(draft.style);
        let at = camera.to_screen(&draft.position, self.viewport);
        let at = Rect::from_min_max(room.min, (room.max - min_size).max(room.min)).clamp(at);
        let area = Rect::from_min_max(at, room.max);
        if !area.is_positive() {
            return;
        }
        let mut editor = ui.new_child(
            UiBuilder::new()
                .id_salt("inline-note")
                .max_rect(area)
                .layout(Layout::top_down(Align::Min)),
        );
        editor.set_clip_rect(self.viewport);
        let font = FontId::proportional(draft.style.font_size);
        let ink = draft.style.color.map_or(palette.ink, |color| {
            let [r, g, b, a] = color.rgba();
            egui::Color32::from_rgba_unmultiplied(r, g, b, a)
        });
        let padding = draft.style.padding();
        let wrap = 512.0_f32.min(area.width() - 2.0 * padding).max(24.0);
        let mut layout = |ui: &Ui, buffer: &dyn TextBuffer, _: f32| {
            let job = LayoutJob::simple(buffer.as_str().to_owned(), font.clone(), ink, wrap);
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let field = ScrollArea::vertical()
            .max_height(area.height())
            .auto_shrink([true, true])
            .show(&mut editor, |ui| {
                ui.add(
                    TextEdit::multiline(&mut draft.source)
                        .id(field_id())
                        .return_key(NOTE_NEWLINE)
                        .desired_rows(1)
                        .desired_width(min_size.x - 2.0 * padding)
                        .min_size(min_size)
                        .margin(Margin::same(padding as i8))
                        .frame(!draft.style.without_box)
                        .background_color(palette.chrome)
                        .layouter(&mut layout)
                        .font(font.clone())
                        .horizontal_align(draft.style.horizontal.egui())
                        .vertical_align(draft.style.vertical.egui())
                        .text_color(ink),
                )
            });
        if field.inner.changed() {
            draft.error = None;
            ui.ctx().request_repaint();
        }
        if let Some(error) = &draft.error {
            editor.colored_label(editor.visuals().error_fg_color, error);
        }
        let clicked_outside = field.inner.clicked_elsewhere()
            && !field
                .inner_rect
                .contains(ui.input(|input| input.pointer.interact_pos()).unwrap_or(at));
        if confirm || clicked_outside || field.inner.lost_focus() {
            if self.finish_inline_note(palette.ink) {
                ui.memory_mut(|memory| memory.surrender_focus(field_id()));
            } else {
                ui.memory_mut(|memory| memory.request_focus(field_id()));
            }
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn finish_inline_note(&mut self, ink: Color32) -> bool {
        let Some(draft) = &self.inline_note else {
            return true;
        };
        if draft.source.trim().is_empty() {
            self.inline_note = None;
            return true;
        }
        let kind = self.insertion_note_kind(&draft.source);
        let mut note = TextNote::new(draft.position.clone(), draft.source.clone(), kind);
        note.scale = draft.scale;
        note.style = draft.style;
        if let Err(error) = note.prepare_formula(ink) {
            self.inline_note.as_mut().expect("brouillon ouvert").error = Some(error);
            return false;
        }
        self.inline_note = None;
        let index = self.document.active().items().len();
        let boxed = !note.style.without_box;
        self.edits
            .put_item(&mut self.document, None, Item::Note(note));
        self.storage.changed();
        if self.tool == Tool::Select && boxed {
            self.selection.select(index..index + 1);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, PointerButton, Pos2, RawInput};

    use crate::{
        board::items::NoteKind,
        document::{Document, storage::Storage},
    };

    #[test]
    fn typing_creates_an_inline_draft_and_saves_it_as_one_undoable_note() {
        let directory = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
        let ctx = Context::default();
        let mut app = NotesGraph::new(&ctx, storage, document);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 500.0));
        let at = egui::pos2(210.0, 160.0);
        let key = |key, modifiers| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let run = |app: &mut NotesGraph, events, modifiers| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    modifiers,
                    ..RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            app.show_canvas(ui, Palette::new(false), false);
                        });
                },
            );
        };
        let click = |at, pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(&mut app, vec![], Modifiers::NONE);
        run(
            &mut app,
            vec![Event::PointerMoved(at), click(at, true), click(at, false)],
            Modifiers::NONE,
        );
        run(&mut app, vec![Event::Text(" ".into())], Modifiers::NONE);
        assert!(app.inline_note.is_none());
        run(
            &mut app,
            vec![Event::Text("Écrire".into())],
            Modifiers::NONE,
        );
        let draft = app.inline_note.as_ref().unwrap();
        assert_eq!(draft.source, "Écrire");
        assert!(draft.style.without_box);
        assert_eq!(
            draft.position,
            app.document.active().camera.to_world(at, app.viewport)
        );
        assert!(app.editor.is_none() && app.document.active().items().is_empty());

        run(
            &mut app,
            vec![key(Key::Enter, Modifiers::SHIFT), Event::Text("ici".into())],
            Modifiers::SHIFT,
        );
        assert_eq!(app.inline_note.as_ref().unwrap().source, "Écrire\nici");
        run(
            &mut app,
            vec![key(Key::Enter, Modifiers::NONE)],
            Modifiers::NONE,
        );
        assert!(app.inline_note.is_none());
        let [Item::Note(note)] = app.document.active().items() else {
            panic!("note attendue")
        };
        assert_eq!(note.source, "Écrire\nici");
        assert!(note.style.without_box);
        assert!(app.edits.undo(&mut app.document));
        app.selection.clear();
        assert!(app.document.active().items().is_empty());

        run(
            &mut app,
            vec![Event::Text("Annuler".into())],
            Modifiers::NONE,
        );
        run(
            &mut app,
            vec![key(Key::Escape, Modifiers::NONE)],
            Modifiers::NONE,
        );
        assert!(app.inline_note.is_none() && app.document.active().items().is_empty());
        app.new_notes_without_box = false;
        run(
            &mut app,
            vec![Event::Ime(ImeEvent::Commit("été".into()))],
            Modifiers::NONE,
        );
        let outside = egui::pos2(100.0, 90.0);
        run(
            &mut app,
            vec![Event::PointerMoved(outside), click(outside, true)],
            Modifiers::NONE,
        );
        run(&mut app, vec![click(outside, false)], Modifiers::NONE);
        let [Item::Note(note)] = app.document.active().items() else {
            panic!("note attendue")
        };
        assert_eq!(note.source, "été");
        assert!(!note.style.without_box);

        app.preferences.writing = NoteKind::Latex;
        app.selection.clear();
        run(
            &mut app,
            vec![Event::Text(r"\(\sqrt{".into())],
            Modifiers::NONE,
        );
        run(
            &mut app,
            vec![key(Key::Enter, Modifiers::NONE)],
            Modifiers::NONE,
        );
        let draft = app.inline_note.as_ref().unwrap();
        assert_eq!(draft.source, r"\(\sqrt{");
        assert!(draft.error.is_some());
        assert_eq!(app.document.active().items().len(), 1);
        run(&mut app, vec![Event::Text(r"x}\)".into())], Modifiers::NONE);
        run(
            &mut app,
            vec![key(Key::Enter, Modifiers::NONE)],
            Modifiers::NONE,
        );
        let Item::Note(note) = &app.document.active().items()[1] else {
            panic!("formule attendue")
        };
        assert_eq!(note.source, r"\(\sqrt{x}\)");
        assert!(note.kind == NoteKind::Latex && note.has_layout());

        app.preferences.writing = NoteKind::Text;
        app.selection.clear();
        run(
            &mut app,
            vec![Event::Text(r"\sqrt{x}".into())],
            Modifiers::NONE,
        );
        run(
            &mut app,
            vec![key(Key::Enter, Modifiers::NONE)],
            Modifiers::NONE,
        );
        let Item::Note(note) = &app.document.active().items()[2] else {
            panic!("texte attendu")
        };
        assert!(note.kind == NoteKind::Text);
    }
}
