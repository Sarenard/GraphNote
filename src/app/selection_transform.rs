use std::f64::consts::PI;

use egui::{
    Color32, CursorIcon, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, emath::Rot2, vec2,
};

use crate::{
    board::{camera::Camera, items::Item},
    document::Board,
};

use super::theme::ACCENT;

const HANDLE: f32 = 6.0;
const HIT_RADIUS: f32 = 12.0;

#[derive(Clone, Copy)]
pub(super) enum Handle {
    Rotate,
    Scale,
}

impl Handle {
    pub(super) fn cursor(self) -> CursorIcon {
        match self {
            Self::Rotate => CursorIcon::Grab,
            Self::Scale => CursorIcon::ResizeNwSe,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Handles {
    pub(super) pivot: Pos2,
    frame: Rect,
    rotate: Pos2,
    scale: Pos2,
}

impl Handles {
    pub(super) fn new(bounds: Rect, viewport: Rect) -> Option<Self> {
        let usable = viewport.shrink(HIT_RADIUS);
        if !bounds.intersects(viewport) || !usable.is_positive() {
            return None;
        }
        let pivot = bounds.center();
        let frame = Rect::from_center_size(pivot, bounds.size().max(Vec2::splat(18.0)))
            .expand(5.0)
            .intersect(usable);
        if frame.is_negative() {
            return None;
        }
        let rotate = usable.clamp(frame.center_top() - vec2(0.0, 22.0));
        Some(Self {
            frame,
            pivot,
            rotate,
            scale: frame.right_bottom(),
        })
    }

    pub(super) fn hit(self, point: Pos2) -> Option<Handle> {
        if self.rotate.distance(point) <= HIT_RADIUS {
            Some(Handle::Rotate)
        } else if self.scale.distance(point) <= HIT_RADIUS {
            Some(Handle::Scale)
        } else {
            None
        }
    }

    pub(super) fn paint(self, painter: &Painter, delta: (f64, f64)) {
        let rotation = Rot2::from_angle(delta.0 as f32);
        let map = |point: Pos2| self.pivot + rotation * ((point - self.pivot) * delta.1 as f32);
        let stroke = Stroke::new(1.0_f32, ACCENT);
        let frame = [
            self.frame.left_top(),
            self.frame.right_top(),
            self.frame.right_bottom(),
            self.frame.left_bottom(),
        ]
        .map(map);
        painter.add(Shape::closed_line(frame.to_vec(), stroke));
        painter.line_segment([map(self.frame.center_top()), map(self.rotate)], stroke);
        painter.circle(
            map(self.rotate),
            HANDLE,
            ACCENT,
            Stroke::new(1.0_f32, Color32::WHITE),
        );
        painter.rect(
            Rect::from_center_size(map(self.scale), Vec2::splat(HANDLE * 2.0)),
            1.0,
            ACCENT,
            Stroke::new(1.0_f32, Color32::WHITE),
            StrokeKind::Inside,
        );
        if painter.clip_rect().contains(self.pivot) {
            painter.line_segment(
                [self.pivot - vec2(4.0, 0.0), self.pivot + vec2(4.0, 0.0)],
                stroke,
            );
            painter.line_segment(
                [self.pivot - vec2(0.0, 4.0), self.pivot + vec2(0.0, 4.0)],
                stroke,
            );
        }
    }
}

pub(super) struct TransformDrag {
    pub(super) handles: Handles,
    handle: Handle,
    start: Pos2,
    pub(super) delta: (f64, f64),
    pub(super) originals: Option<Vec<(usize, Item)>>,
}

impl TransformDrag {
    pub(super) fn new(handles: Handles, handle: Handle, start: Pos2) -> Self {
        Self {
            handles,
            handle,
            start,
            delta: (0.0, 1.0),
            originals: None,
        }
    }

    pub(super) fn update(
        &mut self,
        pointer: Pos2,
        snap: bool,
        camera: &Camera,
        viewport: Rect,
        board: &mut Board,
        indices: impl Iterator<Item = usize>,
    ) {
        let start = self.start - self.handles.pivot;
        let end = pointer - self.handles.pivot;
        let delta = if pointer == self.start {
            (0.0, 1.0)
        } else {
            match self.handle {
                Handle::Rotate => {
                    let angle = f64::from(end.y).atan2(f64::from(end.x))
                        - f64::from(start.y).atan2(f64::from(start.x));
                    let increment = PI / 12.0;
                    let angle = if snap {
                        (angle / increment).round() * increment
                    } else {
                        angle
                    };
                    (angle, 1.0)
                }
                Handle::Scale => (
                    0.0,
                    f64::from(end.length() / start.length().max(f32::EPSILON)).clamp(0.01, 1_000.0),
                ),
            }
        };
        if delta == self.delta {
            return;
        }
        if delta == (0.0, 1.0) {
            if let Some(mut originals) = self.originals.take() {
                board.swap_items(&mut originals);
            }
        } else {
            let pivot = camera.to_world(self.handles.pivot, viewport);
            let change = |index, item: &Item| {
                item.transformed(&pivot, delta.0, delta.1)
                    .map(|item| (index, item))
            };
            let changes: Option<Vec<_>> = if let Some(originals) = &self.originals {
                originals
                    .iter()
                    .map(|(index, item)| change(*index, item))
                    .collect()
            } else {
                indices
                    .map(|index| change(index, &board.items()[index]))
                    .collect()
            };
            let Some(mut changes) = changes else { return };
            board.swap_items(&mut changes);
            if self.originals.is_none() {
                self.originals = Some(changes);
            }
        }
        self.delta = delta;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        board::{
            coordinates::WorldPoint,
            items::{Drawing, DrawingPath},
        },
        document::{Document, history::EditHistory},
    };

    #[test]
    fn transform_gestures_keep_the_group_and_undo_each_drag_as_one_edit() {
        let camera = Camera::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.0));
        let mut document = Document::default();
        let mut edits = EditHistory::default();
        edits.append_items(
            &mut document,
            [-20.0, 20.0]
                .into_iter()
                .map(|x| {
                    Item::Drawing(Drawing::new(
                        DrawingPath::Freehand(vec![WorldPoint::from_units(x, 0.0)]),
                        None,
                    ))
                    .with_group(Some(1))
                })
                .collect(),
        );
        let handles = Handles::new(
            Rect::from_center_size(viewport.center(), vec2(44.0, 3.0)),
            viewport,
        )
        .unwrap();
        let mut rotation = TransformDrag::new(handles, Handle::Rotate, handles.rotate);
        let offset = handles.rotate - handles.pivot;
        let end = handles.pivot + vec2(-offset.y, offset.x);
        rotation.update(end, true, &camera, viewport, document.active_mut(), 0..2);
        let id = document.active_id();
        edits.transformed(id, rotation.originals.take().unwrap());
        assert_eq!(
            document.active().items()[1].anchor(),
            &WorldPoint::from_units(0.0, 20.0)
        );

        let mut scaling = TransformDrag::new(handles, Handle::Scale, handles.scale);
        for multiplier in [1.5, 2.0] {
            let end = handles.pivot + (handles.scale - handles.pivot) * multiplier;
            scaling.update(end, false, &camera, viewport, document.active_mut(), 0..2);
        }
        edits.transformed(id, scaling.originals.take().unwrap());
        assert_eq!(
            document.active().items()[1].anchor(),
            &WorldPoint::from_units(0.0, 40.0)
        );
        assert!(edits.undo(&mut document));
        assert_eq!(
            document.active().items()[1].anchor(),
            &WorldPoint::from_units(0.0, 20.0)
        );
        assert!(edits.undo(&mut document));
        assert_eq!(
            document.active().items()[1].anchor(),
            &WorldPoint::from_units(20.0, 0.0)
        );
        assert!(edits.redo(&mut document));
        assert!(edits.redo(&mut document));
        assert!(
            document
                .active()
                .items()
                .iter()
                .all(|item| item.group_id() == Some(1))
        );
        assert_eq!(
            document.active().items()[1].anchor(),
            &WorldPoint::from_units(0.0, 40.0)
        );
    }
}
