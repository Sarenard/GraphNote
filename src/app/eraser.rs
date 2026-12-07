use std::collections::BTreeSet;

use egui::{CursorIcon, Event, Key, Painter, PointerButton, Pos2, Response, Stroke, Ui};

use crate::board::items::ItemGeometry;

use super::{NotesGraph, theme::ACCENT};

const RADIUS: f32 = 9.0;

pub(super) struct Eraser {
    last: Pos2,
    hits: BTreeSet<usize>,
}

impl Eraser {
    pub(super) fn hides(&self, index: usize) -> bool {
        self.hits.contains(&index)
    }

    fn sweep(&mut self, end: Pos2, geometry: &[(usize, ItemGeometry)]) {
        self.hits.extend(
            geometry
                .iter()
                .filter(|(_, shape)| shape.touches_segment(self.last, end, RADIUS))
                .map(|(index, _)| *index),
        );
        self.last = end;
    }
}

impl NotesGraph {
    pub(super) fn handle_eraser(
        &mut self,
        ui: &Ui,
        response: &Response,
        painter: &Painter,
        geometry: &[(usize, ItemGeometry)],
    ) {
        if let Some(position) = response.hover_pos() {
            painter.circle_stroke(position, RADIUS, Stroke::new(1.0_f32, ACCENT));
            response.clone().on_hover_cursor(CursorIcon::Crosshair);
        }

        let mut removed = None;
        let changed = ui.input(|input| {
            if !input.focused || input.key_pressed(Key::Escape) {
                return self.eraser.take().is_some();
            }
            let mut changed = false;
            for event in &input.events {
                match *event {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        ..
                    } if response.contains_pointer() && response.rect.contains(pos) => {
                        let mut gesture = Eraser {
                            last: pos,
                            hits: BTreeSet::new(),
                        };
                        gesture.sweep(pos, geometry);
                        self.eraser = Some(gesture);
                        changed = true;
                    }
                    Event::PointerMoved(pos) if let Some(gesture) = &mut self.eraser => {
                        let hits = gesture.hits.len();
                        gesture.sweep(pos, geometry);
                        changed |= hits != gesture.hits.len();
                    }
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        ..
                    } if let Some(mut gesture) = self.eraser.take() => {
                        gesture.sweep(pos, geometry);
                        if !gesture.hits.is_empty() {
                            removed = Some(gesture.hits.into_iter().collect());
                            changed = true;
                        }
                    }
                    Event::PointerGone => changed |= self.eraser.take().is_some(),
                    _ => {}
                }
            }
            changed
        });
        if let Some(removed) = removed {
            self.edits.delete_items(&mut self.document, removed);
            self.storage.changed();
            self.pen_anchor = None;
        }
        if changed {
            ui.ctx().request_repaint();
        }
    }
}
