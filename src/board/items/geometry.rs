use egui::{Color32, Painter, Pos2, Rect, Vec2};

use super::brush;

pub struct ItemGeometry {
    pub bounds: Rect,
    pub(super) shape: ShapeHit,
}

pub(super) enum ShapeHit {
    Card,
    Path { runs: Vec<Vec<Pos2>>, width: f32 },
    Footprints(Vec<Vec<Pos2>>),
}

impl ItemGeometry {
    pub(super) fn paint_brush(&self, painter: &Painter, ink: Color32) {
        if self.bounds.size().max_elem() * painter.pixels_per_point() >= 1.0
            && let ShapeHit::Path { runs, width } = &self.shape
        {
            brush::paint_projected(painter, runs, *width, ink);
        }
    }

    pub(super) fn path(runs: Vec<Vec<Pos2>>, width: f32) -> Self {
        let bounds = runs.iter().fold(Rect::NOTHING, |bounds, run| {
            bounds.union(Rect::from_points(run))
        });
        Self {
            bounds: if bounds.is_negative() {
                bounds
            } else {
                bounds.expand(width * 0.5)
            },
            shape: ShapeHit::Path { runs, width },
        }
    }

    pub fn contains(&self, position: Pos2) -> bool {
        match &self.shape {
            ShapeHit::Card => self.bounds.contains(position),
            ShapeHit::Path { runs, width } => {
                let tolerance = 5.0 + width * 0.5;
                self.bounds.expand(5.0).contains(position)
                    && runs.iter().any(|run| match run.as_slice() {
                        [single] => single.distance(position) <= tolerance,
                        points => points.windows(2).any(|segment| {
                            let [start, end] = [segment[0], segment[1]];
                            let line = end - start;
                            let t = if line == Vec2::ZERO {
                                0.0
                            } else {
                                ((position - start).dot(line) / line.length_sq()).clamp(0.0, 1.0)
                            };
                            position.distance(start + line * t) <= tolerance
                        }),
                    })
            }
            ShapeHit::Footprints(polygons) => {
                self.bounds.contains(position)
                    && polygons
                        .iter()
                        .any(|polygon| inside_polygon(polygon, position))
            }
        }
    }

    pub fn intersects(&self, area: Rect) -> bool {
        if !self.bounds.intersects(area) {
            return false;
        }
        match &self.shape {
            ShapeHit::Card => true,
            ShapeHit::Path { runs, width } => {
                let area = area.expand(width * 0.5);
                runs.iter().any(|run| match run.as_slice() {
                    [single] => area.contains(*single),
                    points => points.windows(2).any(|segment| {
                        let [start, end] = [segment[0], segment[1]];
                        area.intersects(Rect::from_two_pos(start, end))
                            && (start == end
                                || area.intersects_ray(start, (end - start).normalized()))
                    }),
                })
            }
            ShapeHit::Footprints(polygons) => polygons.iter().any(|polygon| {
                [
                    area.left_top(),
                    area.right_top(),
                    area.right_bottom(),
                    area.left_bottom(),
                ]
                .into_iter()
                .any(|point| inside_polygon(polygon, point))
                    || edges(polygon).any(|(start, end)| {
                        area.intersects(Rect::from_two_pos(start, end))
                            && (start == end
                                || area.intersects_ray(start, (end - start).normalized()))
                    })
            }),
        }
    }

    pub fn touches_segment(&self, start: Pos2, end: Pos2, radius: f32) -> bool {
        let hits_rect = |rect: Rect| {
            rect.intersects(Rect::from_two_pos(start, end))
                && (start == end || rect.intersects_ray(start, (end - start).normalized()))
        };
        if !hits_rect(self.bounds.expand(radius)) {
            return false;
        }
        match &self.shape {
            ShapeHit::Card => true,
            ShapeHit::Path { runs, width } => {
                let radius = radius + width * 0.5;
                runs.iter().any(|run| match run.as_slice() {
                    [point] => point_segment_distance_sq(*point, start, end) <= radius * radius,
                    points => edges_open(points)
                        .any(|(from, to)| segments_touch(start, end, from, to, radius)),
                })
            }
            ShapeHit::Footprints(polygons) => polygons.iter().any(|polygon| {
                inside_polygon(polygon, start)
                    || inside_polygon(polygon, end)
                    || edges(polygon).any(|(from, to)| segments_touch(start, end, from, to, radius))
            }),
        }
    }

    pub(super) fn footprints(polygons: Vec<Vec<Pos2>>) -> Self {
        let bounds = polygons.iter().fold(Rect::NOTHING, |bounds, polygon| {
            bounds.union(Rect::from_points(polygon))
        });
        Self {
            bounds,
            shape: ShapeHit::Footprints(polygons),
        }
    }
}

fn edges_open(points: &[Pos2]) -> impl Iterator<Item = (Pos2, Pos2)> {
    points.iter().copied().zip(points.iter().copied().skip(1))
}

fn point_segment_distance_sq(point: Pos2, from: Pos2, to: Pos2) -> f32 {
    let delta = to - from;
    let length = delta.length_sq();
    if length == 0.0 {
        (point - from).length_sq()
    } else {
        let along = ((point - from).dot(delta) / length).clamp(0.0, 1.0);
        (point - (from + along * delta)).length_sq()
    }
}

fn segments_touch(a: Pos2, b: Pos2, c: Pos2, d: Pos2, radius: f32) -> bool {
    let [first, second] = [b - a, d - c];
    let cross = |left: Vec2, right: Vec2| left.x * right.y - left.y * right.x;
    let determinant = cross(first, second);
    if determinant != 0.0
        && (0.0..=1.0).contains(&(cross(c - a, second) / determinant))
        && (0.0..=1.0).contains(&(cross(c - a, first) / determinant))
    {
        return true;
    }
    [
        point_segment_distance_sq(a, c, d),
        point_segment_distance_sq(b, c, d),
        point_segment_distance_sq(c, a, b),
        point_segment_distance_sq(d, a, b),
    ]
    .into_iter()
    .any(|distance| distance <= radius * radius)
}

fn edges(polygon: &[Pos2]) -> impl Iterator<Item = (Pos2, Pos2)> {
    polygon
        .iter()
        .copied()
        .zip(polygon.iter().copied().cycle().skip(1))
}

fn inside_polygon(polygon: &[Pos2], point: Pos2) -> bool {
    edges(polygon).all(|(start, end)| {
        let edge = end - start;
        let offset = point - start;
        edge.x * offset.y >= edge.y * offset.x
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn a_fast_eraser_sweep_hits_the_stroke_between_pointer_events() {
        let line = ItemGeometry::path(vec![vec![pos2(45.0, 10.0), pos2(45.0, 90.0)]], 2.0);
        assert!(line.touches_segment(pos2(0.0, 50.0), pos2(100.0, 50.0), 9.0));
        assert!(!line.touches_segment(pos2(0.0, -2.0), pos2(100.0, -2.0), 9.0));
    }
}
