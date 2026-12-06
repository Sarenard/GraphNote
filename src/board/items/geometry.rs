use egui::{Pos2, Rect, Vec2};

pub struct ItemGeometry {
    pub bounds: Rect,
    pub(super) shape: ShapeHit,
}

pub(super) enum ShapeHit {
    Card,
    Path { runs: Vec<Vec<Pos2>>, width: f32 },
}

impl ItemGeometry {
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
        }
    }
}
