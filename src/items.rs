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
    Drawing(Drawing),
}

pub enum Drawing {
    Freehand(Vec<Pos2>),
    Arrow { start: Pos2, end: Pos2 },
}

impl Drawing {
    pub fn extend(&mut self, point: Pos2, zoom: f32) {
        match self {
            Self::Freehand(points) => {
                if points
                    .last()
                    .is_none_or(|last| last.distance(point) * zoom >= 0.75)
                {
                    points.push(point);
                }
            }
            Self::Arrow { end, .. } => *end = point,
        }
    }

    pub fn is_visible(&self, zoom: f32) -> bool {
        match self {
            Self::Freehand(points) => !points.is_empty(),
            Self::Arrow { start, end } => start.distance(*end) * zoom >= 5.0,
        }
    }

    pub fn paint(&self, painter: &Painter, camera: Camera, viewport: Rect, ink: Color32) {
        let stroke = Stroke::new((2.6 * camera.zoom).max(0.9), ink);
        let screen = |point| camera.to_screen(point, viewport);
        match self {
            Self::Freehand(points) => match points.as_slice() {
                [] => {}
                [single] => {
                    painter.circle_filled(screen(*single), stroke.width * 0.5, ink);
                }
                _ => {
                    let path = points.iter().copied().map(screen).collect();
                    painter.add(Shape::line(path, stroke));
                }
            },
            Self::Arrow { start, end } => {
                let [start, tip, left, right] =
                    arrow_points(screen(*start), screen(*end), camera.zoom);
                painter.line_segment([start, tip], stroke);
                painter.add(Shape::line(vec![left, tip, right], stroke));
            }
        }
    }
}

fn arrow_points(start: Pos2, tip: Pos2, zoom: f32) -> [Pos2; 4] {
    let line = tip - start;
    let direction = line.normalized();
    let wing = (14.0 * zoom).min(line.length() * 0.45);
    let base = tip - direction * wing;
    let offset = direction.rot90() * (wing * 0.55);
    [start, tip, base + offset, base - offset]
}
