use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Background {
    #[default]
    Grid,
    White,
    Black,
}

impl Background {
    pub fn label(self) -> &'static str {
        match self {
            Self::Grid => "Grille",
            Self::White => "Blanc",
            Self::Black => "Noir",
        }
    }

    pub fn is_grid(&self) -> bool {
        *self == Self::Grid
    }
}

#[derive(Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Camera {
    pub center: Pos2,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            center: Pos2::ZERO,
            zoom: 1.0,
        }
    }
}

impl Camera {
    pub fn is_valid(self) -> bool {
        self.center.x.is_finite() && self.center.y.is_finite() && (0.08..=8.0).contains(&self.zoom)
    }

    pub fn to_screen(self, world: Pos2, viewport: Rect) -> Pos2 {
        viewport.center() + (world - self.center) * self.zoom
    }

    pub fn to_world(self, screen: Pos2, viewport: Rect) -> Pos2 {
        self.center + (screen - viewport.center()) / self.zoom
    }

    pub fn pan(&mut self, delta: Vec2) {
        self.center -= delta / self.zoom;
    }

    pub fn zoom_at(&mut self, factor: f32, anchor: Pos2, viewport: Rect) {
        let world_anchor = self.to_world(anchor, viewport);
        self.zoom = (self.zoom * factor).clamp(0.08, 8.0);
        self.center += world_anchor - self.to_world(anchor, viewport);
    }

    pub fn paint_grid(self, painter: &Painter, viewport: Rect, background: Color32, dots: Color32) {
        painter.rect_filled(viewport, 0.0, background);
        let spacing = 32.0 * self.zoom;
        let spacing = spacing * 2.0_f32.powf((22.0 / spacing).log2().ceil());
        let origin = self.to_screen(Pos2::ZERO, viewport);
        let offset = origin - viewport.min;
        let first =
            viewport.min + Vec2::new(offset.x.rem_euclid(spacing), offset.y.rem_euclid(spacing));
        let columns = ((viewport.right() - first.x) / spacing).floor() as i32;
        let rows = ((viewport.bottom() - first.y) / spacing).floor() as i32;

        for column in 0..=columns {
            for row in 0..=rows {
                painter.circle_filled(
                    first + Vec2::new(column as f32 * spacing, row as f32 * spacing),
                    1.0,
                    dots,
                );
            }
        }

        let marker = Stroke::new(1.0_f32, dots);
        painter.hline(origin.x - 6.0..=origin.x + 6.0, origin.y, marker);
        painter.vline(origin.x, origin.y - 6.0..=origin.y + 6.0, marker);
    }
}
