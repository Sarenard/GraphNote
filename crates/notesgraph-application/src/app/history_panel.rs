use egui::{Align, Button, Context, Layout, Margin, ScrollArea, SidePanel, Ui, vec2};

use crate::document::history::{EditHistory, INITIAL_REVISION, RevisionId};

use super::{
    NotesGraph,
    theme::{Palette, chrome},
};

#[derive(Default)]
pub(super) struct HistoryPanel {
    pub(super) open: bool,
    rows: Vec<HistoryRow>,
    row_by_revision: Vec<usize>,
    shown_revision: Option<RevisionId>,
}

#[derive(Clone, Copy)]
struct HistoryRow {
    revision: RevisionId,
    indent: usize,
    fork: bool,
}

impl HistoryPanel {
    pub(super) fn reset(&mut self) {
        self.rows.clear();
        self.row_by_revision.clear();
        self.shown_revision = None;
    }

    fn update_rows(&mut self, edits: &EditHistory) {
        let count = edits.revision_count();
        if self.rows.len() == count {
            return;
        }
        let newest = count - 1;
        if let Some(last) = self.rows.last().copied()
            && self.rows.len() == newest
            && edits.children_of(last.revision) == [newest]
        {
            self.row_by_revision.push(self.rows.len());
            self.rows.push(HistoryRow {
                revision: newest,
                indent: last.indent,
                fork: false,
            });
            return;
        }

        self.rows.clear();
        self.row_by_revision.resize(count, 0);
        let mut pending = vec![HistoryRow {
            revision: INITIAL_REVISION,
            indent: 0,
            fork: false,
        }];
        while let Some(row) = pending.pop() {
            self.row_by_revision[row.revision] = self.rows.len();
            self.rows.push(row);
            let children = edits.children_of(row.revision);
            let fork = children.len() > 1;
            pending.extend(children.iter().rev().map(|&revision| HistoryRow {
                revision,
                indent: row.indent + usize::from(fork),
                fork,
            }));
        }
    }

    fn show(
        &mut self,
        ctx: &Context,
        palette: Palette,
        edits: &EditHistory,
        available: bool,
    ) -> Option<RevisionId> {
        if !self.open {
            self.shown_revision = None;
            return None;
        }
        self.update_rows(edits);
        let current = edits.current();
        let clicked = SidePanel::left("edit_history")
            .default_width(260.0)
            .width_range(180.0..=420.0)
            .frame(chrome(palette, Margin::same(12)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Historique");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button("×")
                            .on_hover_text("Fermer l’historique")
                            .clicked()
                        {
                            self.open = false;
                            self.shown_revision = None;
                        }
                    });
                });
                ui.separator();

                let row_height = ui.spacing().interact_size.y.max(25.0);
                let mut scroll = ScrollArea::vertical().auto_shrink([false, false]);
                if self.open && self.shown_revision != Some(current) {
                    let step = row_height + ui.spacing().item_spacing.y;
                    let top = self.row_by_revision[current] as f32 * step;
                    scroll =
                        scroll.vertical_scroll_offset((top - ui.available_height() * 0.4).max(0.0));
                    self.shown_revision = Some(current);
                }

                scroll
                    .show_rows(ui, row_height, self.rows.len(), |ui, range| {
                        if !available {
                            ui.disable();
                        }
                        let mut clicked = None;
                        for &row in &self.rows[range] {
                            if row.show(ui, edits, row_height, palette) {
                                clicked = Some(row.revision);
                            }
                        }
                        clicked
                    })
                    .inner
            })
            .inner;
        if clicked.is_some() {
            self.shown_revision = clicked;
        }
        clicked
    }
}

impl HistoryRow {
    fn show(self, ui: &mut Ui, edits: &EditHistory, height: f32, palette: Palette) -> bool {
        ui.push_id(self.revision, |ui| {
            ui.horizontal(|ui| {
                let (action, canvas) = edits.describe(self.revision);
                let name = edits.custom_name(self.revision).unwrap_or(action);
                let label = if self.revision == INITIAL_REVISION {
                    name.to_owned()
                } else {
                    format!("{} · {name}", self.revision)
                };
                let indent = (self.indent as f32 * 15.0).min(ui.available_width() * 0.30);
                if self.fork {
                    ui.add_space((indent - 14.0).max(0.0));
                    ui.label(egui::RichText::new("↳").color(palette.muted));
                } else {
                    ui.add_space(indent);
                }
                let response = ui.add_sized(
                    vec2(ui.available_width(), height),
                    Button::selectable(self.revision == edits.current(), &label).truncate(),
                );
                response
                    .on_hover_text(match canvas {
                        Some(canvas) => format!("{label}\n{canvas}"),
                        None => label,
                    })
                    .clicked()
            })
            .inner
        })
        .inner
    }
}

impl NotesGraph {
    pub(super) fn show_history(&mut self, ctx: &Context, palette: Palette) {
        let available = self.controls_available();
        if let Some(revision) = self
            .history_panel
            .show(ctx, palette, &self.edits, available)
        {
            let previous_canvas = self.document.active_id();
            if self.edits.checkout(&mut self.document, revision) {
                self.after_history_change(ctx, previous_canvas);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};

    use crate::{
        board::{
            coordinates::WorldPoint,
            items::{Item, NoteKind, TextNote},
        },
        document::{Document, storage::Storage},
    };

    use super::*;

    #[test]
    fn clicking_a_history_row_restores_that_branch_and_clears_the_selection() {
        let ctx = Context::default();
        let folder = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(folder.path().join("Branches.notesgraph"), &document, false).unwrap();
        let mut app = NotesGraph::new(&ctx, storage, document);
        let note =
            |text: &str| Item::Note(TextNote::new(WorldPoint::ZERO, text.into(), NoteKind::Text));
        app.edits
            .put_item(&mut app.document, None, note("Première"));
        let first = app.edits.current();
        assert!(app.edits.undo(&mut app.document));
        app.edits
            .put_item(&mut app.document, None, note("Deuxième"));
        app.history_panel.open = true;
        app.selection.select(0..1);

        let frame = |app: &mut NotesGraph, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0))),
                    events,
                    ..RawInput::default()
                },
                |ctx| app.show_history(ctx, Palette::new(true)),
            )
        };
        let row = frame(&mut app, Vec::new());
        let target = format!("{first} · Ajout d’une note");
        let position = row
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Text(text) if text.galley.text() == target => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("ligne de la première branche");
        let button = |pressed| Event::PointerButton {
            pos: position,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut app, vec![Event::PointerMoved(position), button(true)]);
        frame(&mut app, vec![button(false)]);
        assert_eq!(app.edits.current(), first);
        assert!(
            matches!(app.document.active().items(), [Item::Note(note)] if note.source == "Première")
        );
        assert_eq!(app.selection.len(), 0);
    }
}
