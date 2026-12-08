use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeInclusive,
    sync::Arc,
};

use egui::{Mesh, Painter, Pos2, Rect, Shape};
use serde::{Deserialize, Serialize};

use crate::{
    app::theme::Palette,
    board::{
        camera::{Background, Camera},
        coordinates::{Coordinate, WorldBounds, WorldPoint},
        items::{Item, ItemPosition, NoteDimensions, screen_cutouts},
    },
};

use super::{
    CanvasId, Waypoint,
    paint_cache::{PaintCache, PaintStep, PaintView, PaintedItems},
    visibility::VisibilityIndex,
};

const MIN_CACHED_STROKES: usize = 8;
const MAX_CACHED_VERTICES: usize = 400_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaintMode {
    Interactive,
    Batched,
    Display,
}

pub(crate) enum ErasePreview<'a> {
    Objects(&'a BTreeSet<usize>),
    Parts {
        points: &'a [Pos2],
        hits: &'a BTreeMap<usize, Vec<RangeInclusive<usize>>>,
        radius: f32,
    },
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
    #[serde(skip)]
    pub(super) paint_cache: Option<PaintCache>,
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
            paint_cache: None,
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
            self.item_changed(*index);
        }
    }

    pub(super) fn item_changed(&mut self, index: usize) {
        self.visibility.item_changed(index);
        self.paint_cache = None;
    }

    pub(super) fn invalidate_items(&mut self) {
        self.visibility.invalidate();
        self.paint_cache = None;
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
            self.item_changed(*index);
        }
    }

    pub fn swap_item_positions(&mut self, positions: &mut [(usize, ItemPosition)]) {
        for (index, position) in positions {
            self.items[*index].swap_position(position);
            self.item_changed(*index);
        }
    }

    pub(crate) fn swap_note_dimensions(&mut self, index: usize, dimensions: &mut NoteDimensions) {
        let Item::Note(note) = self.items[index].content_mut() else {
            unreachable!("dimensions d'une note");
        };
        note.swap_dimensions(dimensions);
        self.item_changed(index);
    }

    pub(crate) fn preview_transform(
        &mut self,
        originals: &[(usize, Item)],
        pivot: &WorldPoint,
        angle: f64,
        scale: f64,
    ) -> bool {
        let placements: Option<Vec<_>> = originals
            .iter()
            .map(|(_, item)| item.next_placement(pivot, angle, scale))
            .collect();
        let Some(placements) = placements else {
            return false;
        };
        for ((index, original), placement) in originals.iter().zip(placements) {
            self.items[*index].update_placement(original, placement, angle, scale);
            self.item_changed(*index);
        }
        true
    }

    pub(crate) fn paint_items(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
        mode: PaintMode,
        erasing: Option<ErasePreview<'_>>,
    ) -> PaintedItems {
        let pixels_per_point = painter.pixels_per_point();
        let view = PaintView {
            camera,
            viewport,
            clip: painter.clip_rect(),
            pixels_per_point,
            ink: palette.ink,
            mode,
            item_count: self.items.len(),
        };
        let retain = mode != PaintMode::Interactive && erasing.is_none();
        if retain
            && let Some(cache) = &self.paint_cache
            && cache.matches(&view)
        {
            return cache.paint(&mut self.items, painter, palette);
        }
        self.paint_cache = None;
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
        let projection = camera.projector(viewport);
        let mut geometry = Vec::new();
        let mut batch = Mesh::default();
        let mut steps = Vec::new();
        let mut stroke_count = 0;
        let mut cached_vertices = 0;
        let (hidden, targets, cutouts) = match erasing {
            Some(ErasePreview::Objects(hidden)) => (Some(hidden), None, Vec::new()),
            Some(ErasePreview::Parts {
                points,
                hits,
                radius,
            }) => (
                None,
                Some(hits),
                screen_cutouts(points, radius, pixels_per_point, viewport),
            ),
            None => (None, None, Vec::new()),
        };
        let mut flush = |batch: &mut Mesh, steps: &mut Vec<PaintStep>| {
            if !batch.is_empty() {
                cached_vertices += batch.vertices.len();
                let shape = Shape::mesh(std::mem::take(batch));
                if retain && cached_vertices <= MAX_CACHED_VERTICES {
                    steps.push(PaintStep::Strokes(shape.clone()));
                }
                painter.add(shape);
            }
        };
        for index in visible
            .into_iter()
            .filter(|index| hidden.is_none_or(|hidden| !hidden.contains(index)))
        {
            let item = &mut self.items[index];
            let cutouts = if targets.is_some_and(|hits| hits.contains_key(&index)) {
                cutouts.as_slice()
            } else {
                &[]
            };
            let bounds = if mode != PaintMode::Interactive
                && cutouts.is_empty()
                && let Some(drawing) = item.batch_drawing()
                && drawing.can_batch(camera.zoom, pixels_per_point, palette.ink)
            {
                stroke_count += 1;
                drawing.paint_batched(
                    &projection,
                    viewport,
                    pixels_per_point,
                    palette.ink,
                    &mut batch,
                    hit_geometry,
                )
            } else {
                flush(&mut batch, &mut steps);
                let new_layout = matches!(item.content(), Item::Note(note) if !note.has_layout());
                let bounds = item.paint_with_cutouts(painter, camera, viewport, palette, cutouts);
                if new_layout {
                    self.visibility.item_changed(index);
                }
                if retain {
                    steps.push(PaintStep::Item(index));
                }
                hit_geometry.then_some(bounds)
            };
            if let Some(bounds) = bounds
                && viewport.intersects(bounds.bounds)
            {
                geometry.push((index, bounds));
            }
        }
        flush(&mut batch, &mut steps);
        if fill_count != 0 {
            geometry.sort_unstable_by_key(|(index, _)| *index);
        }
        let geometry = Arc::new(geometry);
        if retain && stroke_count >= MIN_CACHED_STROKES && cached_vertices <= MAX_CACHED_VERTICES {
            self.paint_cache = Some(PaintCache::new(view, steps, Arc::clone(&geometry)));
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
    fn cached_paint_reuses_hit_geometry_until_an_item_or_view_changes() {
        let dot = |x| {
            Item::Drawing(Drawing::new(
                DrawingPath::Freehand(vec![WorldPoint::from_units(x, 0.0)]),
                None,
            ))
        };
        let mut board = Board {
            items: (0..MIN_CACHED_STROKES + 1)
                .map(|i| dot(i as f64 * 8.0))
                .collect(),
            ..Board::default()
        };
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0));
        let camera = Camera::default();
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let draw = |board: &mut Board, camera: &Camera, hidden| {
                board.paint_items(
                    &painter,
                    camera,
                    viewport,
                    Palette::new(false),
                    PaintMode::Batched,
                    hidden,
                )
            };
            let first = draw(&mut board, &camera, None);
            assert!(Arc::ptr_eq(&first, &draw(&mut board, &camera, None)));
            let not_drawn = BTreeSet::from([0]);
            assert_eq!(
                draw(&mut board, &camera, Some(ErasePreview::Objects(&not_drawn)))[0].0,
                1
            );
            assert_eq!(draw(&mut board, &camera, None)[0].0, 0);

            let previous = board.items()[0].position();
            board.move_items(&[(0, previous)], &WorldPoint::from_units(400.0, 0.0));
            let moved = draw(&mut board, &camera, None);
            assert_eq!(moved[0].0, 1);
            assert_eq!(moved.len(), MIN_CACHED_STROKES);
            assert!(Arc::ptr_eq(&moved, &draw(&mut board, &camera, None)));

            board.items.push(dot(-10.0));
            let appended = draw(&mut board, &camera, None);
            assert_eq!(appended.len(), MIN_CACHED_STROKES + 1);
            let mut panned = camera.clone();
            panned.pan(Vec2::new(1.0, 0.0));
            let shifted = draw(&mut board, &panned, None);
            assert_eq!(shifted[0].1.bounds.min.x, appended[0].1.bounds.min.x + 1.0);
        });
    }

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
                    None,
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
