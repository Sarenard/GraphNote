use eframe::egui::{Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::{app::Palette, canvas::Camera};

pub struct TextNote {
    pub position: Pos2,
    pub source: String,
}

impl TextNote {
    pub fn paint(
        &self,
        painter: &Painter,
        camera: Camera,
        viewport: Rect,
        palette: Palette,
    ) -> Rect {
        let start = camera.to_screen(self.position, viewport);
        let width = 266.0 * camera.zoom;
        let padding = 14.0 * camera.zoom;
        let font = FontId::proportional(17.0 * camera.zoom);
        let text = painter.layout(
            self.source.clone(),
            font,
            palette.ink,
            width - 2.0 * padding,
        );
        let height = (text.size().y + 2.0 * padding).max(56.0 * camera.zoom);
        let bounds = Rect::from_min_size(start, Vec2::new(width, height));
        if viewport.intersects(bounds) {
            paint_card(painter, bounds, palette);
            painter.galley(start + Vec2::splat(padding), text, palette.ink);
        }
        bounds
    }
}

fn paint_card(painter: &Painter, bounds: Rect, palette: Palette) {
    painter.rect(
        bounds,
        7.0,
        palette.chrome,
        Stroke::new(1.0_f32, palette.border),
        StrokeKind::Inside,
    );
}

pub const ACCENT: Color32 = Color32::from_rgb(79, 156, 133);
