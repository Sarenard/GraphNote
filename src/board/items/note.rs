use egui::{self, Color32, FontId, Painter, Rect, Stroke, StrokeKind, Vec2};

use crate::app::theme::Palette;
use crate::board::{
    camera::{Camera, Zoom, paint_galley},
    coordinates::{WorldBounds, WorldPoint},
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
#[serde(untagged)]
pub enum NoteColor {
    Rgba { rgba: [u8; 4] },
    Legacy(Color32),
}

impl NoteColor {
    pub fn from_rgba(rgba: [u8; 4]) -> Self {
        Self::Rgba { rgba }
    }

    pub fn rgba(self) -> [u8; 4] {
        match self {
            Self::Rgba { rgba } => rgba,
            Self::Legacy(color) => color.to_srgba_unmultiplied(),
        }
    }

    fn color(self) -> Color32 {
        let [r, g, b, a] = self.rgba();
        Color32::from_rgba_unmultiplied(r, g, b, a)
    }
}

#[derive(Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct NoteStyle {
    pub font_size: f32,
    pub min_width: f32,
    pub min_height: f32,
    pub horizontal: Alignment,
    pub vertical: Alignment,
    pub color: Option<NoteColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<NoteColor>,
}

impl Default for NoteStyle {
    fn default() -> Self {
        Self {
            font_size: 17.0,
            min_width: 64.0,
            min_height: 56.0,
            horizontal: Alignment::Start,
            vertical: Alignment::Start,
            color: None,
            background: None,
        }
    }
}

impl NoteStyle {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn is_valid(self) -> bool {
        [self.font_size, self.min_width, self.min_height]
            .into_iter()
            .zip([8.0, 32.0, 32.0])
            .all(|(value, minimum)| value.is_finite() && value >= minimum)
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

    pub(super) fn visibility_bounds(&self) -> WorldBounds {
        let font = f64::from(self.style.font_size);
        let wrap = self.wrap_width();
        let length = self.source.len() as f64;
        // A byte can occupy at most a row. Leave room for glyph overhang and fallback fonts.
        let (mut width, mut height) = (wrap + 4.0 * font, 4.0 * font * (length + 1.0));
        if self.kind == NoteKind::Latex {
            let delimiters = self.source.bytes().filter(|&ch| ch == b'$').count();
            let formula_side = 4098.0 * font / 17.0;
            // Text within LaTeX can also contain an unbroken run.
            let formulas = formula_side * (1 + delimiters / 2) as f64;
            width = width.max(4.0 * font * length) + formulas;
            height += formulas;
        }
        self.bounds_from_size(self.card_size([width, height]))
    }

    fn wrap_width(&self) -> f64 {
        512.0_f64.max(f64::from(self.style.min_width) - 28.0)
    }

    fn card_size(&self, [width, height]: [f64; 2]) -> [f64; 2] {
        [
            (width + 28.0).max(f64::from(self.style.min_width)),
            (height + 28.0).max(f64::from(self.style.min_height)),
        ]
    }

    fn bounds_from_size(&self, size: [f64; 2]) -> WorldBounds {
        WorldBounds {
            min: self.position.clone(),
            max: self.position.offset(&self.scale.world_delta_units(size)),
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
        let ink = self.style.color.map_or(ink, NoteColor::color);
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
        let ink = self.style.color.map_or(palette.ink, NoteColor::color);
        let background = self
            .style
            .background
            .map_or(palette.chrome, NoteColor::color);
        if self.kind == NoteKind::Latex
            && self
                .formula
                .as_ref()
                .is_none_or(|(cached_ink, _)| *cached_ink != ink)
        {
            let _ = self.prepare_formula(painter.ctx(), palette.ink);
        }
        // Layout uses a fixed font size so large notes never inflate the glyph atlas.
        let font_scale = f64::from(self.style.font_size) / 17.0;
        let content_size = |content: Vec2| {
            [
                f64::from(content.x) * font_scale,
                f64::from(content.y) * font_scale,
            ]
        };
        let card = |content: Vec2| {
            let size = self.card_size(content_size(content));
            let world = self.bounds_from_size(size);
            (
                Rect::from_min_max(
                    camera.to_screen(&world.min, viewport),
                    camera.to_screen(&world.max, viewport),
                ),
                size,
            )
        };
        let horizontal = self.style.horizontal.fraction();
        let vertical = self.style.vertical.fraction();
        let origin = |room: [f64; 2], size: Vec2, offset: Vec2| {
            let [width, height] = content_size(size);
            self.position.offset(&self.scale.world_delta_units([
                14.0 + (room[0] - width - 28.0).max(0.0) * f64::from(horizontal)
                    + f64::from(offset.x) * font_scale,
                14.0 + (room[1] - height - 28.0).max(0.0) * f64::from(vertical)
                    + f64::from(offset.y) * font_scale,
            ]))
        };
        let font = FontId::proportional(17.0);
        let wrap = (self.wrap_width() / font_scale) as f32;
        let scale = camera.zoom.units_on_screen(self.scale, font_scale) as f32;
        if let Some((_, Ok(formula))) = &self.formula {
            let layout = formula.layout(painter, font, ink, wrap);
            let (bounds, size) = card(layout.size);
            if viewport.intersects(bounds)
                && bounds.size().max_elem() * painter.pixels_per_point() >= 1.0
            {
                paint_card(painter, bounds, background, palette.border);
                if (1.0 / 256.0..=4096.0).contains(&scale) {
                    let position = origin(size, layout.size, Vec2::ZERO);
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
            paint_card(painter, bounds, background, palette.border);
            if (1.0 / 256.0..=4096.0).contains(&scale) {
                let position = origin(size, text.size(), -text.rect.min.to_vec2());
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

fn paint_card(painter: &Painter, bounds: Rect, background: Color32, border: Color32) {
    painter.rect(
        bounds,
        7.0,
        background,
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_preserves_hidden_channels_and_reads_legacy_note_ink() {
        let legacy = Color32::from_rgb(149, 101, 57);
        let mut style: NoteStyle =
            serde_json::from_value(serde_json::json!({ "color": legacy })).unwrap();
        assert_eq!(style.color.map(NoteColor::color), Some(legacy));
        style.background = Some(NoteColor::from_rgba([173, 21, 217, 0]));
        let saved = serde_json::to_value(style).unwrap();
        let restored: NoteStyle = serde_json::from_value(saved).unwrap();
        assert_eq!(
            restored.background.map(NoteColor::rgba),
            Some([173, 21, 217, 0])
        );
    }

    #[test]
    fn note_sizes_above_legacy_limits_survive_saving_and_rendering() {
        let mut note = TextNote::new(WorldPoint::ZERO, "Grande note".into(), NoteKind::Text);
        note.style.font_size = 100_000.0;
        note.style.min_width = 1_000_000.0;
        note.style.min_height = 2_000_000.0;
        let saved = serde_json::to_string(&note).unwrap();
        let mut note: TextNote = serde_json::from_str(&saved).unwrap();
        assert!(note.style.is_valid());
        let viewport = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(500.0));
        let mut camera = Camera::default();
        camera.zoom_at(0.0001, viewport.center(), viewport);
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), egui::LayerId::background(), viewport);
            let bounds = note.paint(&painter, &camera, viewport, Palette::new(false));
            assert!((bounds.width() - 100.0).abs() < 0.01);
            assert!((bounds.height() - 200.0).abs() < 0.01);
        });
    }
}
