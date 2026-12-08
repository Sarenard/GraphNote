use std::{
    cell::OnceCell,
    f64::consts::{FRAC_PI_2, PI, TAU},
    sync::Arc,
};

use egui::{Id, LayerId, Painter, Pos2, Rect, Shape, Vec2, epaint::Primitive};
use serde::{Deserialize, Serialize};

use super::{Item, ItemGeometry};
use crate::{
    app::theme::Palette,
    board::{
        camera::Camera,
        coordinates::{Coordinate, WorldBounds, WorldPoint},
    },
};

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub(crate) struct Placement {
    anchor: WorldPoint,
    pub(super) position: WorldPoint,
    pub(super) angle: f64,
    pub(super) scale: f64,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct TransformedItem {
    pub(super) item: Box<Item>,
    pub(super) placement: Placement,
    #[serde(skip)]
    bounds: OnceCell<Option<WorldBounds>>,
}

impl PartialEq for TransformedItem {
    fn eq(&self, other: &Self) -> bool {
        self.placement == other.placement && self.item == other.item
    }
}

impl TransformedItem {
    pub(super) fn new(item: Item, placement: Placement) -> Self {
        Self {
            item: Box::new(item),
            placement,
            bounds: OnceCell::new(),
        }
    }

    pub(super) fn is_valid(&self) -> bool {
        self.placement.scale.is_normal()
            && self.placement.scale.is_sign_positive()
            && (-PI..=PI).contains(&self.placement.angle)
            && !matches!(
                &*self.item,
                Item::Grouped { .. } | Item::Transformed(_) | Item::Erased(_)
            )
            && self.item.is_valid()
    }

    pub(super) fn clear_bounds(&mut self) {
        self.bounds.take();
    }

    pub(super) fn to_world(&self, local: &WorldPoint) -> WorldPoint {
        let placement = &self.placement;
        let linear = Linear::new(placement.angle, placement.scale);
        placement
            .position
            .offset(&linear.apply(&local.difference(&placement.anchor)))
    }

    pub(super) fn next_placement(
        previous: &Item,
        pivot: &WorldPoint,
        angle: f64,
        scale: f64,
    ) -> Option<Placement> {
        let mut placement = match previous {
            Item::Transformed(transformed) => transformed.placement.clone(),
            item => {
                let anchor = item.anchor().clone();
                Placement {
                    anchor: anchor.clone(),
                    position: anchor,
                    angle: 0.0,
                    scale: 1.0,
                }
            }
        };
        let next_scale = placement.scale * scale;
        if !next_scale.is_normal() || !next_scale.is_sign_positive() {
            return None;
        }
        let linear = Linear::new(angle, scale);
        placement.position = pivot.offset(&linear.apply(&placement.position.difference(pivot)));
        placement.angle = normalize_angle(placement.angle + angle);
        placement.scale = next_scale;
        Some(placement)
    }

    fn local_bounds(&self) -> Option<WorldBounds> {
        let linear = Linear::new(self.placement.angle, self.placement.scale);
        let map = |point: &WorldPoint| linear.apply(&point.difference(&self.placement.anchor));
        match &*self.item {
            Item::Drawing(drawing) => drawing.transformed_bounds(map, self.placement.scale),
            Item::Image(image) => WorldBounds::enclosing(image.corners().iter().map(map)),
            Item::Fill(fill) => {
                WorldBounds::enclosing(fill.world_points().map(|point| map(&point)))
            }
            item => WorldBounds::enclosing(item.visibility_bounds()?.corners().iter().map(map)),
        }
    }

    fn world_bounds(&self) -> Option<WorldBounds> {
        // A newly loaded note has a conservative size until the first layout.
        let local = if matches!(&*self.item, Item::Note(note) if !note.has_layout()) {
            self.local_bounds()?
        } else {
            self.bounds
                .get_or_init(|| self.local_bounds())
                .as_ref()?
                .clone()
        };
        Some(WorldBounds {
            min: self.placement.position.offset(&local.min),
            max: self.placement.position.offset(&local.max),
        })
    }

    pub(super) fn visibility_bounds(&self) -> Option<WorldBounds> {
        let mut bounds = self.world_bounds()?;
        if matches!(&*self.item, Item::Drawing(drawing) if drawing.is_arrow()) {
            bounds.expand(
                &(&Coordinate::from_float(20.0) * &Coordinate::from_float(self.placement.scale)),
            );
        }
        Some(bounds)
    }

    pub(super) fn selection_bounds(
        &self,
        geometry: Option<&ItemGeometry>,
        camera: &Camera,
        viewport: Rect,
    ) -> Rect {
        let painted = geometry.map_or(Rect::NOTHING, |geometry| geometry.bounds);
        if !painted.is_negative() && matches!(&*self.item, Item::Link(_) | Item::Note(_)) {
            return painted;
        }
        self.world_bounds().map_or(painted, |bounds| {
            let project = camera.projector(viewport);
            painted.union(Rect::from_min_max(
                project.project(&bounds.min),
                project.project(&bounds.max),
            ))
        })
    }

    pub(super) fn paint(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
    ) -> ItemGeometry {
        let placement = &self.placement;
        let linear = Linear::new(placement.angle, placement.scale);
        let zoom = camera.zoom.scaled_by(placement.scale);
        let delta = camera.center.difference(&placement.position);
        let local = Camera {
            center: placement
                .anchor
                .offset(&linear.invert(&delta, zoom.subpixel_exponent())),
            zoom,
        };
        if placement.angle == 0.0 {
            return self.item.paint(painter, &local, viewport, palette);
        }

        let (sin, cos) = unit_rotation(placement.angle);
        let (sin, cos) = (sin as f32, cos as f32);
        let center = viewport.center();
        let rotate = |point: Pos2| {
            let delta = point - center;
            center + Vec2::new(cos * delta.x - sin * delta.y, sin * delta.x + cos * delta.y)
        };
        let size = viewport.size();
        let expanded = Vec2::new(
            cos.abs() * size.x + sin.abs() * size.y,
            sin.abs() * size.x + cos.abs() * size.y,
        );
        let local_viewport = Rect::from_center_size(center, expanded);
        // Render into local coordinates, where image tiles and vector outlines
        // still use the correct zoom and clip. Rotate their triangles together.
        let layer = LayerId::new(painter.layer_id().order, Id::new("notesgraph_transform"));
        let scratch = Painter::new(painter.ctx().clone(), layer, local_viewport);
        let geometry = self.item.paint(&scratch, &local, local_viewport, palette);
        let mut shapes = painter.ctx().graphics_mut(|graphics| {
            std::mem::take(graphics.entry(layer))
                .all_entries()
                .cloned()
                .collect::<Vec<_>>()
        });
        if let [shape] = shapes.as_mut_slice()
            && let Shape::Mesh(mesh) = &mut shape.shape
        {
            for vertex in &mut Arc::make_mut(mesh).vertices {
                vertex.pos = rotate(vertex.pos);
            }
            painter.add(shapes.pop().expect("maillage projeté").shape);
        } else if !shapes.is_empty() {
            for primitive in painter.ctx().tessellate(shapes, painter.pixels_per_point()) {
                if let Primitive::Mesh(mut mesh) = primitive.primitive {
                    for vertex in &mut mesh.vertices {
                        vertex.pos = rotate(vertex.pos);
                    }
                    painter.add(Shape::mesh(mesh));
                }
            }
        }
        geometry.rotated(rotate)
    }
}

fn normalize_angle(angle: f64) -> f64 {
    let angle = angle % TAU;
    if angle > PI {
        angle - TAU
    } else if angle < -PI {
        angle + TAU
    } else {
        angle
    }
}

fn unit_rotation(angle: f64) -> (f64, f64) {
    let quadrant = (angle / FRAC_PI_2).round();
    if (angle - quadrant * FRAC_PI_2).abs() <= f64::EPSILON {
        match (quadrant as i32).rem_euclid(4) {
            0 => (0.0, 1.0),
            1 => (1.0, 0.0),
            2 => (0.0, -1.0),
            _ => (-1.0, 0.0),
        }
    } else {
        angle.sin_cos()
    }
}

pub(super) struct Linear {
    a: Coordinate,
    b: Coordinate,
}

impl Linear {
    pub(super) fn new(angle: f64, scale: f64) -> Self {
        let (sin, cos) = unit_rotation(angle);
        let scale = Coordinate::from_float(scale);
        Self {
            a: &scale * &Coordinate::from_float(cos),
            b: &scale * &Coordinate::from_float(sin),
        }
    }

    pub(super) fn apply(&self, point: &WorldPoint) -> WorldPoint {
        WorldPoint {
            x: &(&self.a * &point.x) - &(&self.b * &point.y),
            y: &(&self.b * &point.x) + &(&self.a * &point.y),
        }
    }

    fn invert(&self, point: &WorldPoint, exponent: i32) -> WorldPoint {
        let determinant = &(&self.a * &self.a) + &(&self.b * &self.b);
        WorldPoint {
            x: (&(&self.a * &point.x) + &(&self.b * &point.y)).divided_at(&determinant, exponent),
            y: (&(&self.a * &point.y) - &(&self.b * &point.x)).divided_at(&determinant, exponent),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::items::{ImageBlock, RasterImage};

    #[test]
    fn transformed_image_paints_and_hits_the_rotated_footprint_after_reload() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.0));
        let image = Item::Image(ImageBlock::new(
            WorldPoint::ZERO,
            Default::default(),
            Vec2::new(80.0, 20.0),
            RasterImage::from_rgba(1, 1, &[120, 35, 40, 255]).unwrap(),
        ));
        let item = image
            .transformed(&WorldPoint::ZERO, FRAC_PI_2, 1.5)
            .unwrap();
        let saved = serde_json::to_string(&item).unwrap();
        let mut item: Item = serde_json::from_str(&saved).unwrap();
        assert!(item == serde_json::from_str(&saved).unwrap());
        assert!(item.is_valid());
        let ctx = egui::Context::default();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let geometry = item.paint(&painter, &Camera::default(), viewport, Palette::new(false));
            let center = viewport.center();
            assert!(geometry.contains(center + Vec2::new(4.0, 55.0)));
            assert!(!geometry.contains(center + Vec2::new(30.0, 4.0)));
            assert_eq!(geometry.bounds.size(), Vec2::new(30.0, 120.0));
        });
        assert_eq!(output.shapes.len(), 1);
        assert!(matches!(&output.shapes[0].shape, Shape::Mesh(mesh)
            if (mesh.calc_bounds().size() - Vec2::new(30.0, 120.0)).abs().max_elem() <= 1.0));
    }

    #[test]
    fn inverse_rotation_preserves_the_camera_position_at_deep_zoom() {
        let linear = Linear::new(0.61, 2.75);
        let point = WorldPoint::from_units(9_000_000.0, -3_200_000.0);
        let projected = linear.apply(&point);
        let mut zoom = Camera::default();
        for _ in 0..1200 {
            zoom.zoom_at(2.0, Pos2::ZERO, Rect::ZERO);
        }
        let restored = linear.invert(&projected, zoom.zoom.subpixel_exponent());
        assert!(
            zoom.zoom
                .screen_delta(&restored.difference(&point))
                .length()
                < 0.00005
        );
    }
}
