use egui::{Rect, Vec2};
use num_rational::BigRational;
use num_traits::ToPrimitive;
use resvg::tiny_skia::{Path, PathBuilder, PathSegment, Point};

use super::{
    coordinates::{Coordinate, WorldPoint},
    vector::Placement,
};

/// Keep control points exact until the outline has been clipped to a small
/// tile. A single glyph can be much wider than the precision of a screen f32.
pub(super) fn clip(path: &Path, placement: &Placement<'_>, tile: Rect, ppp: f32) -> Option<Path> {
    let origin = placement.camera.to_world(tile.min, placement.viewport);
    let offset = placement.origin.difference(&origin);
    let extent = tile.size() * ppp;
    if let Some(projection) = TileProjection::new(path, placement, &offset, ppp) {
        if let Some(path) = projection.nearby_path(path) {
            return Some(path);
        }
        if path.segments().all(|segment| {
            matches!(
                segment,
                PathSegment::MoveTo(_) | PathSegment::LineTo(_) | PathSegment::Close
            )
        }) {
            return clip_linear(path, projection, extent);
        }
    }

    let density = Coordinate::from_float(f64::from(ppp));
    let project = |point: Point| {
        let delta = offset.offset(&placement.scale.world_delta_units([
            f64::from(point.x) * placement.unit,
            f64::from(point.y) * placement.unit,
        ]));
        [
            &placement.camera.zoom.exact_screen_length(&delta.x) * &density,
            &placement.camera.zoom.exact_screen_length(&delta.y) * &density,
        ]
    };
    let clip = [
        [
            Coordinate::from_float(-1.0),
            Coordinate::from_float(f64::from(extent.x) + 1.0),
        ],
        [
            Coordinate::from_float(-1.0),
            Coordinate::from_float(f64::from(extent.y) + 1.0),
        ],
    ];
    let mut result = PathBuilder::new();
    let mut contour = Vec::new();
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(start) => {
                append_contour(&mut result, &mut contour, &clip);
                contour.push(project(start));
            }
            PathSegment::LineTo(end) => contour.push(project(end)),
            PathSegment::QuadTo(control, end) => {
                if let Some(start) = contour.last().cloned() {
                    flatten(&mut contour, &clip, [start, project(control), project(end)]);
                }
            }
            PathSegment::CubicTo(first, second, end) => {
                if let Some(start) = contour.last().cloned() {
                    flatten(
                        &mut contour,
                        &clip,
                        [start, project(first), project(second), project(end)],
                    );
                }
            }
            PathSegment::Close => append_contour(&mut result, &mut contour, &clip),
        }
    }
    append_contour(&mut result, &mut contour, &clip);
    result.finish()
}

type ExactPoint = [Coordinate; 2];

struct TileProjection {
    origin: [f64; 2],
    scale: f64,
}

impl TileProjection {
    fn new(path: &Path, placement: &Placement<'_>, offset: &WorldPoint, ppp: f32) -> Option<Self> {
        let zoom = placement.camera.zoom;
        let scale = zoom.units_on_screen(placement.scale, placement.unit) * f64::from(ppp);
        let origin = [&offset.x, &offset.y]
            .map(|axis| zoom.exact_screen_length(axis).scaled(0) * f64::from(ppp));
        let bounds = path.bounds();
        let local = [bounds.left(), bounds.right(), bounds.top(), bounds.bottom()]
            .into_iter()
            .map(f32::abs)
            .fold(0.0, f32::max);
        // After exact translation, this range keeps f64 rounding well below a pixel.
        let limit = (1_u64 << 28) as f64;
        (scale > 0.0
            && origin
                .iter()
                .all(|value| value.abs() + f64::from(local) * scale < limit))
        .then_some(Self { origin, scale })
    }

    fn project(&self, point: Point) -> [f64; 2] {
        [
            f64::from(point.x).mul_add(self.scale, self.origin[0]),
            f64::from(point.y).mul_add(self.scale, self.origin[1]),
        ]
    }

    fn nearby_path(&self, path: &Path) -> Option<Path> {
        let bounds = path.bounds();
        let corners = [
            Point::from_xy(bounds.left(), bounds.top()),
            Point::from_xy(bounds.right(), bounds.bottom()),
        ];
        if !corners
            .into_iter()
            .flat_map(|point| self.project(point))
            .all(|value| value.abs() < 8192.0)
        {
            return None;
        }

        let project = |point| self.project(point).map(|value| value as f32);
        let mut builder = PathBuilder::new();
        for segment in path.segments() {
            match segment {
                PathSegment::MoveTo(point) => {
                    let [x, y] = project(point);
                    builder.move_to(x, y);
                }
                PathSegment::LineTo(point) => {
                    let [x, y] = project(point);
                    builder.line_to(x, y);
                }
                PathSegment::QuadTo(control, point) => {
                    let [cx, cy] = project(control);
                    let [x, y] = project(point);
                    builder.quad_to(cx, cy, x, y);
                }
                PathSegment::CubicTo(first, second, point) => {
                    let [cx1, cy1] = project(first);
                    let [cx2, cy2] = project(second);
                    let [x, y] = project(point);
                    builder.cubic_to(cx1, cy1, cx2, cy2, x, y);
                }
                PathSegment::Close => builder.close(),
            }
        }
        builder.finish()
    }
}

fn clip_linear(path: &Path, projection: TileProjection, extent: Vec2) -> Option<Path> {
    let mut result = PathBuilder::new();
    let mut contour = Vec::new();
    let mut append = |contour: &mut Vec<[f64; 2]>| {
        if contour.len() < 3 {
            contour.clear();
            return;
        }
        let mut points = std::mem::take(contour);
        for (axis, extent) in [f64::from(extent.x), f64::from(extent.y)]
            .into_iter()
            .enumerate()
        {
            points = clip_half_plane(points, axis, -1.0, true, linear_crossing);
            points = clip_half_plane(points, axis, extent + 1.0, false, linear_crossing);
        }
        append_points(
            &mut result,
            points
                .into_iter()
                .map(|point| point.map(|value| value as f32)),
        );
    };
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(start) => {
                append(&mut contour);
                contour.push(projection.project(start));
            }
            PathSegment::LineTo(end) => contour.push(projection.project(end)),
            PathSegment::Close => append(&mut contour),
            _ => unreachable!("contour polygonal"),
        }
    }
    append(&mut contour);
    result.finish()
}

pub(super) fn linear_crossing(from: &[f64; 2], to: &[f64; 2], axis: usize, edge: &f64) -> [f64; 2] {
    let other = 1 - axis;
    let ratio = (*edge - from[axis]) / (to[axis] - from[axis]);
    let mut crossing = *from;
    crossing[axis] = *edge;
    crossing[other] = (to[other] - from[other]).mul_add(ratio, from[other]);
    crossing
}

fn flatten<const N: usize>(
    contour: &mut Vec<ExactPoint>,
    limits: &[[Coordinate; 2]; 2],
    curve: [ExactPoint; N],
) {
    let mut pending = vec![curve];
    while let Some(mut control) = pending.pop() {
        let offscreen = (0..2).any(|axis| {
            control.iter().all(|point| point[axis] < limits[axis][0])
                || control.iter().all(|point| point[axis] > limits[axis][1])
        });
        let flat = || {
            control.windows(3).all(|triple| {
                (0..2).all(|axis| {
                    let first = &triple[1][axis] - &triple[0][axis];
                    let second = &triple[2][axis] - &triple[1][axis];
                    (&second - &first).scaled(0).abs() <= 0.125
                })
            })
        };
        if offscreen || flat() {
            contour.push(control[N - 1].clone());
            continue;
        }
        let mut left = control.clone();
        let mut right = control.clone();
        for level in 1..N {
            for i in 0..N - level {
                control[i] = std::array::from_fn(|axis| {
                    (&control[i][axis] + &control[i + 1][axis]).shift(-1)
                });
            }
            left[level] = control[0].clone();
            right[N - level - 1] = control[N - level - 1].clone();
        }
        pending.push(right);
        pending.push(left);
    }
}

fn append_contour(
    result: &mut PathBuilder,
    contour: &mut Vec<ExactPoint>,
    limits: &[[Coordinate; 2]; 2],
) {
    if contour.len() < 3
        || (0..2).any(|axis| {
            contour.iter().all(|p| p[axis] < limits[axis][0])
                || contour.iter().all(|p| p[axis] > limits[axis][1])
        })
    {
        contour.clear();
        return;
    }
    let mut vertices: Vec<_> = contour
        .drain(..)
        .map(|point| point.map(|axis| axis.rational()))
        .collect();
    for (axis, [min, max]) in limits.iter().enumerate() {
        vertices = clip_half_plane(vertices, axis, min.rational(), true, rational_crossing);
        vertices = clip_half_plane(vertices, axis, max.rational(), false, rational_crossing);
    }
    let points = vertices
        .into_iter()
        .map(|point| point.map(|axis| axis.to_f32().expect("point dans la tuile")));
    append_points(result, points);
}

fn append_points(result: &mut PathBuilder, mut points: impl Iterator<Item = [f32; 2]>) {
    if let Some([x, y]) = points.next() {
        result.move_to(x, y);
        for [x, y] in points {
            result.line_to(x, y);
        }
        result.close();
    }
}

pub(super) fn rational_crossing(
    from: &[BigRational; 2],
    to: &[BigRational; 2],
    axis: usize,
    edge: &BigRational,
) -> [BigRational; 2] {
    let other = 1 - axis;
    let ratio = (edge - &from[axis]) / (&to[axis] - &from[axis]);
    let mut crossing = from.clone();
    crossing[axis] = edge.clone();
    crossing[other] = &from[other] + (&to[other] - &from[other]) * ratio;
    crossing
}

pub(super) fn clip_half_plane<T: PartialOrd + Clone>(
    vertices: Vec<[T; 2]>,
    axis: usize,
    edge: T,
    keep_above: bool,
    crossing: impl Fn(&[T; 2], &[T; 2], usize, &T) -> [T; 2],
) -> Vec<[T; 2]> {
    let Some(mut previous) = vertices.last() else {
        return vertices;
    };
    let inside = |point: &[T; 2]| {
        if keep_above {
            point[axis] >= edge
        } else {
            point[axis] <= edge
        }
    };
    let mut was_inside = inside(previous);
    let mut result = Vec::new();
    for point in &vertices {
        let is_inside = inside(point);
        if is_inside != was_inside {
            result.push(crossing(previous, point, axis, &edge));
        }
        if is_inside {
            result.push(point.clone());
        }
        previous = point;
        was_inside = is_inside;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{
        camera::{Camera, Zoom},
        coordinates::WorldPoint,
    };
    use egui::{Pos2, Vec2, pos2};
    use resvg::tiny_skia::{FillRule, Paint, Pixmap, Transform};

    #[test]
    fn the_linear_clipper_preserves_a_hole_at_magnification() {
        let mut outline = PathBuilder::new();
        for (min, max) in [(-40.0, 40.0), (-0.5, 0.5)] {
            outline.push_rect(resvg::tiny_skia::Rect::from_ltrb(min, min, max, max).unwrap());
        }
        let outline = outline.finish().unwrap();
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(128.0));
        let mut camera = Camera {
            center: WorldPoint::from_units(0.5, 0.0),
            ..Camera::default()
        };
        camera.zoom_at(160_000.0, viewport.center(), viewport);
        let placement = Placement {
            camera: &camera,
            viewport,
            origin: &WorldPoint::ZERO,
            scale: Zoom::default(),
            unit: 1.0,
        };
        let path = clip(&outline, &placement, viewport, 1.0).unwrap();
        let mut pixels = Pixmap::new(128, 128).unwrap();
        pixels.fill_path(
            &path,
            &Paint::default(),
            FillRule::EvenOdd,
            Transform::identity(),
            None,
        );
        assert_eq!(pixels.pixel(25, 64).unwrap().alpha(), 0);
        assert_eq!(pixels.pixel(100, 64).unwrap().alpha(), 255);
    }

    #[test]
    fn clips_a_curved_outline_at_extreme_zoom() {
        let path = PathBuilder::from_circle(2.0, 2.0, 1.0).unwrap();
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(64.0));
        let mut camera = Camera {
            center: WorldPoint::from_units(3.0, 2.0),
            ..Camera::default()
        };
        for _ in 0..200 {
            camera.zoom_at(2.0, viewport.center(), viewport);
        }
        let placement = Placement {
            camera: &camera,
            viewport,
            origin: &WorldPoint::ZERO,
            scale: Zoom::default(),
            unit: 1.0,
        };
        let path = clip(&path, &placement, viewport, 1.0).unwrap();
        let mut pixels = Pixmap::new(64, 64).unwrap();
        pixels.fill_path(
            &path,
            &Paint::default(),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        assert_eq!(pixels.pixel(12, 32).unwrap().alpha(), 255);
        assert_eq!(pixels.pixel(52, 32).unwrap().alpha(), 0);
        assert!(viewport.contains(pos2(path.bounds().right(), 32.0)));
    }
}
