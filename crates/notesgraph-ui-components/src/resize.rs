use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

use egui::{Color32, CursorIcon, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::{
    board::items::{Item, ResizeFrame},
    document::Board,
};

use super::theme::ACCENT;

const SIZE: f32 = 8.0;
const HIT_RADIUS: f32 = 9.0;

#[derive(Clone, Copy)]
pub enum ResizeHandle {
    Corner,
    Width,
    Height,
}

impl ResizeHandle {
    pub fn cursor(self, angle: f64) -> CursorIcon {
        let direction = angle
            + match self {
                Self::Corner => FRAC_PI_4,
                Self::Width => 0.0,
                Self::Height => FRAC_PI_2,
            };
        match ((direction / FRAC_PI_4).round() as i32).rem_euclid(4) {
            0 => CursorIcon::ResizeHorizontal,
            1 => CursorIcon::ResizeNwSe,
            2 => CursorIcon::ResizeVertical,
            _ => CursorIcon::ResizeNeSw,
        }
    }
}

pub fn hit(frame: &ResizeFrame, at: Pos2) -> Option<ResizeHandle> {
    handles(frame)
        .filter_map(|(handle, point)| {
            let distance = point.distance_sq(at);
            (distance <= HIT_RADIUS * HIT_RADIUS).then_some((handle, distance))
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(handle, _)| handle)
}

pub fn paint(painter: &Painter, frame: &ResizeFrame) {
    for (_, point) in handles(frame) {
        if painter.clip_rect().expand(SIZE * 0.5).contains(point) {
            painter.rect(
                Rect::from_center_size(point, Vec2::splat(SIZE)),
                1.0,
                ACCENT,
                Stroke::new(1.0_f32, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
    }
}

fn handles(frame: &ResizeFrame) -> impl Iterator<Item = (ResizeHandle, Pos2)> {
    let corner = frame.edge_points[0];
    [
        ResizeHandle::Corner,
        ResizeHandle::Width,
        ResizeHandle::Height,
    ]
    .into_iter()
    .zip(frame.edge_points)
    .filter(move |(handle, point)| {
        matches!(handle, ResizeHandle::Corner) || corner.distance_sq(*point) >= SIZE * SIZE
    })
}

pub struct ResizeDrag {
    index: usize,
    pub originals: Vec<(usize, Item)>,
    last: f64,
    frame: ResizeFrame,
    handle: ResizeHandle,
    start: Pos2,
}

impl ResizeDrag {
    pub fn new(index: usize, frame: ResizeFrame, handle: ResizeHandle, start: Pos2) -> Self {
        Self {
            index,
            originals: Vec::new(),
            last: 0.0,
            frame,
            handle,
            start,
        }
    }

    pub fn cursor(&self) -> CursorIcon {
        self.handle.cursor(self.frame.angle)
    }

    pub fn update(&mut self, board: &mut Board, pointer: Pos2) {
        let delta = pointer - self.start;
        let (sin, cos) = self.frame.angle.sin_cos();
        let dx = cos * f64::from(delta.x) + sin * f64::from(delta.y);
        let dy = cos * f64::from(delta.y) - sin * f64::from(delta.x);
        let [width, height] = self.frame.size;
        let diagonal = width.hypot(height);
        let (movement, axis) = match self.handle {
            ResizeHandle::Width => (dx, Some(0)),
            ResizeHandle::Height => (dy, Some(1)),
            ResizeHandle::Corner => (dx * (width / diagonal) + dy * (height / diagonal), None),
        };
        let mut adjustment = 0.0;
        if movement.abs() >= 0.5 {
            adjustment = match axis {
                Some(_) => movement / self.frame.screen_unit,
                None => {
                    (1.0 + (movement / diagonal) / self.frame.screen_unit).clamp(0.01, 1_000.0)
                        - 1.0
                }
            };
        }
        if adjustment == self.last || adjustment.is_nan() {
            return;
        }
        if adjustment == 0.0 {
            board.swap_items(&mut self.originals);
            self.originals.clear();
        } else if axis.is_none() && !self.originals.is_empty() {
            if !board.preview_transform(&self.originals, &self.frame.pivot, 0.0, 1.0 + adjustment) {
                return;
            }
        } else {
            let item = self
                .originals
                .first()
                .map_or(&board.items()[self.index], |(_, item)| item);
            let next = match axis {
                Some(axis) => {
                    let next = item.resized_edge(axis, self.frame.size[axis] + adjustment);
                    if &next == item {
                        board.swap_items(&mut self.originals);
                        self.originals.clear();
                        self.last = adjustment;
                        return;
                    }
                    next
                }
                None => {
                    let Some(next) = item.transformed(&self.frame.pivot, 0.0, 1.0 + adjustment)
                    else {
                        return;
                    };
                    next
                }
            };
            let mut entry = (self.index, next);
            board.swap_items(std::slice::from_mut(&mut entry));
            if self.originals.is_empty() {
                self.originals.push(entry);
            }
        }
        self.last = adjustment;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Vec2, vec2};

    use crate::board::{
        camera::Camera,
        coordinates::WorldPoint,
        items::{ImageBlock, Item, RasterImage},
    };
    use crate::document::{Document, history::EditHistory};

    #[test]
    fn image_resize_handles_keep_the_opposite_corner_and_support_undo() {
        let mut document = Document::default();
        let mut edits = EditHistory::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(500.0));
        let camera = Camera::default();
        let raster = RasterImage::from_rgba(1, 1, &[200, 150, 100, 255]).unwrap();
        let mut image = ImageBlock::new(
            WorldPoint::ZERO,
            Default::default(),
            vec2(120.0, 60.0),
            raster,
        );
        image.rotation = 30.0;
        let item = Item::Image(image);
        edits.put_item(&mut document, None, item);
        let original = document.active().items()[0]
            .resize_frame(&camera, viewport)
            .unwrap();
        let pivot = camera.to_screen(&original.pivot, viewport);
        let right = original.edge_points[1];
        let (sin, cos) = original.angle.sin_cos();
        let mut drag = ResizeDrag::new(0, original, ResizeHandle::Width, right);
        drag.update(
            document.active_mut(),
            right + vec2(cos as f32, sin as f32) * 40.0,
        );
        edits.resized(&document, drag.originals);
        let wider = document.active().items()[0]
            .resize_frame(&camera, viewport)
            .unwrap();
        assert!((wider.size[0] - 160.0).abs() < 0.001);
        assert_eq!(wider.size[1], 60.0);
        assert!(camera.to_screen(&wider.pivot, viewport).distance(pivot) < 0.001);

        let corner = wider.edge_points[0];
        let mut drag = ResizeDrag::new(0, wider, ResizeHandle::Corner, corner);
        drag.update(document.active_mut(), corner + 0.5 * (corner - pivot));
        edits.resized(&document, drag.originals);
        let scaled = document.active().items()[0]
            .resize_frame(&camera, viewport)
            .unwrap();
        assert!((scaled.screen_unit - 1.5).abs() < 0.001);
        assert!(camera.to_screen(&scaled.pivot, viewport).distance(pivot) < 0.001);
        assert!(edits.undo(&mut document));
        assert!(edits.undo(&mut document));
        let restored = document.active().items()[0]
            .resize_frame(&camera, viewport)
            .unwrap();
        assert_eq!(restored.size, [120.0, 60.0]);
        assert!(edits.redo(&mut document));
        assert!(edits.redo(&mut document));
        assert!(document.active().items()[0].is_valid());
    }
}
