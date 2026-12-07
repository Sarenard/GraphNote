use eframe::egui::{self, Color32, Context, Id, Key, Modal, Modifiers, TextEdit, Ui};

use crate::board::{
    camera::Zoom,
    coordinates::WorldPoint,
    items::{Alignment, NoteKind, NoteStyle, TextNote},
};

pub enum EditorAction {
    Pending,
    Cancel,
    Save,
}

pub struct NoteEditor {
    pub index: Option<usize>,
    pub position: WorldPoint,
    pub source: String,
    pub kind: NoteKind,
    pub style: NoteStyle,
    pub scale: Zoom,
    pub error: Option<String>,
    autofocus: bool,
}

impl NoteEditor {
    pub fn new(index: Option<usize>, position: WorldPoint, source: String, kind: NoteKind) -> Self {
        Self {
            index,
            position,
            source,
            kind,
            style: NoteStyle::default(),
            scale: Zoom::default(),
            error: None,
            autofocus: true,
        }
    }

    pub fn edit(index: usize, note: &TextNote) -> Self {
        let mut editor = Self::new(
            Some(index),
            note.position.clone(),
            note.source.clone(),
            note.kind,
        );
        editor.style = note.style;
        editor.scale = note.scale;
        editor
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
                    .hint_text(r"Coucou $1+1=2$ ou \frac{1}{2}")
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
            self.show_style(ui);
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

    fn show_style(&mut self, ui: &mut Ui) {
        egui::Grid::new("note-style").show(ui, |ui| {
            ui.label("Taille du texte");
            ui.add(egui::DragValue::new(&mut self.style.font_size).range(8.0..=f32::MAX));
            ui.end_row();
            ui.label("Dimensions minimales");
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.style.min_width)
                        .prefix("L ")
                        .range(32.0..=f32::MAX),
                );
                ui.add(
                    egui::DragValue::new(&mut self.style.min_height)
                        .prefix("H ")
                        .range(32.0..=f32::MAX),
                );
            });
            ui.end_row();
            ui.label("Alignement");
            ui.horizontal(|ui| {
                alignment(
                    ui,
                    "horizontal",
                    &mut self.style.horizontal,
                    ["Gauche", "Centre", "Droite"],
                );
                alignment(
                    ui,
                    "vertical",
                    &mut self.style.vertical,
                    ["Haut", "Milieu", "Bas"],
                );
            });
            ui.end_row();
            ui.label("Couleur");
            ui.horizontal(|ui| {
                let color = self.style.color.unwrap_or(ui.visuals().text_color());
                let mut rgb = [color.r(), color.g(), color.b()];
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    self.style.color = Some(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                }
                if ui
                    .selectable_label(self.style.color.is_none(), "Automatique")
                    .clicked()
                {
                    self.style.color = None;
                }
            });
            ui.end_row();
        });
    }
}

fn alignment(ui: &mut Ui, id: &str, value: &mut Alignment, names: [&str; 3]) {
    let modes = [Alignment::Start, Alignment::Center, Alignment::End];
    let selected = modes
        .iter()
        .position(|mode| mode == value)
        .unwrap_or_default();
    egui::ComboBox::from_id_salt(id)
        .selected_text(names[selected])
        .show_ui(ui, |ui| {
            for (mode, name) in modes.into_iter().zip(names) {
                ui.selectable_value(value, mode, name);
            }
        });
}
