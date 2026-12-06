use eframe::egui::{self, Context, Id, Key, Modal, Modifiers, Pos2, TextEdit};

use crate::items::NoteKind;

pub enum EditorAction {
    Pending,
    Cancel,
    Save,
}

pub struct NoteEditor {
    pub index: Option<usize>,
    pub position: Pos2,
    pub source: String,
    pub kind: NoteKind,
    pub error: Option<String>,
    autofocus: bool,
}

impl NoteEditor {
    pub fn new(index: Option<usize>, position: Pos2, source: String, kind: NoteKind) -> Self {
        Self {
            index,
            position,
            source,
            kind,
            error: None,
            autofocus: true,
        }
    }

    pub fn show(&mut self, ctx: &Context) -> EditorAction {
        let confirm = ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Enter));
        let dialog = Modal::new(Id::new("note_editor")).show(ctx, |ui| {
            ui.set_width(410.0);
            let formula = self.kind == NoteKind::Latex;
            ui.heading(match (formula, self.index.is_some()) {
                (false, false) => "Nouvelle note",
                (false, true) => "Modifier la note",
                (true, false) => "Nouvelle formule LaTeX",
                (true, true) => "Modifier la formule LaTeX",
            });
            ui.add_space(8.0);
            let mut field = TextEdit::multiline(&mut self.source)
                .desired_width(f32::INFINITY)
                .desired_rows(6);
            field = if formula {
                field
                    .code_editor()
                    .char_limit(4096)
                    .hint_text(r"\frac{1}{2} + \sqrt{x}")
            } else {
                field.hint_text("Écrivez votre note…")
            };
            let input = ui.add(field);
            if input.changed() {
                self.error = None;
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if std::mem::take(&mut self.autofocus) {
                input.request_focus();
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let save =
                    ui.add_enabled(!self.source.trim().is_empty(), egui::Button::new("Valider"));
                if save.clicked() || (save.enabled() && confirm) {
                    EditorAction::Save
                } else if ui.button("Annuler").clicked() {
                    EditorAction::Cancel
                } else {
                    EditorAction::Pending
                }
            })
            .inner
        });

        if dialog.should_close() {
            EditorAction::Cancel
        } else {
            dialog.inner
        }
    }
}
