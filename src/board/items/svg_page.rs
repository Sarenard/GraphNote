use std::{
    io,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Sender},
    },
    thread,
};

use egui::{
    Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
    cache::FramePublisher,
};
use resvg::{tiny_skia, usvg};
use serde::{Deserialize, Serialize};

use super::{ImageBlock, RasterImage};
use crate::board::{
    camera::{Camera, Zoom},
    coordinates::WorldPoint,
    vector::Placement,
    vector_clip,
};

const PREVIEW_SIDE: f32 = 1024.0;

#[derive(Deserialize, Serialize)]
#[serde(transparent)]
pub struct SvgPage {
    source: Arc<str>,
    #[serde(skip)]
    tree: Arc<OnceLock<Option<usvg::Tree>>>,
    #[serde(skip, default = "next_id")]
    id: u64,
}

impl Clone for SvgPage {
    fn clone(&self) -> Self {
        Self {
            source: Arc::clone(&self.source),
            tree: Arc::clone(&self.tree),
            id: next_id(),
        }
    }
}

impl PartialEq for SvgPage {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.source, &other.source) || self.source == other.source
    }
}

#[derive(Clone, PartialEq)]
struct Region {
    camera: Camera,
    viewport: Rect,
    position: WorldPoint,
    scale: Zoom,
    size: Vec2,
    rotation: f32,
    bounds: Rect,
    density: f32,
    pixels: [u32; 2],
}

struct CachedTile {
    region: Region,
    pending: Arc<OnceLock<Option<ColorImage>>>,
    texture: Option<TextureHandle>,
}

impl SvgPage {
    pub fn from_pdf(source: String) -> io::Result<(Self, RasterImage)> {
        let tree = parse_tree(&source).map_err(io::Error::other)?;
        let size = tree.size();
        let scale = PREVIEW_SIDE / size.width().max(size.height());
        let mut pixels = tiny_skia::Pixmap::new(
            (size.width() * scale).ceil().max(1.0) as u32,
            (size.height() * scale).ceil().max(1.0) as u32,
        )
        .ok_or_else(|| io::Error::other("Dimensions de la page PDF invalides."))?;
        pixels.fill(tiny_skia::Color::WHITE);
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        let bytes = pixels.encode_png().map_err(io::Error::other)?;
        let preview = RasterImage::from_png(bytes).map_err(io::Error::other)?;
        Ok((
            Self {
                source: source.into(),
                tree: Arc::new(OnceLock::from(Some(tree))),
                id: next_id(),
            },
            preview,
        ))
    }

    pub fn size(&self) -> Option<Vec2> {
        let size = self.tree.get()?.as_ref()?.size();
        Some(Vec2::new(size.width(), size.height()))
    }

    pub(super) fn paint(
        &self,
        image: &ImageBlock,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        bounds: Rect,
    ) -> bool {
        let visible = bounds.intersect(viewport).intersect(painter.clip_rect());
        if !visible.is_positive() {
            return false;
        }
        let max_side = painter
            .ctx()
            .input(|input| input.max_texture_side)
            .clamp(1, 4096);
        let density = painter
            .pixels_per_point()
            .min(max_side as f32 / visible.size().max_elem());
        let pixels = (visible.size() * density)
            .ceil()
            .min(Vec2::splat(max_side as f32));
        let region = Region {
            camera: camera.clone(),
            viewport,
            position: image.position.clone(),
            scale: image.scale,
            size: image.size,
            rotation: image.rotation,
            bounds: Rect::from_min_size(visible.min, pixels / density),
            density,
            pixels: [pixels.x as u32, pixels.y as u32],
        };
        let ctx = painter.ctx();
        let tile = ctx.memory_mut(|memory| {
            let tiles = memory.caches.cache::<Tiles>();
            tiles.get(&self.id).cloned()
        });
        let tile = if let Some(tile) = tile
            && tile.lock().expect("cache de page SVG").region == region
        {
            tile
        } else {
            let pending = Arc::new(OnceLock::new());
            if !submit(RenderTile {
                source: Arc::downgrade(&self.source),
                tree: Arc::downgrade(&self.tree),
                region: region.clone(),
                output: Arc::downgrade(&pending),
                ctx: ctx.clone(),
            }) {
                return false;
            }
            Arc::new(Mutex::new(CachedTile {
                region,
                pending,
                texture: None,
            }))
        };
        ctx.memory_mut(|memory| {
            memory
                .caches
                .cache::<Tiles>()
                .set(self.id, Arc::clone(&tile))
        });
        let mut tile = tile.lock().expect("cache de page SVG");
        if tile.texture.is_none()
            && let Some(Some(image)) = Arc::get_mut(&mut tile.pending).and_then(OnceLock::take)
        {
            tile.texture = Some(painter.ctx().load_texture(
                "Page PDF vectorielle",
                image,
                TextureOptions::LINEAR,
            ));
        }
        if let Some(texture) = &tile.texture {
            painter.image(
                texture.id(),
                tile.region.bounds,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            true
        } else {
            false
        }
    }
}

type Tiles = FramePublisher<u64, Arc<Mutex<CachedTile>>>;

fn next_id() -> u64 {
    static ID: AtomicU64 = AtomicU64::new(0);
    ID.fetch_add(1, Ordering::Relaxed)
}

fn parse_tree(source: &str) -> Result<usvg::Tree, usvg::Error> {
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    usvg::Tree::from_str(source, &options)
}

struct RenderTile {
    source: Weak<str>,
    tree: Weak<OnceLock<Option<usvg::Tree>>>,
    region: Region,
    output: Weak<OnceLock<Option<ColorImage>>>,
    ctx: Context,
}

impl RenderTile {
    fn run(self) {
        // The frame cache drops the output when this page leaves the view or its region changes.
        let current = || self.output.strong_count() != 0;
        if !current() {
            return;
        }
        let (Some(source), Some(tree)) = (self.source.upgrade(), self.tree.upgrade()) else {
            return;
        };
        let rendered = tree
            .get_or_init(|| parse_tree(&source).ok())
            .as_ref()
            .and_then(|tree| self.region.render(tree, &current));
        if let Some(output) = self.output.upgrade() {
            let _ = output.set(rendered);
            drop(output);
            let current = current();
            drop(self.output);
            if current {
                self.ctx.request_repaint();
            }
        }
    }
}

fn submit(job: RenderTile) -> bool {
    static WORKER: OnceLock<Option<Sender<RenderTile>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (send, receive) = mpsc::channel::<RenderTile>();
            thread::Builder::new()
                .name("notesgraph-svg-page".into())
                .spawn(move || {
                    while let Ok(job) = receive.recv() {
                        job.run();
                    }
                })
                .ok()
                .map(|_| send)
        })
        .as_ref()
        .is_some_and(|worker| worker.send(job).is_ok())
}

impl Region {
    fn render(&self, tree: &usvg::Tree, current: &impl Fn() -> bool) -> Option<ColorImage> {
        if !current() {
            return None;
        }
        let mut pixels = tiny_skia::Pixmap::new(self.pixels[0], self.pixels[1])?;
        pixels.fill(tiny_skia::Color::WHITE);
        let size = tree.size();
        let paper = tiny_skia::PathBuilder::from_rect(tiny_skia::Rect::from_xywh(
            0.0,
            0.0,
            size.width(),
            size.height(),
        )?);
        let local = tiny_skia::Transform::from_translate(-size.width() * 0.5, -size.height() * 0.5)
            .post_scale(self.size.x / size.width(), self.size.y / size.height())
            .post_rotate(self.rotation);
        let scale = self
            .camera
            .zoom
            .units_on_screen(self.scale, f64::from(self.density));
        let extent = scale * f64::from(self.size.max_elem());
        if extent > 131_072.0 && is_plain(tree.root(), current) {
            let placement = Placement {
                camera: &self.camera,
                viewport: self.viewport,
                origin: &self.position,
                scale: self.scale,
                unit: 1.0,
            };
            let clip = |path: tiny_skia::Path| {
                let path = path.transform(local)?;
                let bounds = path.bounds();
                let screen = Rect::from_min_max(
                    placement.project(Pos2::new(bounds.left(), bounds.top())),
                    placement.project(Pos2::new(bounds.right(), bounds.bottom())),
                );
                if !screen.expand(self.density.recip()).intersects(self.bounds) {
                    return None;
                }
                vector_clip::clip(&path, &placement, self.bounds, self.density)
            };
            draw_plain(tree.root(), &clip, &mut pixels, current)?;
            apply_paper_mask(&mut pixels, &clip(paper)?, tiny_skia::Transform::identity())?;
        } else {
            // At extreme zooms a compound SVG may exceed resvg's affine precision.
            if !extent.is_finite() || extent > 16_777_216.0 || !current() {
                return None;
            }
            let center = self.camera.to_screen(&self.position, self.viewport);
            let origin = (center - self.bounds.min) * self.density;
            let transform = local
                .post_scale(scale as f32, scale as f32)
                .post_translate(origin.x, origin.y);
            resvg::render(tree, transform, &mut pixels.as_mut());
            if !current() {
                return None;
            }
            apply_paper_mask(&mut pixels, &paper, transform)?;
        }
        Some(ColorImage::from_rgba_premultiplied(
            self.pixels.map(|side| side as usize),
            pixels.data(),
        ))
    }
}

fn apply_paper_mask(
    pixels: &mut tiny_skia::Pixmap,
    paper: &tiny_skia::Path,
    transform: tiny_skia::Transform,
) -> Option<()> {
    let mut mask = tiny_skia::Mask::new(pixels.width(), pixels.height())?;
    mask.fill_path(paper, tiny_skia::FillRule::Winding, true, transform);
    pixels.apply_mask(&mask);
    Some(())
}

fn is_plain(group: &usvg::Group, current: &impl Fn() -> bool) -> bool {
    group.opacity().get() == 1.0
        && group.blend_mode() == usvg::BlendMode::Normal
        && group.clip_path().is_none()
        && group.mask().is_none()
        && group.filters().is_empty()
        && group.children().iter().all(|node| {
            current()
                && match node {
                    usvg::Node::Group(group) => is_plain(group, current),
                    usvg::Node::Path(path) => {
                        path.fill()
                            .is_none_or(|fill| matches!(fill.paint(), usvg::Paint::Color(_)))
                            && path.stroke().is_none_or(|stroke| {
                                matches!(stroke.paint(), usvg::Paint::Color(_))
                            })
                    }
                    _ => false,
                }
        })
}

fn draw_plain(
    group: &usvg::Group,
    clip: &impl Fn(tiny_skia::Path) -> Option<tiny_skia::Path>,
    pixels: &mut tiny_skia::Pixmap,
    current: &impl Fn() -> bool,
) -> Option<()> {
    for node in group.children() {
        if !current() {
            return None;
        }
        match node {
            usvg::Node::Group(group) => draw_plain(group, clip, pixels, current)?,
            usvg::Node::Path(path) if path.is_visible() => {
                let filled = path.fill().map(|fill| {
                    (
                        path.data().clone(),
                        fill.paint(),
                        fill.opacity(),
                        match fill.rule() {
                            usvg::FillRule::NonZero => tiny_skia::FillRule::Winding,
                            usvg::FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
                        },
                    )
                });
                let stroked = path.stroke().and_then(|stroke| {
                    let outline = path.data().stroke(&stroke.to_tiny_skia(), 1.0)?;
                    Some((
                        outline,
                        stroke.paint(),
                        stroke.opacity(),
                        tiny_skia::FillRule::Winding,
                    ))
                });
                let layers = match path.paint_order() {
                    usvg::PaintOrder::FillAndStroke => [filled, stroked],
                    usvg::PaintOrder::StrokeAndFill => [stroked, filled],
                };
                for (outline, color, opacity, rule) in layers.into_iter().flatten() {
                    if let usvg::Paint::Color(color) = color
                        && let Some(outline) =
                            outline.transform(path.abs_transform()).and_then(clip)
                    {
                        let mut paint = tiny_skia::Paint::default();
                        paint.set_color_rgba8(
                            color.red,
                            color.green,
                            color.blue,
                            (opacity.get() * 255.0).round() as u8,
                        );
                        pixels.fill_path(
                            &outline,
                            &paint,
                            rule,
                            tiny_skia::Transform::identity(),
                            None,
                        );
                    }
                }
            }
            _ => {}
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use egui::{Vec2, pos2};

    use super::*;
    use crate::{
        app::theme::Palette,
        board::items::Item,
        document::{Document, PaintMode, history::EditHistory},
    };

    #[test]
    fn pdf_tile_is_only_requested_for_the_visible_clip() {
        let svg = SvgPage {
            source: r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#.into(),
            tree: Arc::default(),
            id: next_id(),
        };
        let preview = RasterImage::from_rgba(1, 1, &[255; 4]).unwrap();
        let image = ImageBlock::new(WorldPoint::ZERO, Zoom::default(), Vec2::splat(1.0), preview);
        let camera = Camera::default();
        let viewport = Rect::from_min_max(Pos2::ZERO, pos2(100.0, 100.0));
        let page_bounds = Rect::from_min_max(pos2(50.0, 0.0), pos2(100.0, 100.0));
        let ctx = Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let layer = egui::LayerId::background();
            let outside = Rect::from_min_max(Pos2::ZERO, pos2(40.0, 100.0));
            let painter = Painter::new(ctx.clone(), layer, outside);
            assert!(!svg.paint(&image, &painter, &camera, viewport, page_bounds));
            ctx.memory_mut(|memory| assert!(memory.caches.cache::<Tiles>().get(&svg.id).is_none()));

            let visible = Rect::from_min_max(pos2(70.0, 20.0), pos2(90.0, 80.0));
            let painter = Painter::new(ctx.clone(), layer, visible);
            svg.paint(&image, &painter, &camera, viewport, page_bounds);
            ctx.memory_mut(|memory| {
                let tile = memory.caches.cache::<Tiles>().get(&svg.id).unwrap();
                assert_eq!(tile.lock().unwrap().region.bounds, visible);
            });
        });
    }

    #[test]
    fn svg_contains_both_vector_art_and_embedded_rasters_after_reopening() {
        let mut pixels = tiny_skia::Pixmap::new(1, 1).unwrap();
        pixels.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
        let png = STANDARD.encode(pixels.encode_png().unwrap());
        let source = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <path fill="#ff0000" d="M0 0H50V100H0Z"/>
            <image x="50" width="50" height="100" preserveAspectRatio="none" href="data:image/png;base64,{png}"/>
        </svg>"##,
        );
        let (svg, preview) = SvgPage::from_pdf(source.clone()).unwrap();
        let mut document = Document::default();
        EditHistory::default().put_item(
            &mut document,
            None,
            Item::Image(
                ImageBlock::new(
                    WorldPoint::ZERO,
                    Zoom::default(),
                    Vec2::splat(100.0),
                    preview,
                )
                .with_svg(svg),
            ),
        );
        let saved = serde_json::to_vec(&document).unwrap();
        let mut loaded = Document::read(saved.as_slice()).unwrap();
        let json = serde_json::to_value(&loaded.active().items()[0]).unwrap();
        assert_eq!(json["Image"]["svg"].as_str(), Some(source.as_str()));

        let tree = parse_tree(json["Image"]["svg"].as_str().unwrap()).unwrap();
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let image = Region {
            camera: Camera::default(),
            viewport,
            position: WorldPoint::ZERO,
            scale: Zoom::default(),
            size: Vec2::splat(100.0),
            rotation: 0.0,
            bounds: viewport,
            density: 1.0,
            pixels: [100, 100],
        }
        .render(&tree, &|| true)
        .unwrap();
        assert_eq!(image[(20, 50)], Color32::RED);
        assert_eq!(image[(80, 50)], Color32::BLUE);

        let mut camera = Camera::default();
        camera.zoom_at(20.0, viewport.center(), viewport);
        let ctx = Context::default();
        let mut paint = |camera: &Camera| {
            ctx.run(egui::RawInput::default(), |ctx| {
                let painter = Painter::new(ctx.clone(), egui::LayerId::background(), viewport);
                loaded.active_mut().paint_items(
                    &painter,
                    camera,
                    viewport,
                    Palette::new(false),
                    PaintMode::Batched,
                    None,
                );
            })
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let texture = loop {
            let frame = paint(&camera);
            if let Some((id, tile)) = frame.textures_delta.set.iter().find_map(|(id, delta)| {
                let egui::ImageData::Color(image) = &delta.image;
                (image.size == [100, 100]).then_some((*id, image))
            }) {
                assert_eq!(tile[(20, 50)], Color32::RED);
                assert_eq!(tile[(80, 50)], Color32::BLUE);
                break id;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "texture SVG produite en arrière-plan"
            );
            thread::sleep(std::time::Duration::from_millis(2));
        };
        camera.center = WorldPoint::from_units(1000.0, 0.0);
        camera.zoom_at(100.0, viewport.center(), viewport);
        assert!(paint(&camera).textures_delta.free.contains(&texture));
    }

    #[test]
    fn solid_vector_geometry_stays_sharp_at_extreme_zoom() {
        let tree = parse_tree(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <path d="M0 0H50V100H0Z"/>
        </svg>"#,
        )
        .unwrap();
        let viewport = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
        let mut camera = Camera::default();
        for _ in 0..1100 {
            camera.zoom_at(2.0, viewport.center(), viewport);
        }
        let region = Region {
            camera,
            viewport,
            position: WorldPoint::ZERO,
            scale: Zoom::default(),
            size: Vec2::splat(100.0),
            rotation: 0.0,
            bounds: viewport,
            density: 1.0,
            pixels: [100, 100],
        };
        let rendered = region.render(&tree, &|| true).unwrap();
        assert_eq!(rendered[(48, 50)], Color32::BLACK);
        assert_eq!(rendered[(52, 50)], Color32::WHITE);

        let checks = std::cell::Cell::new(0);
        assert!(
            region
                .render(&tree, &|| {
                    checks.set(checks.get() + 1);
                    checks.get() <= 2
                })
                .is_none()
        );
    }
}
