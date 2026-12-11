use egui::{self, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::app::theme::Palette;
use crate::board::{
    camera::{Camera, Zoom},
    coordinates::{WorldBounds, WorldPoint},
    formula::LatexNote,
    vector::{Placement, VectorArt, with_fonts},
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

    pub(crate) fn egui(self) -> egui::Align {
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
#[serde(default = "NoteStyle::legacy")]
pub struct NoteStyle {
    pub font_size: f32,
    pub min_width: f32,
    pub min_height: f32,
    pub horizontal: Alignment,
    pub vertical: Alignment,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wrap_to_width: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub without_box: bool,
    pub color: Option<NoteColor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<NoteColor>,
}

impl Default for NoteStyle {
    fn default() -> Self {
        Self {
            horizontal: Alignment::Center,
            vertical: Alignment::Center,
            ..Self::legacy()
        }
    }
}

impl NoteStyle {
    pub(crate) fn for_insertion(without_box: bool) -> Self {
        if without_box {
            Self {
                without_box,
                min_width: 0.0,
                min_height: 0.0,
                ..Self::default()
            }
        } else {
            Self::default()
        }
    }

    pub(crate) fn padding(self) -> f32 {
        if self.without_box { 0.0 } else { 14.0 }
    }

    pub(crate) fn min_side(self) -> f32 {
        if self.without_box { 0.0 } else { 32.0 }
    }

    fn legacy() -> Self {
        Self {
            font_size: 17.0,
            min_width: 64.0,
            min_height: 56.0,
            horizontal: Alignment::Start,
            vertical: Alignment::Start,
            wrap_to_width: false,
            without_box: false,
            color: None,
            background: None,
        }
    }
    fn is_legacy(&self) -> bool {
        *self == Self::legacy()
    }

    pub(super) fn is_valid(self) -> bool {
        self.font_size.is_finite()
            && self.font_size > 0.0
            && [self.min_width, self.min_height]
                .into_iter()
                .all(|side| side.is_finite() && side >= 0.0)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct NoteDimensions {
    pub width: f32,
    pub height: f32,
    pub wrap_to_width: bool,
}

pub(crate) struct NoteFrame {
    pub edge_points: [Pos2; 3],
    pub size: [f64; 2],
    pub dimensions: NoteDimensions,
    pub min_side: f32,
    pub screen_unit: f64,
    pub angle: f64,
}

#[derive(serde::Deserialize, serde::Serialize)]
pub struct TextNote {
    pub position: WorldPoint,
    pub source: String,
    pub kind: NoteKind,
    #[serde(
        default = "NoteStyle::legacy",
        skip_serializing_if = "NoteStyle::is_legacy"
    )]
    pub style: NoteStyle,
    #[serde(default, skip_serializing_if = "Zoom::is_default")]
    pub scale: Zoom,
    #[serde(skip)]
    preview: Option<NotePreview>,
}

struct NotePreview {
    ink: Color32,
    size: Vec2,
    art: VectorArt,
}

impl Clone for TextNote {
    fn clone(&self) -> Self {
        Self {
            position: self.position.clone(),
            source: self.source.clone(),
            kind: self.kind,
            style: self.style,
            scale: self.scale,
            preview: None,
        }
    }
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
            preview: None,
        }
    }

    pub(super) fn clear_preview(&mut self) {
        self.preview = None;
    }

    pub(super) fn visibility_bounds(&self) -> WorldBounds {
        let font = f64::from(self.style.font_size);
        if let Some(preview) = &self.preview {
            let content = self.content_size(preview.size);
            let size = self.card_size(content);
            if !self.style.without_box {
                return self.bounds_from_size(size);
            }
            let origin = self.content_origin(content, size);
            return self.visual_bounds(size, &origin, &preview.art);
        }
        let size = if self.kind == NoteKind::Latex
            && (self.source.contains(r"\hspace") || self.source.contains(r"\rule"))
        {
            // Explicit dimensions can be much larger than the text. Refine
            // this estimate once the formula has been laid out.
            [f64::from(f32::MAX) * font; 2]
        } else if self.kind == NoteKind::Latex {
            let extent = 16.0 * font * (self.source.len() as f64 + 1.0);
            [extent, extent]
        } else {
            let length = self.source.len() as f64;
            // Each byte can occupy a row. Include room for fallback fonts.
            [self.wrap_width() + 4.0 * font, 4.0 * font * (length + 1.0)]
        };
        self.bounds_from_size(self.card_size(size))
    }

    pub(super) fn erasure_bounds(&self) -> WorldBounds {
        if self.has_layout() {
            return self.visibility_bounds();
        }
        let ink = self.ink(Color32::WHITE).0;
        let formula = (self.kind == NoteKind::Latex)
            .then(|| LatexNote::render(&self.source, ink).ok())
            .flatten();
        let preview = self.layout(ink, formula.as_ref());
        let content = self.content_size(preview.size);
        let size = self.card_size(content);
        self.visual_bounds(size, &self.content_origin(content, size), &preview.art)
    }

    pub fn has_layout(&self) -> bool {
        self.preview.is_some()
    }

    pub(crate) fn dimensions(&self) -> NoteDimensions {
        NoteDimensions {
            width: self.style.min_width,
            height: self.style.min_height,
            wrap_to_width: self.style.wrap_to_width,
        }
    }

    pub(crate) fn swap_dimensions(&mut self, dimensions: &mut NoteDimensions) {
        let previous = self.dimensions();
        self.style.min_width = dimensions.width;
        self.style.min_height = dimensions.height;
        self.style.wrap_to_width = dimensions.wrap_to_width;
        if self.style.wrap_to_width != previous.wrap_to_width
            || self.style.min_width != previous.width
        {
            self.clear_preview();
        }
        *dimensions = previous;
    }

    pub(super) fn layout_size(&self) -> Option<[f64; 2]> {
        self.preview
            .as_ref()
            .map(|preview| self.card_size(self.content_size(preview.size)))
    }

    fn font_scale(&self) -> f64 {
        f64::from(self.style.font_size) / 17.0
    }

    fn content_size(&self, size: Vec2) -> [f64; 2] {
        let scale = self.font_scale();
        [f64::from(size.x) * scale, f64::from(size.y) * scale]
    }

    fn wrap_width(&self) -> f64 {
        let width = f64::from(self.style.min_width) - 2.0 * f64::from(self.style.padding());
        if self.style.wrap_to_width {
            width.max(1.0)
        } else {
            width.max(512.0)
        }
    }

    fn card_size(&self, [width, height]: [f64; 2]) -> [f64; 2] {
        let padding = 2.0 * f64::from(self.style.padding());
        [
            (width + padding).max(f64::from(self.style.min_width)),
            (height + padding).max(f64::from(self.style.min_height)),
        ]
    }

    fn content_origin(&self, content: [f64; 2], size: [f64; 2]) -> WorldPoint {
        let padding = f64::from(self.style.padding());
        let inset = |axis: usize, alignment: Alignment| {
            padding
                + (size[axis] - content[axis] - 2.0 * padding).max(0.0)
                    * f64::from(alignment.fraction())
        };
        self.position.offset(&self.scale.world_delta_units([
            inset(0, self.style.horizontal),
            inset(1, self.style.vertical),
        ]))
    }

    fn visual_bounds(&self, size: [f64; 2], origin: &WorldPoint, art: &VectorArt) -> WorldBounds {
        let mut world = self.bounds_from_size(size);
        let ink = art.bounds();
        if self.style.without_box && ink.is_positive() {
            let point =
                |corner: Pos2| {
                    let unit = self.font_scale();
                    origin.offset(&self.scale.world_delta_units([
                        f64::from(corner.x) * unit,
                        f64::from(corner.y) * unit,
                    ]))
                };
            world.include(&WorldBounds {
                min: point(ink.min),
                max: point(ink.max),
            });
        }
        world
    }

    fn bounds_from_size(&self, size: [f64; 2]) -> WorldBounds {
        WorldBounds {
            min: self.position.clone(),
            max: self.position.offset(&self.scale.world_delta_units(size)),
        }
    }

    pub fn prepare_formula(&mut self, ink: Color32) -> Result<(), String> {
        if self.kind == NoteKind::Latex {
            let (ink, _) = self.ink(ink);
            let formula = LatexNote::render(&self.source, ink)?;
            self.preview = Some(self.layout(ink, Some(&formula)));
        }
        Ok(())
    }

    fn ink(&self, fallback: Color32) -> (Color32, u8) {
        let [r, g, b, a] = self
            .style
            .color
            .map_or_else(|| fallback.to_srgba_unmultiplied(), NoteColor::rgba);
        (Color32::from_rgb(r, g, b), a)
    }

    fn layout(&self, ink: Color32, formula: Option<&LatexNote>) -> NotePreview {
        let wrap = (self.wrap_width() / self.font_scale()) as f32;
        let font = FontId::proportional(17.0);
        with_fonts(|fonts, outlines| {
            let (size, art) = if let Some(formula) = formula {
                let layout = formula.layout(fonts, outlines, font.clone(), wrap);
                let size = layout.size;
                (
                    size,
                    layout.vectorize(self.style.horizontal.fraction(), font.size, ink, outlines),
                )
            } else {
                let mut job = egui::text::LayoutJob::simple(
                    self.source.clone(),
                    font.clone(),
                    Color32::WHITE,
                    wrap,
                );
                job.halign = self.style.horizontal.egui();
                let text = fonts.layout_job(job);
                let mut art = VectorArt::default();
                art.add_text(&text, -text.rect.min.to_vec2(), font.size, ink, outlines);
                (text.size(), art)
            };
            NotePreview { ink, size, art }
        })
    }

    pub fn paint(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
    ) -> Rect {
        let (ink, alpha) = self.ink(palette.ink);
        if self
            .preview
            .as_ref()
            .is_none_or(|preview| preview.ink != ink)
        {
            let formula = if self.kind == NoteKind::Latex {
                LatexNote::render(&self.source, ink).ok()
            } else {
                None
            };
            self.preview = Some(self.layout(ink, formula.as_ref()));
        }
        let preview = self.preview.as_ref().expect("note mise en page");
        let content = self.content_size(preview.size);
        let size = self.card_size(content);
        let origin = self.content_origin(content, size);
        let world = self.visual_bounds(size, &origin, &preview.art);
        let bounds = Rect::from_min_max(
            camera.to_screen(&world.min, viewport),
            camera.to_screen(&world.max, viewport),
        );
        if viewport.intersects(bounds)
            && bounds.size().max_elem() * painter.pixels_per_point() >= 1.0
        {
            if !self.style.without_box {
                let background = self
                    .style
                    .background
                    .map_or(palette.chrome, NoteColor::color);
                paint_card(painter, bounds, background, palette.border);
            }
            let placement = Placement {
                camera,
                viewport,
                origin: &origin,
                scale: self.scale,
                unit: self.font_scale(),
            };
            self.preview
                .as_mut()
                .expect("note mise en page")
                .art
                .paint(painter, &placement, alpha);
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
    fn new_notes_are_centered_and_old_notes_keep_their_saved_alignment() {
        let fresh = TextNote::new(WorldPoint::ZERO, "Nouvelle note".to_owned(), NoteKind::Text);
        assert!(fresh.style.horizontal == Alignment::Center);
        assert!(fresh.style.vertical == Alignment::Center);
        let value = serde_json::to_value(&fresh).unwrap();
        let restored: TextNote = serde_json::from_value(value.clone()).unwrap();
        assert!(fresh == restored);

        let mut legacy = value;
        legacy.as_object_mut().unwrap().remove("style");
        let restored: TextNote = serde_json::from_value(legacy.clone()).unwrap();
        assert!(restored.style.horizontal == Alignment::Start);
        assert!(restored.style.vertical == Alignment::Start);
        assert!(!restored.style.without_box);
        legacy["style"] = serde_json::json!({ "horizontal": "End" });
        let restored: TextNote = serde_json::from_value(legacy).unwrap();
        assert!(restored.style.horizontal == Alignment::End);
        assert!(restored.style.vertical == Alignment::Start);
    }

    #[test]
    fn a_boxless_note_keeps_its_vector_glyphs_and_tight_bounds_after_reload() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(500.0));
        let mut note = TextNote::new(WorldPoint::ZERO, "A".into(), NoteKind::Text);
        note.style = NoteStyle::for_insertion(true);
        let saved = serde_json::to_string(&note).unwrap();
        let mut note: TextNote = serde_json::from_str(&saved).unwrap();
        assert!(note.style.without_box && note.style.is_valid());
        let context = egui::Context::default();
        let output = context.run(egui::RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), egui::LayerId::background(), viewport);
            let bounds = note.paint(&painter, &Camera::default(), viewport, Palette::new(false));
            assert!(bounds.is_positive());
            assert!(bounds.width() < 32.0 && bounds.height() < 32.0);
        });
        assert!(!output.shapes.is_empty());
        assert!(
            output
                .shapes
                .iter()
                .all(|entry| !matches!(entry.shape, egui::Shape::Rect(_)))
        );
        assert!(output.textures_delta.set.iter().any(|(_, delta)| {
            let egui::ImageData::Color(image) = &delta.image;
            image.pixels.iter().any(|pixel| pixel.a() != 0)
        }));
    }

    #[test]
    fn text_and_latex_keep_ink_when_reduced_to_a_few_pixels() {
        let viewport = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(500.0));
        let mut camera = Camera::default();
        camera.zoom_at(0.16, viewport.center(), viewport);
        for (kind, source) in [
            (NoteKind::Text, "Des lettres fines"),
            (NoteKind::Latex, r"Somme $\frac{1}{2} + x$"),
        ] {
            let mut note = TextNote::new(WorldPoint::ZERO, source.into(), kind);
            note.style.color = Some(NoteColor::from_rgba([255, 0, 0, 180]));
            let ctx = egui::Context::default();
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                let painter = Painter::new(ctx.clone(), egui::LayerId::background(), viewport);
                note.paint(&painter, &camera, viewport, Palette::new(false));
            });
            let contains_ink = output.textures_delta.set.iter().any(|(_, delta)| {
                let egui::ImageData::Color(image) = &delta.image;
                image
                    .pixels
                    .iter()
                    .any(|pixel| pixel.r() > 0 && pixel.g() == 0 && pixel.a() > 0)
            });
            assert!(contains_ink, "note sans encre au dézoom");
        }
    }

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
