use egui::{Pos2, Rect};
use num_rational::BigRational;
use num_traits::ToPrimitive;
use resvg::tiny_skia::{Path, PathBuilder, PathSegment, Point};

use super::{coordinates::Coordinate, vector::Placement};

/// Keep control points exact until the outline has been clipped to a small
/// tile. A single glyph can be much wider than the precision of a screen f32.
pub(super) fn clip(path: &Path, placement: &Placement<'_>, tile: Rect, ppp: f32) -> Option<Path> {
    let origin = placement.camera.to_world(tile.min, placement.viewport);
    let density = Coordinate::from_float(f64::from(ppp));
    let project = |point: Point| {
        let delta = placement
            .world(Pos2::new(point.x, point.y))
            .difference(&origin);
        [
            &placement.camera.zoom.exact_screen_length(&delta.x) * &density,
            &placement.camera.zoom.exact_screen_length(&delta.y) * &density,
        ]
    };
    let extent = tile.size() * ppp;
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
        vertices = clip_half_plane(vertices, axis, min.rational(), true);
        vertices = clip_half_plane(vertices, axis, max.rational(), false);
    }
    let mut points = vertices
        .into_iter()
        .map(|point| point.map(|axis| axis.to_f32().expect("point dans la tuile")));
    if let Some([x, y]) = points.next() {
        result.move_to(x, y);
        for [x, y] in points {
            result.line_to(x, y);
        }
        result.close();
    }
}

fn clip_half_plane(
    vertices: Vec<[BigRational; 2]>,
    axis: usize,
    edge: BigRational,
    keep_above: bool,
) -> Vec<[BigRational; 2]> {
    let Some(mut previous) = vertices.last() else {
        return vertices;
    };
    let inside = |point: &[BigRational; 2]| {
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
            let other = 1 - axis;
            let ratio = (&edge - &previous[axis]) / (&point[axis] - &previous[axis]);
            let mut crossing = previous.clone();
            crossing[axis] = edge.clone();
            crossing[other] = &previous[other] + (&point[other] - &previous[other]) * ratio;
            result.push(crossing);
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
    use egui::{Vec2, pos2};
    use resvg::tiny_skia::{FillRule, Paint, Pixmap, Transform};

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
