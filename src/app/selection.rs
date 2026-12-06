use std::collections::BTreeSet;

use eframe::egui::{
    Color32, CursorIcon, Key, Painter, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Ui,
};

use crate::{
    app::theme::ACCENT,
    board::{
        camera::Camera,
        items::{Item, ItemGeometry, ItemPosition},
    },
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
        origins: Option<Vec<(usize, ItemPosition)>>,
    },
    Area {
        start: Pos2,
        end: Pos2,
        additive: bool,
    },
}

pub enum SelectionEdit {
    Move(Vec<(usize, ItemPosition)>),
    Delete(Vec<usize>),
}

impl Selection {
    pub fn clear(&mut self) {
        self.indices.clear();
        self.drag = None;
    }

    pub fn len(&self) -> usize {
        self.indices.len()
    }

    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.indices.iter().copied()
    }

    pub fn select(&mut self, indices: std::ops::Range<usize>) {
        self.indices = indices.collect();
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn is_moving(&self) -> bool {
        matches!(
            self.drag,
            Some(Drag::Move {
                origins: Some(_),
                ..
            })
        )
    }

    pub fn cancel_move(&mut self, items: &mut [Item]) {
        if let Some(Drag::Move {
            origins: Some(origins),
            ..
        }) = self.drag.take()
        {
            for (index, mut original) in origins {
                items[index].swap_position(&mut original);
            }
        }
    }

    pub fn edit(&mut self, ui: &Ui, camera: &Camera, items: &mut [Item]) -> Option<SelectionEdit> {
        ui.input(|input| {
            if input.key_pressed(Key::Escape) {
                self.cancel_move(items);
                self.clear();
                return None;
            }
            if !input.focused {
                self.cancel_move(items);
                return None;
            }

            if let Some(Drag::Move {
                start,
                last,
                origins,
            }) = &mut self.drag
            {
                if let Some(position) = input.pointer.interact_pos()
                    && position != *last
                    && (origins.is_some() || start.distance(position) >= DRAG_THRESHOLD)
                {
                    let origins = origins.get_or_insert_with(|| {
                        self.indices
                            .iter()
                            .map(|&index| (index, items[index].position()))
                            .collect()
                    });
                    let delta = camera.zoom.world_delta(position - *start);
                    for (index, origin) in origins {
                        items[*index].move_from(origin, &delta);
                    }
                    *last = position;
                }
                if !input.pointer.button_down(PointerButton::Primary)
                    && let Some(Drag::Move {
                        start,
                        last,
                        origins: Some(origins),
                    }) = self.drag.take()
                    && last != start
                {
                    return Some(SelectionEdit::Move(origins));
                }
                return None;
            }

            if self.drag.is_none()
                && !self.indices.is_empty()
                && (input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace))
            {
                return Some(SelectionEdit::Delete(
                    std::mem::take(&mut self.indices).into_iter().collect(),
                ));
            }
            None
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
                origins: None,
            });
        } else if !additive
            && self.indices.len() > 1
            && self.bounds(geometry).expand(4.0).contains(position)
        {
            self.drag = Some(Drag::Move {
                start: position,
                last: position,
                origins: None,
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
            if geometry[index].bounds.is_negative() {
                continue;
            }
            painter.rect_stroke(
                geometry[index].bounds.expand(3.0),
                4.0,
                stroke,
                StrokeKind::Outside,
            );
        }
        if self.indices.len() > 1 && !self.bounds(geometry).is_negative() {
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
