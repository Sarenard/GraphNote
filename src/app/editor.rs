use eframe::egui::{
    self, Color32, Context, Event, Id, Key, KeyboardShortcut, Modal, Modifiers, TextEdit, Ui,
};

use crate::board::{
    camera::Zoom,
    coordinates::WorldPoint,
    items::{Alignment, NoteColor, NoteKind, NoteStyle, TextNote},
};

use super::size_control::{POSITIVE_SIZE, size_control};

pub enum EditorAction {
    Pending,
    Cancel,
    Save,
}

pub(super) const NOTE_NEWLINE: KeyboardShortcut =
    KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter);

pub(super) fn consume_note_confirmation(ctx: &Context) -> bool {
    ctx.input_mut(|input| {
        let count = input.events.len();
        input.events.retain(|event| {
            !matches!(
                event,
                Event::Key { key: Key::Enter, pressed: true, modifiers, .. }
                    if modifiers.matches_exact(Modifiers::NONE)
                        || modifiers.matches_exact(Modifiers::COMMAND)
            )
        });
        input.events.len() != count
    })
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
        let confirm = consume_note_confirmation(ctx);
        let dialog = Modal::new(Id::new("note_editor")).show(ctx, |ui| {
            ui.set_width(410.0);
            ui.heading(if self.index.is_some() {
                "Modifier la note"
            } else {
                "Nouvelle note"
            });
            ui.horizontal(|ui| {
                let plain = ui.selectable_value(&mut self.kind, NoteKind::Text, "Texte");
                let latex = ui.selectable_value(&mut self.kind, NoteKind::Latex, "LaTeX");
                if plain.changed() || latex.changed() {
                    self.error = None;
                }
            });
            ui.add_space(8.0);
            let formula = self.kind == NoteKind::Latex;
            let mut field = TextEdit::multiline(&mut self.source)
                .return_key(NOTE_NEWLINE)
                .desired_width(f32::INFINITY)
                .desired_rows(6);
            field = if formula {
                field
                    .code_editor()
                    .char_limit(crate::board::formula::MAX_SOURCE_CHARS)
                    .hint_text(r"Coucou $1+1=2$ ou \frac{1}{2}")
            } else {
                field.hint_text("Écrivez votre note…")
            };
            let input = ui.add(field);
            if input.changed() {
                self.error = None;
            }
            if formula
                && !self.source.trim().is_empty()
                && ui.button("Copier le code LaTeX").clicked()
            {
                ctx.copy_text(self.source.clone());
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
            size_control(ui, &mut self.style.font_size, POSITIVE_SIZE, "", "");
            ui.end_row();
            ui.label("Dimensions minimales");
            ui.horizontal(|ui| {
                size_control(ui, &mut self.style.min_width, 0.0..=f32::MAX, "L ", "");
                size_control(ui, &mut self.style.min_height, 0.0..=f32::MAX, "H ", "");
            });
            ui.end_row();
            ui.label("Retour à la ligne");
            ui.checkbox(&mut self.style.wrap_to_width, "À la largeur choisie");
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
            ui.label("Couleur du texte");
            color_picker(ui, &mut self.style.color, ui.visuals().text_color());
            ui.end_row();
            if !self.style.without_box {
                ui.label("Couleur du fond");
                color_picker(ui, &mut self.style.background, ui.visuals().panel_fill);
                ui.end_row();
            }
        });
    }
}

fn color_picker(ui: &mut Ui, color: &mut Option<NoteColor>, fallback: Color32) {
    ui.horizontal(|ui| {
        let mut rgba = color.map_or_else(|| fallback.to_srgba_unmultiplied(), NoteColor::rgba);
        let mut sample = rgba;
        let mut changed = ui
            .color_edit_button_srgba_unmultiplied(&mut sample)
            .changed();
        if changed {
            if sample[3] == 0 {
                sample[..3].copy_from_slice(&rgba[..3]);
            }
            rgba = sample;
        }
        for (channel, label) in rgba.iter_mut().zip(["R ", "V ", "B ", "A "]) {
            changed |= ui
                .add(egui::DragValue::new(channel).prefix(label).range(0..=255))
                .changed();
        }
        if changed {
            *color = Some(NoteColor::from_rgba(rgba));
        }
        if ui.selectable_label(color.is_none(), "Auto").clicked() {
            *color = None;
        }
    });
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
