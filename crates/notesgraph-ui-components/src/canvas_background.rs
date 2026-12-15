use egui::{Color32, Painter, Rect};

use crate::{
    board::camera::{Background, Camera},
    theme::Palette,
};

pub fn paint_canvas_background(
    painter: &Painter,
    camera: &Camera,
    viewport: Rect,
    background: Background,
    locked_dot_level: Option<i32>,
    palette: Palette,
) -> Palette {
    if background.is_grid() {
        camera.paint_grid(
            painter,
            viewport,
            palette.canvas,
            palette.dots,
            locked_dot_level,
        );
        palette
    } else {
        let dark = background == Background::Black;
        painter.rect_filled(
            viewport,
            0.0,
            if dark { Color32::BLACK } else { Color32::WHITE },
        );
        Palette::new(dark)
    }
}
