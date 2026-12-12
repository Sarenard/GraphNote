use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, Galley, Mesh, Painter, Pos2, Rect, Stroke, TextureHandle,
    TextureOptions, Vec2,
};
use num_rational::BigRational;
use num_traits::{One, ToPrimitive, Zero};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

use super::coordinates::{Coordinate, WorldPoint};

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

/// Fraction in [1, 2) and a base-two exponent, stored separately so zoom never
/// underflows or overflows a floating-point scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    fraction: f64,
    exponent: i32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            fraction: 1.0,
            exponent: 0,
        }
    }
}

impl Zoom {
    // At one million doublings, even edges close to the origin may need
    // hundreds of kilobytes for their coordinates. Bound hostile input.
    const MAX_EXPONENT: i32 = 1_000_000;

    fn from_float(value: f64) -> Self {
        let exponent = value.log2().floor() as i32;
        let fraction = if exponent < -1022 {
            value / f64::MIN_POSITIVE * 2.0_f64.powi(-1022 - exponent)
        } else if exponent > 1023 {
            value / 2.0_f64.powi(1023) * 0.5
        } else {
            value / 2.0_f64.powi(exponent)
        };
        Self::normalized(fraction, exponent)
    }

    fn normalized(fraction: f64, exponent: i32) -> Self {
        if fraction >= 2.0 {
            Self {
                fraction: fraction * 0.5,
                exponent: exponent + 1,
            }
        } else if fraction < 1.0 {
            Self {
                fraction: fraction * 2.0,
                exponent: exponent - 1,
            }
        } else {
            Self { fraction, exponent }
        }
    }

    fn by(self, factor: f32) -> Self {
        if !factor.is_finite() || factor <= 0.0 {
            return self;
        }
        let other = Self::from_float(f64::from(factor));
        let next = Self::normalized(
            self.fraction * other.fraction,
            self.exponent + other.exponent,
        );
        if next.exponent.abs() <= Self::MAX_EXPONENT {
            next
        } else {
            self
        }
    }

    pub fn label(self) -> String {
        if (-5..=12).contains(&self.exponent) {
            format!(
                "{:.0} %",
                self.fraction * 2.0_f64.powi(self.exponent) * 100.0
            )
        } else {
            let power =
                f64::from(self.exponent) * std::f64::consts::LOG10_2 + self.fraction.log10() + 2.0;
            let order = power.floor();
            format!("{:.2}e{:+.0} %", 10.0_f64.powf(power - order), order)
        }
    }

    pub fn screen_length(self, world: &Coordinate) -> f32 {
        self.screen_length_f64(world).clamp(-1e12, 1e12) as f32
    }

    pub(super) fn screen_length_f64(self, world: &Coordinate) -> f64 {
        world.scaled(self.exponent) * self.fraction
    }

    pub fn world_length(self, screen: f32) -> Coordinate {
        self.world_units(f64::from(screen))
    }

    fn world_units(self, units: f64) -> Coordinate {
        Coordinate::from_float(units / self.fraction).shift(-self.exponent)
    }

    pub fn world_delta_units(self, [x, y]: [f64; 2]) -> WorldPoint {
        WorldPoint {
            x: self.world_units(x),
            y: self.world_units(y),
        }
    }

    pub fn exact_screen_length(self, world: &Coordinate) -> Coordinate {
        let fraction = Coordinate::from_float(self.fraction);
        &world.clone().shift(self.exponent) * &fraction
    }

    pub fn world_delta(self, screen: Vec2) -> WorldPoint {
        WorldPoint {
            x: self.world_length(screen.x),
            y: self.world_length(screen.y),
        }
    }

    pub fn screen_delta(self, world: &WorldPoint) -> Vec2 {
        Vec2::new(self.screen_length(&world.x), self.screen_length(&world.y))
    }

    /// Keep very large and very small glyph meshes out of the renderer.
    pub fn text_scale(self, original: Self) -> Option<f32> {
        let exponent = self.exponent - original.exponent;
        (-8..=12)
            .contains(&exponent)
            .then(|| (self.fraction / original.fraction * 2.0_f64.powi(exponent)) as f32)
    }

    pub fn units_on_screen(self, original: Self, units: f64) -> f64 {
        let exponent = self.exponent - original.exponent;
        Coordinate::from_float(units / original.fraction).scaled(exponent) * self.fraction
    }

    pub fn detail_level(self) -> Self {
        Self {
            fraction: (self.fraction * 4.0).floor() / 4.0,
            exponent: self.exponent,
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(super) fn scaled_by(self, factor: f64) -> Self {
        let other = Self::from_float(factor);
        Self::normalized(
            self.fraction * other.fraction,
            self.exponent + other.exponent,
        )
    }

    pub(super) fn subpixel_exponent(self) -> i32 {
        -self.exponent - 16
    }
}

impl Serialize for Zoom {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if (-1022..=1023).contains(&self.exponent) {
            serializer.serialize_f64(self.fraction * 2.0_f64.powi(self.exponent))
        } else {
            (self.fraction, self.exponent).serialize(serializer)
        }
    }
}

impl<'de> Deserialize<'de> for Zoom {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Legacy(f64),
            Extended(f64, i32),
        }

        match Saved::deserialize(deserializer)? {
            Saved::Legacy(value) if value.is_finite() && value > 0.0 => Ok(Self::from_float(value)),
            Saved::Extended(fraction, exponent)
                if (1.0..2.0).contains(&fraction)
                    && exponent.unsigned_abs() <= Self::MAX_EXPONENT as u32 =>
            {
                Ok(Self { fraction, exponent })
            }
            _ => Err(D::Error::custom("zoom invalide")),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Camera {
    pub center: WorldPoint,
    pub zoom: Zoom,
}

impl Camera {
    pub fn to_screen(&self, world: &WorldPoint, viewport: Rect) -> Pos2 {
        self.projector(viewport).project(world)
    }

    pub fn projector(&self, viewport: Rect) -> Projection<'_> {
        Projection {
            camera: self,
            viewport_center: viewport.center(),
            scaled_center: [
                self.center.x.scaled(self.zoom.exponent),
                self.center.y.scaled(self.zoom.exponent),
            ],
        }
    }

    pub fn to_world(&self, screen: Pos2, viewport: Rect) -> WorldPoint {
        self.center
            .offset(&self.zoom.world_delta(screen - viewport.center()))
    }

    pub fn pan(&mut self, delta: Vec2) {
        self.center = self.center.difference(&self.zoom.world_delta(delta));
    }

    pub fn zoom_at(&mut self, factor: f32, anchor: Pos2, viewport: Rect) {
        let next = self.zoom.by(factor);
        if next != self.zoom {
            let delta = anchor - viewport.center();
            let shift = self
                .zoom
                .world_delta(delta)
                .difference(&next.world_delta(delta));
            self.center = self.center.offset(&shift);
            self.zoom = next;
        }
    }

    pub fn card_bounds(
        &self,
        position: &WorldPoint,
        size: Vec2,
        original: Zoom,
        viewport: Rect,
    ) -> Rect {
        let projector = self.projector(viewport);
        Rect::from_min_max(
            projector.project(position),
            projector.project(&position.offset(&original.world_delta(size))),
        )
    }

    pub fn dot_level(&self, locked_level: Option<i32>) -> i32 {
        if let Some(level) = locked_level
            .filter(|level| (4 - Zoom::MAX_EXPONENT..=5 + Zoom::MAX_EXPONENT).contains(level))
        {
            return level;
        }
        let grid_power = if self.zoom.fraction < 1.375 { 5 } else { 4 };
        grid_power - self.zoom.exponent
    }

    fn dot_grid(&self, viewport: Rect, locked_level: Option<i32>) -> Option<(Pos2, f32, f32)> {
        let level = self.dot_level(locked_level);
        let spacing =
            (self.zoom.fraction * 2.0_f64.powi(level + self.zoom.exponent)).min(1e12) as f32;
        if locked_level.is_some() {
            // Fade a sub-resolution grid without substituting a sparser level.
            // Also bound the mesh on large viewports.
            let minimum = 6.0_f32.max((viewport.area() / 65_536.0).sqrt());
            let opacity = ((spacing - minimum) / minimum).clamp(0.0, 1.0);
            if opacity == 0.0 {
                return None;
            }
            let start = self.to_world(viewport.min, viewport);
            let step = Coordinate::from_float(1.0).shift(level);
            let next_line = |coordinate: &Coordinate| {
                let remainder = coordinate.remainder(level);
                let offset = if remainder.positive() {
                    &step - &remainder
                } else {
                    &Coordinate::ZERO - &remainder
                };
                self.zoom.screen_length(&offset)
            };
            let first = viewport.min + Vec2::new(next_line(&start.x), next_line(&start.y));
            return Some((first, spacing, opacity));
        }
        let residual = WorldPoint {
            x: self.center.x.remainder(level),
            y: self.center.y.remainder(level),
        };
        let offset = viewport.center() - viewport.min - self.zoom.screen_delta(&residual);
        let first =
            viewport.min + Vec2::new(offset.x.rem_euclid(spacing), offset.y.rem_euclid(spacing));
        Some((first, spacing, 1.0))
    }

    pub fn paint_grid(
        &self,
        painter: &Painter,
        viewport: Rect,
        background: Color32,
        dots: Color32,
        locked_level: Option<i32>,
    ) {
        painter.rect_filled(viewport, 0.0, background);
        if let Some((first, spacing, opacity)) = self.dot_grid(viewport, locked_level)
            && viewport.contains(first)
        {
            let columns = ((viewport.right() - first.x) / spacing).floor() as i32;
            let rows = ((viewport.bottom() - first.y) / spacing).floor() as i32;
            let texture = grid_dot(painter);
            let layout = GridLayout {
                first,
                spacing,
                columns,
                rows,
                color: dots.gamma_multiply(opacity),
                texture: texture.id(),
            };
            let key = egui::Id::new("notesgraph-grid-mesh");
            let shape = painter.ctx().data_mut(|data| {
                let cached = data.get_temp_mut_or_insert_with(key, || GridMesh::new(layout));
                if cached.layout != layout {
                    *cached = GridMesh::new(layout);
                }
                cached.shape.clone()
            });
            painter.add(shape);
        }

        let origin = self.to_screen(&WorldPoint::ZERO, viewport);
        if viewport.expand(6.0).contains(origin) {
            let marker = Stroke::new(1.0_f32, dots);
            painter.hline(origin.x - 6.0..=origin.x + 6.0, origin.y, marker);
            painter.vline(origin.x, origin.y - 6.0..=origin.y + 6.0, marker);
        }
    }

    /// Clip in world coordinates when converting an endpoint would lose screen precision.
    pub fn clip_segment(
        &self,
        start: &WorldPoint,
        end: &WorldPoint,
        projected: [Pos2; 2],
        viewport: Rect,
        clip: Rect,
    ) -> Option<[Pos2; 2]> {
        if !clip.intersects(Rect::from_two_pos(projected[0], projected[1])) {
            return None;
        }
        if projected
            .iter()
            .all(|&point| (point - viewport.center()).abs().max_elem() < 65_536.0)
        {
            return Some(projected);
        }

        let min = self.to_world(clip.min, viewport);
        let max = self.to_world(clip.max, viewport);
        let mut enter = BigRational::zero();
        let mut exit = BigRational::one();
        for (start, end, lower, upper) in [
            (&start.x, &end.x, &min.x, &max.x),
            (&start.y, &end.y, &min.y, &max.y),
        ] {
            let lower = (lower - start).rational();
            let upper = (upper - start).rational();
            let distance = (end - start).rational();
            if distance.is_zero() {
                if lower > BigRational::zero() || upper < BigRational::zero() {
                    return None;
                }
            } else {
                let mut first = lower / &distance;
                let mut last = upper / distance;
                if first > last {
                    std::mem::swap(&mut first, &mut last);
                }
                enter = enter.max(first);
                exit = exit.min(last);
                if enter > exit {
                    return None;
                }
            }
        }

        let scale = Coordinate::from_float(self.zoom.fraction)
            .shift(self.zoom.exponent)
            .rational();
        let project = |t: &BigRational| {
            let axis = |from: &Coordinate, to: &Coordinate, center: &Coordinate| {
                let scaled = ((from - center).rational() + (to - from).rational() * t) * &scale;
                scaled.to_f64().unwrap_or_default() as f32
            };
            viewport.center()
                + Vec2::new(
                    axis(&start.x, &end.x, &self.center.x),
                    axis(&start.y, &end.y, &self.center.y),
                )
        };
        Some([project(&enter), project(&exit)])
    }
}

pub struct Projection<'a> {
    pub(super) camera: &'a Camera,
    viewport_center: Pos2,
    scaled_center: [f64; 2],
}

impl Projection<'_> {
    pub fn project(&self, point: &WorldPoint) -> Pos2 {
        let zoom = self.camera.zoom;
        let axis = |position: &Coordinate, center: &Coordinate, scaled_center: f64| {
            let scaled = position.scaled(zoom.exponent);
            // Within 2^36 screen units the conversion error stays below 1/1000 of a point.
            if scaled.abs().max(scaled_center.abs()) < (1_u64 << 36) as f64 {
                ((scaled - scaled_center) * zoom.fraction).clamp(-1e12, 1e12) as f32
            } else {
                zoom.screen_length(&(position - center))
            }
        };
        self.viewport_center
            + Vec2::new(
                axis(&point.x, &self.camera.center.x, self.scaled_center[0]),
                axis(&point.y, &self.camera.center.y, self.scaled_center[1]),
            )
    }
}

#[derive(Clone, Copy, PartialEq)]
struct GridLayout {
    first: Pos2,
    spacing: f32,
    columns: i32,
    rows: i32,
    color: Color32,
    texture: egui::TextureId,
}

#[derive(Clone)]
struct GridMesh {
    layout: GridLayout,
    shape: egui::Shape,
}

impl GridMesh {
    fn new(layout: GridLayout) -> Self {
        let mut mesh = Mesh::with_texture(layout.texture);
        let count = (layout.columns as usize + 1) * (layout.rows as usize + 1);
        mesh.reserve_vertices(4 * count);
        mesh.reserve_triangles(2 * count);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let dot_size = Vec2::splat(3.0);
        for row in 0..=layout.rows {
            let y = layout.first.y + row as f32 * layout.spacing;
            for column in 0..=layout.columns {
                let center = Pos2::new(layout.first.x + column as f32 * layout.spacing, y);
                mesh.add_rect_with_uv(Rect::from_center_size(center, dot_size), uv, layout.color);
            }
        }
        Self {
            layout,
            shape: egui::Shape::mesh(mesh),
        }
    }
}

fn grid_dot(painter: &Painter) -> TextureHandle {
    let ctx = painter.ctx();
    let key = egui::Id::new("notesgraph-grid-dot");
    if let Some(texture) = ctx.data(|data| data.get_temp(key)) {
        return texture;
    }
    let side = 32;
    let pixels = (0..side * side)
        .map(|index| {
            let offset = Vec2::new((index % side) as f32 + 0.5, (index / side) as f32 + 0.5);
            let radius = (offset * (3.0 / side as f32) - Vec2::splat(1.5)).length();
            let alpha = ((1.5 - radius).clamp(0.0, 1.0) * 255.0).round() as u8;
            Color32::from_white_alpha(alpha)
        })
        .collect();
    let texture = ctx.load_texture(
        "point de grille",
        ColorImage::new([side; 2], pixels),
        TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| data.insert_temp(key, texture.clone()));
    texture
}

pub fn paint_galley(
    painter: &Painter,
    position: Pos2,
    galley: Arc<Galley>,
    ink: Color32,
    scale: f32,
) {
    if scale == 1.0 {
        painter.galley(position, galley, ink);
    } else {
        let mut text = egui::epaint::TextShape::new(Pos2::ZERO, galley, ink);
        text.transform(egui::emath::TSTransform::new(position.to_vec2(), scale));
        painter.add(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        board::items::{Item, NoteKind, TextNote},
        document::Document,
    };

    #[test]
    fn locked_grid_keeps_the_same_world_spacing_and_origin_while_zooming() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0));
        let anchor = viewport.center();
        let mut camera = Camera::default();
        let level = camera.dot_level(None);
        assert_eq!(
            camera.dot_grid(viewport, Some(level)),
            camera.dot_grid(viewport, None)
        );

        camera.zoom_at(2.0, anchor, viewport);
        let (first, spacing, _) = camera.dot_grid(viewport, Some(level)).unwrap();
        assert_eq!(first, Pos2::new(36.0, 36.0));
        assert_eq!(spacing, 64.0);
        assert_eq!(camera.dot_grid(viewport, None).unwrap().1, 32.0);
        camera.zoom_at(0.25, anchor, viewport);
        assert_eq!(camera.dot_grid(viewport, Some(level)).unwrap().1, 16.0);
        camera.zoom_at(0.25, anchor, viewport);
        assert!(camera.dot_grid(viewport, Some(level)).is_none());

        for _ in 0..1200 {
            camera.zoom_at(2.0, anchor, viewport);
        }
        let (first, spacing, _) = camera.dot_grid(viewport, Some(level)).unwrap();
        assert_eq!(first, anchor);
        assert!(spacing > viewport.width());
    }

    #[test]
    fn locked_grid_level_is_saved_with_the_board() {
        let mut document = Document::default();
        let old = serde_json::to_vec(&document).unwrap();
        let level = document.active().camera.dot_level(None);
        document.active_mut().locked_dot_level = Some(level);
        let saved = serde_json::to_vec(&document).unwrap();
        assert_eq!(
            Document::read(saved.as_slice())
                .unwrap()
                .active()
                .locked_dot_level,
            Some(level)
        );
        assert_eq!(
            Document::read(old.as_slice())
                .unwrap()
                .active()
                .locked_dot_level,
            None
        );
    }

    #[test]
    fn extreme_zoom_keeps_the_anchor_and_distinct_points_after_saving() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let anchor = Pos2::new(530.0, 170.0);
        let mut document = Document::default();
        let camera = &mut document.active_mut().camera;
        camera.center = WorldPoint::from_units(1_000_000_000_000.0, -42.0);
        let anchored = camera.to_world(anchor, viewport);

        for _ in 0..1200 {
            camera.zoom_at(2.0, anchor, viewport);
        }
        assert_eq!(camera.to_screen(&anchored, viewport), anchor);
        let nearby = anchor + Vec2::new(22.0, 3.0);
        let point = camera.to_world(nearby, viewport);
        assert_ne!(point, anchored);
        assert_eq!(camera.to_screen(&point, viewport), nearby);

        let mut note = TextNote::new(point.clone(), "Note profonde".into(), NoteKind::Text);
        note.scale = camera.zoom;
        crate::document::history::EditHistory::default().put_item(
            &mut document,
            None,
            Item::Note(note),
        );
        let bytes = serde_json::to_vec(&document).unwrap();
        let read = Document::read(bytes.as_slice()).unwrap();
        assert_eq!(read.active().camera, document.active().camera);
        let Item::Note(note) = &read.active().items()[0] else {
            panic!("note attendue");
        };
        assert_eq!(note.position, point);
        let camera = &read.active().camera;
        assert_eq!(camera.zoom.text_scale(note.scale), Some(1.0));
        assert_eq!(
            camera
                .card_bounds(&note.position, Vec2::splat(56.0), note.scale, viewport)
                .size(),
            Vec2::splat(56.0)
        );
    }

    #[test]
    fn clips_a_distant_stroke_at_extreme_zoom() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let mut camera = Camera::default();
        for _ in 0..1200 {
            camera.zoom_at(2.0, viewport.center(), viewport);
        }
        let start = WorldPoint::from_units(-1.0, -1.0);
        let end = WorldPoint::from_units(2.0, 2.0);
        let projected = [
            camera.to_screen(&start, viewport),
            camera.to_screen(&end, viewport),
        ];
        let clipped = camera
            .clip_segment(&start, &end, projected, viewport, viewport)
            .unwrap();
        assert_eq!(clipped, [viewport.min, viewport.max]);

        camera = Camera::default();
        for _ in 0..1200 {
            camera.zoom_at(0.5, viewport.center(), viewport);
        }
        let cursor = Pos2::new(20.0, 80.0);
        assert_eq!(
            camera.to_screen(&camera.to_world(cursor, viewport), viewport),
            cursor
        );
        assert!(camera.zoom.label().contains("e-"));
    }
}
