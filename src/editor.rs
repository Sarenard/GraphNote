use eframe::egui::{self, Context, Id, Key, Modal, Modifiers, Pos2, TextEdit};

pub enum EditorAction {
    Pending,
    Cancel,
    Save,
}

pub struct NoteEditor {
    pub index: Option<usize>,
    pub position: Pos2,
    pub source: String,
    autofocus: bool,
}

impl NoteEditor {
    pub fn new(index: Option<usize>, position: Pos2, source: String) -> Self {
        Self {
            index,
            position,
            source,
            autofocus: true,
        }
    }

    pub fn show(&mut self, ctx: &Context) -> EditorAction {
        let confirm = ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Enter));
        let dialog = Modal::new(Id::new("note_editor")).show(ctx, |ui| {
            ui.set_width(410.0);
            ui.heading(if self.index.is_some() {
                "Modifier la note"
            } else {
                "Nouvelle note"
            });
            ui.add_space(8.0);
            let input = ui.add(
                TextEdit::multiline(&mut self.source)
                    .desired_width(f32::INFINITY)
                    .desired_rows(6)
                    .hint_text("Écrivez votre note…"),
            );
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
