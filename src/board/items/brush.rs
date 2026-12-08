use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2};
use num_rational::BigRational;
use num_traits::{One, ToPrimitive, Zero};

use super::{ItemGeometry, stroke_mesh};
use crate::board::{
    camera::Camera,
    coordinates::{Coordinate, WorldPoint},
};

pub(super) fn paint(
    painter: &Painter,
    camera: &Camera,
    viewport: Rect,
    paths: &[&[WorldPoint]],
    width: &Coordinate,
    ink: Color32,
) -> ItemGeometry {
    let radius = width.clone().shift(-1);
    let margin = viewport.expand(1.0 / painter.pixels_per_point());
    let min = camera.to_world(margin.min, viewport);
    let max = camera.to_world(margin.max, viewport);
    let origin = viewport.center().to_vec2();
    let local = viewport.translate(-origin);
    let screen_radius = camera.zoom.screen_length(&radius);
    let extent = viewport.size().length();
    let pixels_per_point = painter.pixels_per_point();
    // At very high magnifications the cap is flat to a fraction of a screen pixel.
    let sample_interior = screen_radius < extent * extent * pixels_per_point;

    let mut polygons = Vec::new();
    let mut paint_segment = |start: &WorldPoint, end: &WorldPoint| {
        let overlaps = |first: &Coordinate, second: &Coordinate, lo, hi| {
            &(first.max(second) + &radius) >= lo && &(first.min(second) - &radius) <= hi
        };
        if !overlaps(&start.x, &end.x, &min.x, &max.x)
            || !overlaps(&start.y, &end.y, &min.y, &max.y)
        {
            return false;
        }
        let capsule = Capsule::new(camera, start, end, &radius);
        let mut polygon = capsule.clip(local, pixels_per_point, sample_interior);
        if polygon.len() < 3 {
            return false;
        }
        let fills_view = polygon == corners(local);
        for point in &mut polygon {
            *point += origin;
        }
        if ink.is_opaque() {
            painter.add(Shape::convex_polygon(polygon.clone(), ink, Stroke::NONE));
        }
        polygons.push(polygon);
        fills_view && ink.is_opaque()
    };

    for points in paths {
        let covers_view = match points {
            [point] => paint_segment(point, point),
            points => points
                .windows(2)
                .any(|pair| paint_segment(&pair[0], &pair[1])),
        };
        if covers_view {
            break;
        }
    }
    let geometry = ItemGeometry::footprints(polygons);
    if !ink.is_opaque() {
        geometry.paint_translucent_brush(painter, ink);
    }
    geometry
}

pub(super) fn paint_projected(painter: &Painter, runs: &[Vec<Pos2>], width: f32, ink: Color32) {
    let pixels_per_point = painter.pixels_per_point();
    if stroke_mesh::suitable(width * pixels_per_point, ink) {
        let mesh = stroke_mesh::build(runs.iter().map(Vec::as_slice), width, pixels_per_point, ink);
        painter.add(Shape::mesh(mesh));
        return;
    }
    let radius = width * 0.5;
    let physical_radius = radius * painter.pixels_per_point();
    if physical_radius < 0.5 {
        for run in runs {
            if let [point] = run.as_slice() {
                painter.circle_filled(*point, radius, ink);
            }
            for segment in run.windows(2) {
                if segment[0] == segment[1] {
                    painter.circle_filled(segment[0], radius, ink);
                } else {
                    painter.line_segment([segment[0], segment[1]], Stroke::new(width, ink));
                }
            }
        }
        return;
    }

    // Use round caps and joins at every scale. The arc error stays below 1/8 pixel.
    let steps = (std::f32::consts::PI * physical_radius.sqrt())
        .ceil()
        .max(4.0) as usize;
    for run in runs {
        if let [point] = run.as_slice() {
            if physical_radius <= 12.0 {
                painter.circle_filled(*point, radius, ink);
            } else {
                painter.add(projected_capsule(*point, *point, radius, steps, ink));
            }
        }
        for pair in run.windows(2) {
            painter.add(projected_capsule(pair[0], pair[1], radius, steps, ink));
        }
    }
}

fn projected_capsule(start: Pos2, end: Pos2, radius: f32, steps: usize, color: Color32) -> Shape {
    Shape::convex_polygon(
        capsule_outline(start, end, radius, steps),
        color,
        Stroke::NONE,
    )
}

pub(super) fn capsule_outline(start: Pos2, end: Pos2, radius: f32, steps: usize) -> Vec<Pos2> {
    let direction = end - start;
    let angle = direction.y.atan2(direction.x) - std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::PI / steps as f32;
    let mut outline = Vec::with_capacity(2 * (steps + 1));
    for (center, base) in [(end, angle), (start, angle + std::f32::consts::PI)] {
        for index in 0..=steps {
            let normal = Vec2::angled(base + index as f32 * sweep);
            outline.push(center + normal * radius);
        }
    }
    outline
}

pub(super) struct Capsule {
    start: [Coordinate; 2],
    end: [Coordinate; 2],
    delta: [Coordinate; 2],
    length_squared: Coordinate,
    radius_squared: Coordinate,
    cross_limit: Coordinate,
}

impl Capsule {
    pub(super) fn new(
        camera: &Camera,
        start: &WorldPoint,
        end: &WorldPoint,
        radius: &Coordinate,
    ) -> Self {
        let project = |point: &WorldPoint| {
            let delta = point.difference(&camera.center);
            [
                camera.zoom.exact_screen_length(&delta.x),
                camera.zoom.exact_screen_length(&delta.y),
            ]
        };
        let start = project(start);
        let end = project(end);
        let delta = [&end[0] - &start[0], &end[1] - &start[1]];
        let length_squared = squared_length([&delta[0], &delta[1]]);
        let radius = camera.zoom.exact_screen_length(radius);
        let radius_squared = &radius * &radius;
        let cross_limit = &radius_squared * &length_squared;
        Self {
            start,
            end,
            delta,
            length_squared,
            radius_squared,
            cross_limit,
        }
    }

    fn contains(&self, point: [&Coordinate; 2]) -> bool {
        let [x, y] = [point[0] - &self.start[0], point[1] - &self.start[1]];
        let along = &(&x * &self.delta[0]) + &(&y * &self.delta[1]);
        if along <= Coordinate::ZERO {
            squared_length([&x, &y]) <= self.radius_squared
        } else if along >= self.length_squared {
            let [x, y] = [point[0] - &self.end[0], point[1] - &self.end[1]];
            squared_length([&x, &y]) <= self.radius_squared
        } else {
            let cross = &(&x * &self.delta[1]) - &(&y * &self.delta[0]);
            &cross * &cross <= self.cross_limit
        }
    }

    pub(super) fn clip(
        &self,
        rect: Rect,
        pixels_per_point: f32,
        sample_interior: bool,
    ) -> Vec<Pos2> {
        let corners = corners(rect);
        if corners
            .iter()
            .all(|p| self.contains([&exact(p.x), &exact(p.y)]))
        {
            return corners.to_vec();
        }
        let mut points = Vec::new();
        let tolerance = 0.125 / pixels_per_point;
        for axis in 0..2 {
            let along = [rect.x_range(), rect.y_range()][axis];
            let across = [rect.y_range(), rect.x_range()][axis];
            let steps = if sample_interior {
                (across.span() * pixels_per_point / 48.0).ceil().max(1.0) as u32
            } else {
                1
            };
            for step in 0..=steps {
                let ordinate = egui::lerp(across, step as f32 / steps as f32);
                if let Some([first, last]) =
                    self.edge(axis, ordinate, along.min, along.max, tolerance)
                {
                    if axis == 0 {
                        points.extend([pos2(first, ordinate), pos2(last, ordinate)]);
                    } else {
                        points.extend([pos2(ordinate, first), pos2(ordinate, last)]);
                    }
                }
            }
        }
        convex_hull(points)
    }

    fn edge(
        &self,
        axis: usize,
        ordinate: f32,
        min: f32,
        max: f32,
        tolerance: f32,
    ) -> Option<[f32; 2]> {
        let other = 1 - axis;
        let ordinate = exact(ordinate);
        let minimum = exact(min);
        let maximum = exact(max);
        let on_slice = |along: &Coordinate| {
            self.contains(if axis == 0 {
                [along, &ordinate]
            } else {
                [&ordinate, along]
            })
        };

        // Find the closest location on this slice before searching for its two crossings.
        let seed = if self.delta[other] == Coordinate::ZERO {
            self.start[axis]
                .clone()
                .min(self.end[axis].clone())
                .clamp(minimum.clone(), maximum.clone())
                .scaled(0) as f32
        } else {
            let t = ((&ordinate - &self.start[other]).rational() / self.delta[other].rational())
                .clamp(BigRational::zero(), BigRational::one());
            (self.start[axis].rational() + self.delta[axis].rational() * t)
                .clamp(minimum.rational(), maximum.rational())
                .to_f32()
                .expect("point dans la fenêtre")
        };
        if !on_slice(&exact(seed)) {
            return None;
        }
        let crossing = |end: f32, exact_end: &Coordinate| {
            if on_slice(exact_end) {
                return end;
            }
            let mut inside = seed;
            let mut outside = end;
            while (inside - outside).abs() > tolerance {
                let mid = (inside + outside) * 0.5;
                if on_slice(&exact(mid)) {
                    inside = mid;
                } else {
                    outside = mid;
                }
            }
            (inside + outside) * 0.5
        };
        Some([crossing(min, &minimum), crossing(max, &maximum)])
    }
}

fn exact(screen: f32) -> Coordinate {
    Coordinate::from_float(f64::from(screen))
}

fn squared_length([x, y]: [&Coordinate; 2]) -> Coordinate {
    &(x * x) + &(y * y)
}

fn corners(rect: Rect) -> [Pos2; 4] {
    [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
}

fn convex_hull(mut points: Vec<Pos2>) -> Vec<Pos2> {
    points.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y)));
    points.dedup();

    fn half(points: impl Iterator<Item = Pos2>) -> Vec<Pos2> {
        let mut hull: Vec<Pos2> = Vec::new();
        for point in points {
            while let [.., previous, last] = hull.as_slice() {
                let first = *last - *previous;
                let second = point - *last;
                if first.x * second.y > first.y * second.x {
                    break;
                }
                hull.pop();
            }
            hull.push(point);
        }
        hull.pop();
        hull
    }
    let mut hull = half(points.iter().copied());
    hull.extend(half(points.iter().rev().copied()));
    hull
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, LayerId, RawInput};

    #[test]
    fn huge_pen_cap_remains_visible_beside_its_offscreen_centre() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let mut camera = Camera {
            center: WorldPoint::from_units(1.0, 0.0),
            ..Camera::default()
        };
        for _ in 0..1200 {
            camera.zoom_at(2.0, viewport.center(), viewport);
        }
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let width = Coordinate::from_float(2.0);
            for stroke in [
                vec![WorldPoint::ZERO],
                vec![WorldPoint::from_units(-2.0, -1.0), WorldPoint::ZERO],
                vec![
                    WorldPoint::from_units(0.0, -1.0),
                    WorldPoint::from_units(0.0, 1.0),
                ],
            ] {
                let shape = paint(
                    &painter,
                    &camera,
                    viewport,
                    &[&stroke],
                    &width,
                    Color32::WHITE,
                );
                assert!(shape.contains(viewport.center() - Vec2::new(2.0, 0.0)));
                assert!(!shape.contains(viewport.center() + Vec2::new(2.0, 0.0)));
            }
        });
    }
}
