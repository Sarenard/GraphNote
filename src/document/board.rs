use egui::{Mesh, Painter, Rect, Shape};
use serde::{Deserialize, Serialize};

use crate::{
    app::theme::Palette,
    board::{
        camera::{Background, Camera},
        coordinates::{Coordinate, WorldBounds, WorldPoint},
        items::{Item, ItemGeometry, ItemPosition},
    },
};

use super::{CanvasId, Waypoint, visibility::VisibilityIndex};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaintMode {
    Interactive,
    Batched,
    Display,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Board {
    pub name: String,
    pub(super) parent: Option<CanvasId>,
    pub camera: Camera,
    #[serde(default, skip_serializing_if = "Background::is_grid")]
    pub background: Background,
    pub(super) items: Vec<Item>,
    pub waypoints: Vec<Waypoint>,
    #[serde(skip)]
    pub(super) visibility: VisibilityIndex,
}

impl Board {
    pub(super) fn snapshot(&self) -> Self {
        Self {
            name: self.name.clone(),
            parent: self.parent,
            camera: self.camera.clone(),
            background: self.background,
            items: self
                .items
                .iter()
                .cloned()
                .map(|mut item| {
                    item.clear_preview();
                    item
                })
                .collect(),
            waypoints: self.waypoints.clone(),
            visibility: VisibilityIndex::default(),
        }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn last_group_id(&self) -> u64 {
        self.items
            .iter()
            .filter_map(Item::group_id)
            .max()
            .unwrap_or_default()
    }

    pub(crate) fn swap_items(&mut self, entries: &mut [(usize, Item)]) {
        for (index, item) in entries {
            std::mem::swap(&mut self.items[*index], item);
            self.visibility.item_changed(*index);
        }
    }

    pub fn items_overlapping(&mut self, area: Rect, camera: &Camera, viewport: Rect) -> Vec<usize> {
        let bounds = WorldBounds {
            min: camera.to_world(area.min, viewport),
            max: camera.to_world(area.max, viewport),
        };
        self.visibility
            .visible(&self.items, &bounds, &Coordinate::ZERO)
    }

    pub fn move_items(&mut self, origins: &[(usize, ItemPosition)], delta: &WorldPoint) {
        for (index, position) in origins {
            self.items[*index].move_from(position, delta);
            self.visibility.item_changed(*index);
        }
    }

    pub fn swap_item_positions(&mut self, positions: &mut [(usize, ItemPosition)]) {
        for (index, position) in positions {
            self.items[*index].swap_position(position);
            self.visibility.item_changed(*index);
        }
    }

    pub(crate) fn paint_items(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
        mode: PaintMode,
        hidden: impl Fn(usize) -> bool,
    ) -> Vec<(usize, ItemGeometry)> {
        let pixels_per_point = painter.pixels_per_point();
        let pixel = pixels_per_point.recip();
        let margin = viewport.expand(pixel);
        let area = WorldBounds {
            min: camera.to_world(margin.min, viewport),
            max: camera.to_world(margin.max, viewport),
        };
        let pixel = camera.zoom.world_length(pixel);
        let visible = self.visibility.visible(&self.items, &area, &pixel);
        let is_fill = |index: &usize| matches!(self.items[*index].content(), Item::Fill(_));
        let fill_count = visible.iter().filter(|index| is_fill(index)).count();
        let mut visible = visible;
        if fill_count != 0 {
            visible.sort_by_key(|index| !is_fill(index));
        }
        let hit_geometry = mode != PaintMode::Display;
        let mut geometry = Vec::new();
        let mut batch = Mesh::default();
        let flush = |batch: &mut Mesh| {
            if !batch.is_empty() {
                painter.add(Shape::mesh(std::mem::take(batch)));
            }
        };
        for index in visible.into_iter().filter(|&index| !hidden(index)) {
            let item = &mut self.items[index];
            let bounds = if mode != PaintMode::Interactive
                && let Some(drawing) = item.batch_drawing()
                && drawing.can_batch(camera.zoom, pixels_per_point, palette.ink)
            {
                drawing.paint_batched(
                    camera,
                    viewport,
                    pixels_per_point,
                    palette.ink,
                    &mut batch,
                    hit_geometry,
                )
            } else {
                flush(&mut batch);
                let new_layout = matches!(item.content(), Item::Note(note) if !note.has_layout());
                let bounds = item.paint(painter, camera, viewport, palette);
                if new_layout {
                    self.visibility.item_changed(index);
                }
                hit_geometry.then_some(bounds)
            };
            if let Some(bounds) = bounds
                && viewport.intersects(bounds.bounds)
            {
                geometry.push((index, bounds));
            }
        }
        flush(&mut batch);
        if fill_count != 0 {
            geometry.sort_unstable_by_key(|(index, _)| *index);
        }
        geometry
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::items::{Drawing, DrawingPath};
    use egui::{Color32, Context, LayerId, Pos2, RawInput, Vec2, epaint::Primitive, pos2};

    #[test]
    fn batching_keeps_stroke_order_geometry_and_highlighter_compositing() {
        let line = |x: f64, color| {
            Item::Drawing(Drawing::new(
                DrawingPath::Freehand(
                    (0..10)
                        .map(|i| WorldPoint::from_units(x + f64::from(i), f64::from(i)))
                        .collect(),
                ),
                Some(color),
            ))
        };
        let mut board = Board {
            items: vec![
                line(-8.0, Color32::BLUE),
                line(-4.0, Color32::RED).with_group(Some(1)),
                line(0.0, Color32::from_white_alpha(100)),
                line(4.0, Color32::GREEN),
                line(8.0, Color32::BLACK),
            ],
            ..Board::default()
        };
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let draw = |board: &mut Board, mode| {
            let ctx = Context::default();
            let output = ctx.run(RawInput::default(), |ctx| {
                let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
                let geometry = board.paint_items(
                    &painter,
                    &Camera::default(),
                    viewport,
                    Palette::new(false),
                    mode,
                    |_| false,
                );
                if mode == PaintMode::Display {
                    assert!(geometry.is_empty());
                } else {
                    assert_eq!(geometry.len(), 5);
                    assert!(geometry[1].1.contains(pos2(46.0, 50.0)));
                }
            });
            let shapes = output.shapes.len();
            let meshes = ctx
                .tessellate(output.shapes, output.pixels_per_point)
                .into_iter()
                .filter_map(|primitive| match primitive.primitive {
                    Primitive::Mesh(mesh) => Some(mesh),
                    Primitive::Callback(_) => None,
                })
                .collect::<Vec<_>>();
            (shapes, meshes)
        };
        let (individual, expected) = draw(&mut board, PaintMode::Interactive);
        for mode in [PaintMode::Batched, PaintMode::Display] {
            let (batched, actual) = draw(&mut board, mode);
            assert_eq!(individual, 5);
            assert_eq!(batched, 3);
            assert_eq!(actual, expected);
        }
    }
}
