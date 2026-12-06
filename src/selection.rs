use std::collections::BTreeSet;

use eframe::egui::{
    Color32, CursorIcon, Key, Painter, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Ui,
};

use crate::{
    canvas::Camera,
    items::{ACCENT, Item, ItemGeometry},
};

const DRAG_THRESHOLD: f32 = 3.0;

#[derive(Default)]
pub struct Selection {
    indices: BTreeSet<usize>,
    drag: Option<Drag>,
}

enum Drag {
    Move {
        start: Pos2,
        last: Pos2,
    },
    Area {
        start: Pos2,
        end: Pos2,
        additive: bool,
    },
}

impl Selection {
    pub fn clear(&mut self) {
        self.indices.clear();
        self.drag = None;
    }

    pub fn len(&self) -> usize {
        self.indices.len()
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn translate(&mut self, ui: &Ui, camera: Camera, items: &mut Vec<Item>) -> bool {
        ui.input(|input| {
            if input.key_pressed(Key::Escape) {
                let mut changed = false;
                if let Some(Drag::Move { start, last }) = self.drag
                    && start != last
                {
                    for &index in &self.indices {
                        items[index].translate((start - last) / camera.zoom);
                    }
                    changed = true;
                }
                self.clear();
                return changed;
            }
            if !input.focused {
                self.drag = None;
                return false;
            }
            if let Some(Drag::Move { start, last }) = &mut self.drag
                && let Some(position) = input.pointer.interact_pos()
                && position != *last
                && (*start != *last || start.distance(position) >= DRAG_THRESHOLD)
            {
                let delta = (position - *last) / camera.zoom;
                for &index in &self.indices {
                    items[index].translate(delta);
                }
                *last = position;
                return true;
            }
            if self.drag.is_none()
                && !self.indices.is_empty()
                && (input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace))
            {
                let mut index = 0;
                items.retain(|_| {
                    let keep = !self.indices.contains(&index);
                    index += 1;
                    keep
                });
                self.clear();
                return true;
            }
            false
        })
    }

    pub fn update(&mut self, ui: &Ui, response: &Response, geometry: &[ItemGeometry]) {
        ui.input(|input| {
            if !input.focused || input.key_pressed(Key::Escape) {
                return;
            }
            let pointer = &input.pointer;
            if self.drag.is_none()
                && response.contains_pointer()
                && pointer.primary_pressed()
                && let Some(position) = pointer.press_origin().or_else(|| pointer.interact_pos())
                && response.rect.contains(position)
            {
                self.begin(position, input.modifiers.shift, geometry);
            }

            if let Some(Drag::Area { end, .. }) = &mut self.drag
                && let Some(position) = pointer.interact_pos()
            {
                *end = position;
            }

            if !pointer.button_down(PointerButton::Primary)
                && let Some(Drag::Area {
                    start,
                    end,
                    additive,
                }) = self.drag.take()
            {
                if !additive {
                    self.indices.clear();
                }
                if start.distance(end) >= DRAG_THRESHOLD {
                    let area = Rect::from_two_pos(start, end);
                    self.indices.extend(
                        geometry
                            .iter()
                            .enumerate()
                            .filter(|(_, item)| item.intersects(area))
                            .map(|(index, _)| index),
                    );
                }
            }
        });

        if matches!(self.drag, Some(Drag::Move { .. })) {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    fn begin(&mut self, position: Pos2, additive: bool, geometry: &[ItemGeometry]) {
        if let Some(index) = hit_test(geometry, position) {
            if additive && self.indices.remove(&index) {
                return;
            }
            if !additive && !self.indices.contains(&index) {
                self.indices.clear();
            }
            self.indices.insert(index);
            self.drag = Some(Drag::Move {
                start: position,
                last: position,
            });
        } else if !additive
            && self.indices.len() > 1
            && self.bounds(geometry).expand(4.0).contains(position)
        {
            self.drag = Some(Drag::Move {
                start: position,
                last: position,
            });
        } else {
            self.drag = Some(Drag::Area {
                start: position,
                end: position,
                additive,
            });
        }
    }

    fn bounds(&self, geometry: &[ItemGeometry]) -> Rect {
        self.indices.iter().fold(Rect::NOTHING, |bounds, &index| {
            bounds.union(geometry[index].bounds)
        })
    }

    pub fn paint(&self, painter: &Painter, geometry: &[ItemGeometry]) {
        let stroke = Stroke::new(1.0_f32, ACCENT);
        for &index in &self.indices {
            painter.rect_stroke(
                geometry[index].bounds.expand(3.0),
                4.0,
                stroke,
                StrokeKind::Outside,
            );
        }
        if self.indices.len() > 1 {
            let outer = Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.55));
            painter.rect_stroke(
                self.bounds(geometry).expand(7.0),
                4.0,
                outer,
                StrokeKind::Outside,
            );
        }
        if let Some(Drag::Area { start, end, .. }) = self.drag
            && start.distance(end) >= DRAG_THRESHOLD
        {
            painter.rect(
                Rect::from_two_pos(start, end),
                2.0,
                Color32::from_rgba_unmultiplied(79, 156, 133, 34),
                stroke,
                StrokeKind::Inside,
            );
        }
    }
}

pub fn hit_test(geometry: &[ItemGeometry], position: Pos2) -> Option<usize> {
    geometry.iter().rposition(|item| item.contains(position))
}
