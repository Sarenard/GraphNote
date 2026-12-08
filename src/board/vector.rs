use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use egui::{
    Color32, ColorImage, FontFamily, Galley, Painter, Pos2, Rect, TextureHandle, TextureOptions,
    Vec2, cache::FramePublisher, pos2,
};
use resvg::{tiny_skia, usvg};

use super::{
    camera::{Camera, Zoom},
    coordinates::WorldPoint,
    vector_clip,
};

const UV: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

pub struct Placement<'a> {
    pub camera: &'a Camera,
    pub viewport: Rect,
    pub origin: &'a WorldPoint,
    pub scale: Zoom,
    pub unit: f64,
}

impl Placement<'_> {
    pub fn project(&self, point: Pos2) -> Pos2 {
        self.camera.to_screen(&self.world(point), self.viewport)
    }

    pub(super) fn world(&self, point: Pos2) -> WorldPoint {
        self.origin.offset(&self.scale.world_delta_units([
            f64::from(point.x) * self.unit,
            f64::from(point.y) * self.unit,
        ]))
    }
}

struct Outline {
    path: tiny_skia::Path,
    paint: tiny_skia::Paint<'static>,
    fill: tiny_skia::FillRule,
}

pub struct VectorArt {
    bounds: Rect,
    outlines: Vec<Outline>,
    raster: Option<Raster>,
    tile_id: u64,
}

struct Raster {
    scale: f32,
    bounds: Rect,
    texture: TextureHandle,
}

#[derive(PartialEq)]
struct TileView {
    center: WorldPoint,
    zoom: Zoom,
    scale: Zoom,
    unit: f64,
    viewport: Rect,
    clip: Rect,
    pixels_per_point: f32,
    texture_limit: usize,
}

struct TileSet {
    view: TileView,
    textures: Vec<(Rect, TextureHandle)>,
}

type VectorTiles = FramePublisher<u64, Arc<TileSet>>;

impl Default for VectorArt {
    fn default() -> Self {
        static NEXT_TILE_ID: AtomicU64 = AtomicU64::new(0);
        Self {
            bounds: Rect::NOTHING,
            outlines: Vec::new(),
            raster: None,
            tile_id: NEXT_TILE_ID.fetch_add(1, Ordering::Relaxed),
        }
    }
}

impl VectorArt {
    pub(super) fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn filled(path: tiny_skia::Path, fill: tiny_skia::FillRule, color: Color32) -> Self {
        let [r, g, b, _] = color.to_srgba_unmultiplied();
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(r, g, b, 255);
        let mut art = Self::default();
        art.add(path, paint, fill, tiny_skia::Transform::identity());
        art
    }

    fn add(
        &mut self,
        path: tiny_skia::Path,
        paint: tiny_skia::Paint<'static>,
        fill: tiny_skia::FillRule,
        transform: tiny_skia::Transform,
    ) {
        let Some(path) = path.transform(transform) else {
            return;
        };
        let bounds = path.bounds();
        self.bounds = self.bounds.union(Rect::from_min_max(
            pos2(bounds.left(), bounds.top()),
            pos2(bounds.right(), bounds.bottom()),
        ));
        self.outlines.push(Outline { path, paint, fill });
    }

    pub fn add_text(
        &mut self,
        text: &Galley,
        origin: Vec2,
        font_size: f32,
        color: Color32,
        fonts: &mut Outlines<'_>,
    ) {
        let [r, g, b, _] = color.to_srgba_unmultiplied();
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(r, g, b, 255);
        for row in &text.rows {
            for glyph in &row.glyphs {
                if glyph.uv_rect.is_nothing() {
                    continue;
                }
                let Some(outline) = fonts.glyph(glyph.chr) else {
                    continue;
                };
                let (path, scale, tweak) = outline;
                let scale = font_size * scale;
                let pos = row.pos.to_vec2() + glyph.pos.to_vec2() + origin;
                self.add(
                    path.clone(),
                    paint.clone(),
                    tiny_skia::FillRule::Winding,
                    tiny_skia::Transform::from_scale(scale, -scale)
                        .post_translate(pos.x, pos.y + font_size * tweak.0 + tweak.1),
                );
            }
        }
    }

    pub fn add_svg(&mut self, tree: &usvg::Tree, origin: Vec2) {
        self.add_svg_group(tree.root(), origin);
    }

    fn add_svg_group(&mut self, group: &usvg::Group, origin: Vec2) {
        for node in group.children() {
            match node {
                usvg::Node::Group(child) => self.add_svg_group(child, origin),
                usvg::Node::Path(path) if path.is_visible() => {
                    let transform = path.abs_transform().post_translate(origin.x, origin.y);
                    if let Some(fill) = path.fill()
                        && let usvg::Paint::Color(color) = fill.paint()
                    {
                        let mut paint = tiny_skia::Paint::default();
                        paint.set_color_rgba8(
                            color.red,
                            color.green,
                            color.blue,
                            (255.0 * fill.opacity().get()).round() as u8,
                        );
                        let rule = match fill.rule() {
                            usvg::FillRule::NonZero => tiny_skia::FillRule::Winding,
                            usvg::FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
                        };
                        self.add(path.data().clone(), paint, rule, transform);
                    }
                    if let Some(stroke) = path.stroke()
                        && let usvg::Paint::Color(color) = stroke.paint()
                        && let Some(shape) = path.data().stroke(&stroke.to_tiny_skia(), 1.0)
                    {
                        let mut paint = tiny_skia::Paint::default();
                        paint.set_color_rgba8(
                            color.red,
                            color.green,
                            color.blue,
                            (255.0 * stroke.opacity().get()).round() as u8,
                        );
                        self.add(shape, paint, tiny_skia::FillRule::Winding, transform);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn paint(&mut self, painter: &Painter, placement: &Placement<'_>, alpha: u8) {
        if self.outlines.is_empty() || alpha == 0 {
            return;
        }
        let visible = Rect::from_min_max(
            placement.project(self.bounds.min),
            placement.project(self.bounds.max),
        )
        .expand(1.0 / painter.pixels_per_point())
        .intersect(placement.viewport);
        if !visible.is_positive() {
            return;
        }
        let ppp = painter.pixels_per_point();
        let tint = Color32::from_white_alpha(alpha);
        let physical_scale = placement
            .camera
            .zoom
            .units_on_screen(placement.scale, placement.unit)
            * f64::from(ppp);
        if physical_scale == 0.0 {
            return;
        }
        let texture_limit = painter
            .ctx()
            .input(|input| input.max_texture_side)
            .clamp(1, 2048);
        let sample_scale = (physical_scale.log2().ceil().exp2()) as f32;
        let raster_bounds = round_out(
            Rect::from_min_max(
                self.bounds.min * sample_scale,
                self.bounds.max * sample_scale,
            )
            .expand(1.0),
        );
        if raster_bounds.is_finite()
            && raster_bounds.size().max_elem() <= texture_limit as f32
            && raster_bounds.area() <= 384_000.0
        {
            if self
                .raster
                .as_ref()
                .is_none_or(|raster| raster.scale != sample_scale)
            {
                let oversample = if sample_scale <= 0.5 { 4 } else { 1 };
                let factor = oversample as f32;
                let mut pixels = tiny_skia::Pixmap::new(
                    raster_bounds.width() as u32 * oversample,
                    raster_bounds.height() as u32 * oversample,
                )
                .expect("image vectorielle de taille bornée");
                let transform =
                    tiny_skia::Transform::from_scale(sample_scale * factor, sample_scale * factor)
                        .post_translate(
                            -raster_bounds.min.x * factor,
                            -raster_bounds.min.y * factor,
                        );
                for outline in &self.outlines {
                    pixels.fill_path(&outline.path, &outline.paint, outline.fill, transform, None);
                }
                let image = sampled_image(&pixels, oversample);
                let texture = if let Some(mut raster) = self.raster.take() {
                    raster.texture.set(image, TextureOptions::LINEAR);
                    raster.texture
                } else {
                    painter
                        .ctx()
                        .load_texture("note vectorielle", image, TextureOptions::LINEAR)
                };
                self.raster = Some(Raster {
                    scale: sample_scale,
                    bounds: raster_bounds,
                    texture,
                });
            }
            if let Some(raster) = &self.raster {
                let bounds = Rect::from_min_max(
                    placement.project(raster.bounds.min / raster.scale),
                    placement.project(raster.bounds.max / raster.scale),
                );
                painter.image(raster.texture.id(), bounds, UV, tint);
            }
            return;
        }
        self.raster = None;
        let clip = round_out(Rect::from_min_max(visible.min * ppp, visible.max * ppp));
        if !clip.is_positive() {
            return;
        }
        let view = TileView {
            center: placement.camera.center.difference(placement.origin),
            zoom: placement.camera.zoom,
            scale: placement.scale,
            unit: placement.unit,
            viewport: placement.viewport,
            clip,
            pixels_per_point: ppp,
            texture_limit,
        };
        let ctx = painter.ctx();
        let cached = ctx.memory_mut(|memory| {
            let cache = memory.caches.cache::<VectorTiles>();
            let tiles = cache
                .get(&self.tile_id)
                .filter(|tiles| tiles.view == view)?
                .clone();
            cache.set(self.tile_id, Arc::clone(&tiles));
            Some(tiles)
        });
        if let Some(tiles) = cached {
            for (bounds, texture) in &tiles.textures {
                painter.image(texture.id(), *bounds, UV, tint);
            }
            return;
        }
        let side = texture_limit as i32;
        let mut textures = Vec::new();
        for y in (clip.top() as i32..clip.bottom() as i32).step_by(texture_limit) {
            for x in (clip.left() as i32..clip.right() as i32).step_by(texture_limit) {
                let min = pos2(x as f32, y as f32);
                let tile = Rect::from_min_max(
                    min,
                    pos2(
                        (x + side).min(clip.right() as i32) as f32,
                        (y + side).min(clip.bottom() as i32) as f32,
                    ),
                );
                if let Some((bounds, texture)) =
                    self.render_tile(painter, placement, tile, ppp, physical_scale)
                {
                    painter.image(texture.id(), bounds, UV, tint);
                    textures.push((bounds, texture));
                }
            }
        }
        // Release offscreen tiles through egui's frame cache. Very large
        // viewports still render, with bounded persistent texture storage.
        if clip.area() <= 4_000_000.0 {
            ctx.memory_mut(|memory| {
                memory
                    .caches
                    .cache::<VectorTiles>()
                    .set(self.tile_id, Arc::new(TileSet { view, textures }));
            });
        }
    }

    fn render_tile(
        &self,
        painter: &Painter,
        placement: &Placement<'_>,
        tile: Rect,
        ppp: f32,
        physical_scale: f64,
    ) -> Option<(Rect, TextureHandle)> {
        let size = tile.size();
        let mut pixels = tiny_skia::Pixmap::new(size.x as u32, size.y as u32)?;
        let origin = placement
            .camera
            .to_screen(placement.origin, placement.viewport)
            * ppp
            - tile.min;
        let scale = physical_scale as f32;
        let transform =
            tiny_skia::Transform::from_scale(scale, scale).post_translate(origin.x, origin.y);
        let visible = Rect::from_min_max(tile.min / ppp, tile.max / ppp);
        let fast = physical_scale * f64::from(self.bounds.size().max_elem()) < 8192.0;
        for outline in &self.outlines {
            let b = outline.path.bounds();
            let bounds = Rect::from_min_max(
                placement.project(pos2(b.left(), b.top())),
                placement.project(pos2(b.right(), b.bottom())),
            );
            if !visible.intersects(bounds) {
                continue;
            }
            if fast {
                pixels.fill_path(&outline.path, &outline.paint, outline.fill, transform, None);
            } else if let Some(path) = vector_clip::clip(&outline.path, placement, visible, ppp) {
                pixels.fill_path(
                    &path,
                    &outline.paint,
                    outline.fill,
                    tiny_skia::Transform::identity(),
                    None,
                );
            }
        }
        let texture = painter.ctx().load_texture(
            "détail vectoriel",
            sampled_image(&pixels, 1),
            TextureOptions::LINEAR,
        );
        Some((visible, texture))
    }
}

fn round_out(bounds: Rect) -> Rect {
    Rect::from_min_max(bounds.min.floor(), bounds.max.ceil())
}

fn sampled_image(pixels: &tiny_skia::Pixmap, factor: u32) -> ColorImage {
    let width = pixels.width() as usize;
    let height = pixels.height() as usize;
    if factor == 1 {
        return ColorImage::from_rgba_premultiplied([width, height], pixels.data());
    }
    let factor = factor as usize;
    let colors = (0..height)
        .step_by(factor)
        .flat_map(|y| {
            (0..width).step_by(factor).map(move |x| {
                let mut sum = [0u32; 4];
                for row in y..y + factor {
                    for col in x..x + factor {
                        let i = (row * width + col) * 4;
                        for (value, &byte) in sum.iter_mut().zip(&pixels.data()[i..i + 4]) {
                            *value += u32::from(byte);
                        }
                    }
                }
                let [r, g, b, a] = sum.map(|sum| ((sum + 8) / 16) as u8);
                Color32::from_rgba_premultiplied(r, g, b, a)
            })
        })
        .collect();
    ColorImage::new([width / factor, height / factor], colors)
}

type GlyphOutline = (tiny_skia::Path, f32, (f32, f32));

pub struct Outlines<'a> {
    faces: Vec<(ttf_parser::Face<'a>, egui::epaint::text::FontTweak)>,
    glyphs: HashMap<char, Option<GlyphOutline>>,
}

impl<'a> Outlines<'a> {
    pub fn new(definitions: &'a egui::FontDefinitions) -> Self {
        let faces = definitions
            .families
            .get(&FontFamily::Proportional)
            .into_iter()
            .flatten()
            .filter_map(|name| {
                let data = definitions.font_data.get(name)?;
                Some((
                    ttf_parser::Face::parse(&data.font, data.index).ok()?,
                    data.tweak,
                ))
            })
            .collect();
        Self {
            faces,
            glyphs: HashMap::new(),
        }
    }

    fn glyph(&mut self, ch: char) -> Option<&GlyphOutline> {
        self.glyphs
            .entry(ch)
            .or_insert_with(|| {
                for candidate in [ch, '\u{25fb}', '?'] {
                    for (face, tweak) in &self.faces {
                        let Some(id) = face.glyph_index(candidate) else {
                            continue;
                        };
                        let mut path = FontOutline(tiny_skia::PathBuilder::new());
                        if face.outline_glyph(id, &mut path).is_some() {
                            return path.0.finish().map(|path| {
                                (
                                    path,
                                    tweak.scale / f32::from(face.height()),
                                    (tweak.scale * tweak.y_offset_factor, tweak.y_offset),
                                )
                            });
                        }
                        return None;
                    }
                }
                None
            })
            .as_ref()
    }
}

struct FontOutline(tiny_skia::PathBuilder);

impl ttf_parser::OutlineBuilder for FontOutline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

struct TextFonts {
    layout: egui::epaint::text::Fonts,
    outlines: Outlines<'static>,
}

pub fn with_fonts<T>(
    use_fonts: impl FnOnce(&mut egui::epaint::text::FontsView<'_>, &mut Outlines<'_>) -> T,
) -> T {
    static DEFINITIONS: std::sync::LazyLock<egui::FontDefinitions> =
        std::sync::LazyLock::new(egui::FontDefinitions::default);
    thread_local! {
        static FONTS: std::cell::RefCell<TextFonts> = std::cell::RefCell::new(TextFonts {
            layout: egui::epaint::text::Fonts::new(2048, Default::default(), DEFINITIONS.clone()),
            outlines: Outlines::new(&DEFINITIONS),
        });
    }
    FONTS.with_borrow_mut(|fonts| {
        fonts.layout.begin_pass(2048, Default::default());
        use_fonts(
            &mut fonts.layout.with_pixels_per_point(1.0),
            &mut fonts.outlines,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, LayerId, RawInput, TextureId};

    #[test]
    fn large_vector_tiles_reuse_the_texture_until_the_view_changes() {
        let ctx = Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0));
        let path = tiny_skia::PathBuilder::from_rect(
            tiny_skia::Rect::from_xywh(-500.0, -500.0, 1_000.0, 1_000.0).unwrap(),
        );
        let mut art = VectorArt::filled(path, tiny_skia::FillRule::Winding, Color32::BLUE);
        let mut draw = |camera: &Camera| {
            ctx.run(
                RawInput {
                    screen_rect: Some(viewport),
                    ..Default::default()
                },
                |ctx| {
                    let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
                    art.paint(
                        &painter,
                        &Placement {
                            camera,
                            viewport,
                            origin: &WorldPoint::ZERO,
                            scale: Zoom::default(),
                            unit: 1.0,
                        },
                        255,
                    );
                },
            )
        };
        let mut camera = Camera::default();
        let first = draw(&camera);
        let texture = first
            .textures_delta
            .set
            .iter()
            .find(|(id, _)| *id != TextureId::default())
            .unwrap()
            .0;
        let same = draw(&camera);
        assert!(same.textures_delta.set.is_empty());
        assert!(same.shapes.iter().any(
            |entry| matches!(&entry.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == texture)
        ));
        camera.pan(Vec2::new(1.0, 0.0));
        assert!(!draw(&camera).textures_delta.set.is_empty());
    }
}
