use eframe::egui::{Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

use crate::{app::Palette, canvas::Camera, formula::Formula};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Text,
    Latex,
}

pub struct TextNote {
    pub position: Pos2,
    pub source: String,
    pub kind: NoteKind,
    formula: Option<(Color32, Result<Formula, String>)>,
}

impl TextNote {
    pub fn new(position: Pos2, source: String, kind: NoteKind) -> Self {
        Self {
            position,
            source,
            kind,
            formula: None,
        }
    }

    pub fn prepare_formula(
        &mut self,
        ctx: &eframe::egui::Context,
        ink: Color32,
    ) -> Result<(), String> {
        if self.kind == NoteKind::Text {
            return Ok(());
        }
        let (_, result) = self
            .formula
            .insert((ink, Formula::render(ctx, &self.source, ink)));
        result.as_ref().map(|_| ()).map_err(Clone::clone)
    }

    pub fn paint(
        &mut self,
        painter: &Painter,
        camera: Camera,
        viewport: Rect,
        palette: Palette,
    ) -> Rect {
        let start = camera.to_screen(self.position, viewport);
        let padding = 14.0 * camera.zoom;
        if self.kind == NoteKind::Latex {
            if self
                .formula
                .as_ref()
                .is_none_or(|(ink, _)| *ink != palette.ink)
            {
                let _ = self.prepare_formula(painter.ctx(), palette.ink);
            }
            if let Some((_, Ok(formula))) = &self.formula {
                let size = formula.size * camera.zoom;
                let bounds = Rect::from_min_size(start, size + Vec2::splat(2.0 * padding));
                if viewport.intersects(bounds) {
                    paint_card(painter, bounds, palette);
                    painter.image(
                        formula.texture.id(),
                        Rect::from_min_size(start + Vec2::splat(padding), size),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                return bounds;
            }
        }

        let width = 266.0 * camera.zoom;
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

pub enum Item {
    Note(TextNote),
    Ink(Vec<Pos2>),
}

pub fn paint_ink(points: &[Pos2], painter: &Painter, camera: Camera, viewport: Rect, ink: Color32) {
    let width = (2.6 * camera.zoom).max(0.9);
    match points {
        [] => {}
        [single] => {
            painter.circle_filled(camera.to_screen(*single, viewport), width * 0.5, ink);
        }
        _ => {
            let path = points
                .iter()
                .map(|&point| camera.to_screen(point, viewport))
                .collect();
            painter.add(Shape::line(path, Stroke::new(width, ink)));
        }
    }
}
