use std::sync::Arc;

use eframe::{
    egui_glow::CallbackFn,
    glow::{self, HasContext},
};
use egui::{Color32, Mesh, PaintCallback, Painter, Pos2, Rect, Shape};
use serde::{Deserialize, Serialize};

use crate::{
    app::theme::Palette,
    board::{
        camera::Camera,
        coordinates::{Coordinate, WorldBounds, WorldPoint},
    },
};

use super::{Item, ItemGeometry, brush, transform::Linear};

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub(crate) struct ErasePath {
    points: Vec<WorldPoint>,
    radius: Coordinate,
}

impl ErasePath {
    pub(crate) fn new(points: &[WorldPoint], anchor: &WorldPoint, radius: &Coordinate) -> Self {
        Self {
            points: points
                .iter()
                .map(|point| point.difference(anchor))
                .collect(),
            radius: radius.clone(),
        }
    }

    fn transformed(&self, linear: &Linear, scale: &Coordinate) -> Self {
        Self {
            points: self
                .points
                .iter()
                .map(|point| linear.apply(point))
                .collect(),
            radius: &self.radius * scale,
        }
    }

    fn project(
        &self,
        anchor: &WorldPoint,
        camera: &Camera,
        viewport: Rect,
        pixels_per_point: f32,
        visible: &WorldBounds,
        outlines: &mut Vec<CutOutline>,
    ) {
        let radius = camera.zoom.screen_length(&self.radius);
        let big = radius > (2.0 * viewport.size().max_elem()).max(2048.0);
        let clip = viewport.expand(radius);
        let projector = camera.projector(viewport);
        let local_viewport = viewport.translate(-viewport.center().to_vec2());
        let extent = viewport.size().length();
        let draw = |first: &WorldPoint, last: &WorldPoint| {
            // Cull before projecting, particularly when a gesture spans a large board.
            if (&first.x).min(&last.x) - &self.radius > visible.max.x
                || (&first.x).max(&last.x) + &self.radius < visible.min.x
                || (&first.y).min(&last.y) - &self.radius > visible.max.y
                || (&first.y).max(&last.y) + &self.radius < visible.min.y
            {
                return None;
            }
            if big {
                let capsule = brush::Capsule::new(camera, first, last, &self.radius);
                let points = capsule.clip(
                    local_viewport,
                    pixels_per_point,
                    radius < extent * extent * pixels_per_point,
                );
                return CutOutline::new(
                    points
                        .into_iter()
                        .map(|p| p + viewport.center().to_vec2())
                        .collect(),
                );
            }
            let projected = [projector.project(first), projector.project(last)];
            let [from, to] = camera.clip_segment(first, last, projected, viewport, clip)?;
            outline(from, to, radius, pixels_per_point, viewport)
        };
        let mut points = self.points.iter().map(|point| anchor.offset(point));
        if let Some(mut first) = points.next() {
            if points.len() == 0 {
                outlines.extend(draw(&first, &first));
            } else {
                for last in points {
                    outlines.extend(draw(&first, &last));
                    first = last;
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct ErasedItem {
    pub(super) item: Box<Item>,
    cuts: Arc<Vec<ErasePath>>,
}

impl ErasedItem {
    pub(super) fn new(item: Item, cuts: Vec<ErasePath>) -> Self {
        Self {
            item: Box::new(item),
            cuts: Arc::new(cuts),
        }
    }

    pub(super) fn add(&mut self, cuts: Vec<ErasePath>) {
        Arc::make_mut(&mut self.cuts).extend(cuts);
    }

    pub(super) fn with_item(&self, item: Item) -> Self {
        Self {
            item: Box::new(item),
            cuts: Arc::clone(&self.cuts),
        }
    }

    pub(super) fn transform_cuts(&mut self, original: &Self, angle: f64, scale: f64) {
        let linear = Linear::new(angle, scale);
        let scale = Coordinate::from_float(scale);
        self.cuts = Arc::new(
            original
                .cuts
                .iter()
                .map(|cut| cut.transformed(&linear, &scale))
                .collect(),
        );
    }

    pub(super) fn is_valid(&self) -> bool {
        !matches!(&*self.item, Item::Grouped { .. } | Item::Erased(_))
            && !self.cuts.is_empty()
            && self
                .cuts
                .iter()
                .all(|cut| cut.radius.positive() && !cut.points.is_empty())
            && self.item.is_valid()
    }

    pub(super) fn paint(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
        additional: &[CutOutline],
    ) -> ItemGeometry {
        let pixels_per_point = painter.pixels_per_point();
        let visible = WorldBounds {
            min: camera.to_world(viewport.min, viewport),
            max: camera.to_world(viewport.max, viewport),
        };
        let anchor = self.item.anchor();
        let mut outlines = additional.to_vec();
        for cut in self.cuts.iter() {
            cut.project(
                anchor,
                camera,
                viewport,
                pixels_per_point,
                &visible,
                &mut outlines,
            );
        }
        paint_cutouts(painter, outlines, || {
            self.item.paint(painter, camera, viewport, palette)
        })
    }
}

#[derive(Clone)]
pub(crate) struct CutOutline {
    pub(super) points: Vec<Pos2>,
    bounds: Rect,
}

impl CutOutline {
    fn new(points: Vec<Pos2>) -> Option<Self> {
        (points.len() >= 3).then(|| Self {
            bounds: Rect::from_points(&points),
            points,
        })
    }

    pub(super) fn contains(&self, point: Pos2) -> bool {
        self.bounds.contains(point) && self.encloses_sweep(point, point, 0.0)
    }

    pub(super) fn encloses_sweep(&self, start: Pos2, end: Pos2, radius: f32) -> bool {
        self.bounds.contains(start)
            && self.bounds.contains(end)
            && self
                .points
                .iter()
                .copied()
                .zip(self.points.iter().copied().cycle().skip(1))
                .all(|(a, b)| {
                    let edge = b - a;
                    let inside = |point: Pos2| {
                        let offset = point - a;
                        edge.x * offset.y - edge.y * offset.x >= radius * edge.length()
                    };
                    inside(start) && inside(end)
                })
    }
}

fn outline(
    start: Pos2,
    end: Pos2,
    radius: f32,
    pixels_per_point: f32,
    viewport: Rect,
) -> Option<CutOutline> {
    if radius * pixels_per_point < 0.25
        || !Rect::from_two_pos(start, end)
            .expand(radius)
            .intersects(viewport)
    {
        return None;
    }
    let steps = (std::f32::consts::PI * (radius * pixels_per_point).sqrt())
        .ceil()
        .clamp(4.0, 192.0) as usize;
    CutOutline::new(brush::capsule_outline(start, end, radius, steps))
}

pub(crate) fn screen_cutouts(
    points: &[Pos2],
    radius: f32,
    pixels_per_point: f32,
    viewport: Rect,
) -> Vec<CutOutline> {
    match points {
        [point] => outline(*point, *point, radius, pixels_per_point, viewport)
            .into_iter()
            .collect(),
        points => points
            .windows(2)
            .filter_map(|pair| outline(pair[0], pair[1], radius, pixels_per_point, viewport))
            .collect(),
    }
}

pub(super) fn paint_cutouts(
    painter: &Painter,
    outlines: Vec<CutOutline>,
    paint: impl FnOnce() -> ItemGeometry,
) -> ItemGeometry {
    if outlines.is_empty() {
        return paint();
    }
    let mut mask = Mesh::default();
    for outline in &outlines {
        let first = mask.vertices.len() as u32;
        for &point in &outline.points {
            mask.colored_vertex(point, Color32::WHITE);
        }
        for i in 1..outline.points.len() as u32 - 1 {
            mask.add_triangle(first, first + i, first + i + 1);
        }
    }
    let command = |callback: fn(&glow::Context)| {
        painter.add(Shape::Callback(PaintCallback {
            rect: painter.clip_rect(),
            callback: Arc::new(CallbackFn::new(move |_, painter| callback(painter.gl()))),
        }));
    };
    // The mask writes through the stencil-failure operation, with no color
    // fragments. The original egui meshes then draw only outside the stencil.
    command(|gl| unsafe {
        gl.enable(glow::STENCIL_TEST);
        gl.stencil_mask(0xff);
        gl.clear_stencil(0);
        gl.clear(glow::STENCIL_BUFFER_BIT);
        gl.stencil_func(glow::NEVER, 1, 0xff);
        gl.stencil_op(glow::REPLACE, glow::KEEP, glow::KEEP);
    });
    painter.add(Shape::mesh(mask));
    command(|gl| unsafe {
        gl.stencil_mask(0);
        gl.stencil_func(glow::EQUAL, 0, 0xff);
        gl.stencil_op(glow::KEEP, glow::KEEP, glow::KEEP);
    });
    let mut geometry = paint();
    command(|gl| unsafe {
        gl.disable(glow::STENCIL_TEST);
        gl.stencil_mask(0xff);
    });
    geometry.cutouts = outlines;
    geometry
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, LayerId, RawInput, Vec2, vec2};

    use crate::board::items::{ImageBlock, RasterImage};

    #[test]
    fn cutouts_follow_an_image_through_movement_rotation_scaling_and_reload() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.0));
        let mut item = Item::Image(ImageBlock::new(
            WorldPoint::ZERO,
            Default::default(),
            vec2(100.0, 60.0),
            RasterImage::from_rgba(1, 1, &[255; 4]).unwrap(),
        ))
        .with_group(Some(1))
        .add_cutouts(vec![ErasePath::new(
            &[WorldPoint::from_units(12.0, 0.0)],
            &WorldPoint::ZERO,
            &Coordinate::from_float(4.0),
        )]);
        let shift = WorldPoint::from_units(30.0, -10.0);
        item.move_from(&item.position(), &shift);
        item = item
            .transformed(&shift, std::f64::consts::FRAC_PI_2, 2.0)
            .unwrap();
        let saved = serde_json::to_string(&item).unwrap();
        let mut item: Item = serde_json::from_str(&saved).unwrap();
        assert!(item.is_valid());
        assert_eq!(item.group_id(), Some(1));
        assert!(matches!(item.content(), Item::Image(_)));

        let context = Context::default();
        let output = context.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let geometry = item.paint(&painter, &Camera::default(), viewport, Palette::new(false));
            let center = viewport.center() + vec2(30.0, -10.0);
            assert!(!geometry.contains(center + vec2(0.0, 24.0)));
            assert!(geometry.contains(center + vec2(0.0, 35.0)));
            assert!(geometry.contains(center + vec2(24.0, 0.0)));
        });
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|shape| matches!(shape.shape, Shape::Callback(_)))
                .count(),
            3
        );
    }

    #[test]
    fn the_edge_of_a_cutout_stays_in_place_at_extreme_zoom() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.0));
        let mut camera = Camera {
            center: WorldPoint::from_units(5.0, 0.0),
            ..Camera::default()
        };
        for _ in 0..1200 {
            camera.zoom_at(2.0, viewport.center(), viewport);
        }
        let cut = ErasePath::new(
            &[WorldPoint::ZERO],
            &WorldPoint::ZERO,
            &Coordinate::from_float(5.0),
        );
        let visible = WorldBounds {
            min: camera.to_world(viewport.min, viewport),
            max: camera.to_world(viewport.max, viewport),
        };
        let mut outlines = Vec::new();
        cut.project(
            &WorldPoint::ZERO,
            &camera,
            viewport,
            1.0,
            &visible,
            &mut outlines,
        );
        assert_eq!(outlines.len(), 1);
        assert!(outlines[0].contains(viewport.center() - Vec2::X * 5.0));
        assert!(!outlines[0].contains(viewport.center() + Vec2::X * 5.0));
    }
}
