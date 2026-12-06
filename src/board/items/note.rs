use egui::{self, Color32, FontId, Painter, Rect, Stroke, StrokeKind, Vec2};

use crate::app::theme::Palette;
use crate::board::{
    camera::{Camera, Zoom, paint_galley},
    coordinates::WorldPoint,
    formula::LatexNote,
};

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub enum NoteKind {
    Text,
    Latex,
}

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Alignment {
    #[default]
    Start,
    Center,
    End,
}

impl Alignment {
    fn fraction(self) -> f32 {
        match self {
            Self::Start => 0.0,
            Self::Center => 0.5,
            Self::End => 1.0,
        }
    }

    fn horizontal(self) -> egui::Align {
        match self {
            Self::Start => egui::Align::LEFT,
            Self::Center => egui::Align::Center,
            Self::End => egui::Align::RIGHT,
        }
    }
}

#[derive(Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct NoteStyle {
    pub font_size: u16,
    pub min_width: u16,
    pub min_height: u16,
    pub horizontal: Alignment,
    pub vertical: Alignment,
    pub color: Option<Color32>,
}

impl Default for NoteStyle {
    fn default() -> Self {
        Self {
            font_size: 17,
            min_width: 64,
            min_height: 56,
            horizontal: Alignment::Start,
            vertical: Alignment::Start,
            color: None,
        }
    }
}

impl NoteStyle {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn is_valid(self) -> bool {
        (8..=96).contains(&self.font_size)
            && (32..=2000).contains(&self.min_width)
            && (32..=2000).contains(&self.min_height)
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
pub struct TextNote {
    pub position: WorldPoint,
    pub source: String,
    pub kind: NoteKind,
    #[serde(default, skip_serializing_if = "NoteStyle::is_default")]
    pub style: NoteStyle,
    #[serde(default, skip_serializing_if = "Zoom::is_default")]
    pub scale: Zoom,
    #[serde(skip)]
    formula: Option<(Color32, Result<LatexNote, String>)>,
}

impl PartialEq for TextNote {
    fn eq(&self, other: &Self) -> bool {
        self.position == other.position
            && self.source == other.source
            && self.kind == other.kind
            && self.style == other.style
            && self.scale == other.scale
    }
}

impl TextNote {
    pub fn new(position: WorldPoint, source: String, kind: NoteKind) -> Self {
        Self {
            position,
            source,
            kind,
            style: NoteStyle::default(),
            scale: Zoom::default(),
            formula: None,
        }
    }

    pub(super) fn clear_preview(&mut self) {
        self.formula = None;
    }

    pub(super) fn size_upper_bound(&self) -> Vec2 {
        let font = f32::from(self.style.font_size);
        let wrap = 512.0_f32.max(f32::from(self.style.min_width) - 28.0);
        let length = self.source.len() as f32;
        // A byte can occupy at most a row. Leave room for glyph overhang and fallback fonts.
        let text = Vec2::new(wrap + 4.0 * font, 4.0 * font * (length + 1.0));
        let content = if self.kind == NoteKind::Latex {
            let delimiters = self.source.bytes().filter(|&ch| ch == b'$').count();
            let formula_side = 4098.0 * font / 17.0;
            // Text within LaTeX can also contain an unbroken run.
            Vec2::new(
                text.x.max(4.0 * font * length) + formula_side,
                text.y + formula_side,
            ) + Vec2::splat(formula_side * (delimiters / 2) as f32)
        } else {
            text
        };
        (content + Vec2::splat(28.0)).max(Vec2::new(
            self.style.min_width.into(),
            self.style.min_height.into(),
        ))
    }

    pub fn prepare_formula(
        &mut self,
        ctx: &eframe::egui::Context,
        ink: Color32,
    ) -> Result<(), String> {
        if self.kind == NoteKind::Text {
            return Ok(());
        }
        let ink = self.style.color.unwrap_or(ink);
        let (_, result) = self
            .formula
            .insert((ink, LatexNote::render(ctx, &self.source, ink)));
        result.as_ref().map(|_| ()).map_err(Clone::clone)
    }

    pub fn paint(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
    ) -> Rect {
        let padding = 14.0;
        let ink = self.style.color.unwrap_or(palette.ink);
        if self.kind == NoteKind::Latex
            && self
                .formula
                .as_ref()
                .is_none_or(|(cached_ink, _)| *cached_ink != ink)
        {
            let _ = self.prepare_formula(painter.ctx(), palette.ink);
        }
        let minimum = Vec2::new(self.style.min_width.into(), self.style.min_height.into());
        let card = |content: Vec2| {
            let size = (content + Vec2::splat(2.0 * padding)).max(minimum);
            (
                camera.card_bounds(&self.position, size, self.scale, viewport),
                size,
            )
        };
        let horizontal = self.style.horizontal.fraction();
        let vertical = self.style.vertical.fraction();
        let origin = |room: Vec2, size: Vec2| {
            let extra = (room - size - Vec2::splat(2.0 * padding)).max(Vec2::ZERO);
            Vec2::new(padding + extra.x * horizontal, padding + extra.y * vertical)
        };
        let font = FontId::proportional(f32::from(self.style.font_size));
        let wrap = 512.0_f32.max(f32::from(self.style.min_width) - 28.0);
        if let Some((_, Ok(formula))) = &self.formula {
            let layout = formula.layout(painter, font, ink, wrap);
            let (bounds, size) = card(layout.size);
            if viewport.intersects(bounds)
                && bounds.size().max_elem() * painter.pixels_per_point() >= 1.0
            {
                paint_card(painter, bounds, palette);
                if let Some(scale) = camera.zoom.text_scale(self.scale) {
                    let position = self
                        .position
                        .offset(&self.scale.world_delta(origin(size, layout.size)));
                    layout.paint(
                        painter,
                        camera.to_screen(&position, viewport),
                        horizontal,
                        ink,
                        scale,
                    );
                }
            }
            return bounds;
        }

        let mut job = egui::text::LayoutJob::simple(self.source.clone(), font, ink, wrap);
        job.halign = self.style.horizontal.horizontal();
        let text = painter.layout_job(job);
        let (bounds, size) = card(text.size());
        if viewport.intersects(bounds)
            && bounds.size().max_elem() * painter.pixels_per_point() >= 1.0
        {
            paint_card(painter, bounds, palette);
            if let Some(scale) = camera.zoom.text_scale(self.scale) {
                let position = self.position.offset(
                    &self
                        .scale
                        .world_delta(origin(size, text.size()) - text.rect.min.to_vec2()),
                );
                paint_galley(
                    painter,
                    camera.to_screen(&position, viewport),
                    text,
                    ink,
                    scale,
                );
            }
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
