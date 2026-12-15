use egui::{Pos2, Rect};

#[derive(Clone)]
pub struct CutOutline {
    pub points: Vec<Pos2>,
    pub bounds: Rect,
}

impl CutOutline {
    pub fn new(points: Vec<Pos2>) -> Option<Self> {
        (points.len() >= 3).then(|| Self {
            bounds: Rect::from_points(&points),
            points,
        })
    }

    pub fn with_bounds(points: Vec<Pos2>, bounds: Rect) -> Self {
        Self { points, bounds }
    }

    pub fn contains(&self, point: Pos2) -> bool {
        self.bounds.contains(point) && self.encloses_sweep(point, point, 0.0)
    }

    pub fn covers(&self, rect: Rect) -> bool {
        [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ]
        .into_iter()
        .all(|corner| self.contains(corner))
    }

    pub fn encloses_sweep(&self, start: Pos2, end: Pos2, radius: f32) -> bool {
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
