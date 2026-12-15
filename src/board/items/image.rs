use std::{any::Any, collections::HashMap, io::Cursor, path::PathBuf, sync::Arc};

use base64::{Engine as _, display::Base64Display, engine::general_purpose::STANDARD};
use egui::{
    Align2, Color32, ColorImage, FontId, Mesh, Painter, Pos2, Rect, TextureFilter, TextureHandle,
    TextureOptions, Vec2, cache::CacheTrait, emath::Rot2, epaint::Vertex, pos2,
};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, ImageReader, codecs::png::PngEncoder};
use num_rational::BigRational;
use num_traits::ToPrimitive;
use serde::{
    Deserialize, Deserializer, Serialize, Serializer, de::Error, ser::Error as SerError,
    ser::SerializeMap,
};

use super::{
    ItemGeometry, SvgPage,
    image_previews::{self, Decode, PREVIEW_SIDE, Preview},
};
use crate::board::{
    camera::{Camera, Zoom},
    coordinates::{Coordinate, WorldBounds, WorldPoint},
};
use crate::document::asset_store::{self, AssetId};

#[derive(Clone)]
pub(super) enum ImageSource {
    Memory { id: AssetId, png: Arc<[u8]> },
    File { id: AssetId, path: PathBuf },
}

impl ImageSource {
    fn id(&self) -> AssetId {
        match self {
            Self::Memory { id, .. } | Self::File { id, .. } => *id,
        }
    }

    fn load_png(&self) -> Result<Arc<[u8]>, String> {
        match self {
            Self::Memory { png, .. } => Ok(Arc::clone(png)),
            Self::File { path, .. } => std::fs::read(path)
                .map(Arc::from)
                .map_err(|error| error.to_string()),
        }
    }

    fn is_memory(&self) -> bool {
        matches!(self, Self::Memory { .. })
    }
}

#[derive(Clone)]
pub struct RasterImage {
    source: ImageSource,
    pixels: [u32; 2],
    preview: Arc<Preview>,
}

impl PartialEq for RasterImage {
    fn eq(&self, other: &Self) -> bool {
        self.pixels == other.pixels && self.source.id() == other.source.id()
    }
}

const RETAIN_FRAMES: u64 = 30;
const MAX_IDLE_TEXTURE_BYTES: usize = 64 * 1024 * 1024;
const IMAGE_TEXTURE_OPTIONS: TextureOptions =
    TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear));
const PIXEL_TEXTURE_OPTIONS: TextureOptions = TextureOptions {
    magnification: TextureFilter::Nearest,
    ..IMAGE_TEXTURE_OPTIONS
};

#[derive(Default)]
struct ImagePreviews {
    frame: u64,
    images: HashMap<(AssetId, bool), ImagePreview>,
}

impl CacheTrait for ImagePreviews {
    fn update(&mut self) {
        let frame = self.frame;
        let mut idle_bytes = 0;
        self.images.retain(|_, preview| {
            if preview.last_used == frame {
                preview.previous_side = std::mem::take(&mut preview.requested_side);
                return true;
            }
            preview.detail = DetailPreviewState::Idle;
            let keep = frame - preview.last_used < RETAIN_FRAMES
                && preview.texture.is_some()
                && match &preview.source {
                    ImageSource::Memory { png, .. } => Arc::strong_count(png) > 1,
                    ImageSource::File { .. } => true,
                };
            if keep {
                idle_bytes += preview.texture_bytes;
            }
            keep
        });
        if idle_bytes > MAX_IDLE_TEXTURE_BYTES {
            let mut idle: Vec<_> = self
                .images
                .iter()
                .filter(|(_, preview)| preview.last_used != frame)
                .map(|(&key, preview)| (preview.last_used, key, preview.texture_bytes))
                .collect();
            idle.sort_unstable();
            for (_, key, bytes) in idle {
                self.images.remove(&key);
                idle_bytes -= bytes;
                if idle_bytes <= MAX_IDLE_TEXTURE_BYTES {
                    break;
                }
            }
        }
        self.frame += 1;
    }

    fn len(&self) -> usize {
        self.images.len()
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

struct ImagePreview {
    source: ImageSource,
    last_used: u64,
    previous_side: u32,
    requested_side: u32,
    texture_bytes: usize,
    texture: Option<(u32, TextureHandle)>,
    detail: DetailPreviewState,
}

enum DetailPreviewState {
    Idle,
    Requested { side: u32, preview: Arc<Preview> },
}

impl RasterImage {
    pub fn from_png(png: Vec<u8>) -> Result<Self, image::ImageError> {
        let (width, height) =
            ImageReader::with_format(Cursor::new(&png), ImageFormat::Png).into_dimensions()?;
        let png: Arc<[u8]> = png.into();
        Ok(Self {
            source: ImageSource::Memory {
                id: AssetId::of(&png),
                png,
            },
            pixels: [width, height],
            preview: Arc::default(),
        })
    }

    pub fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Result<Self, String> {
        let dimensions = || {
            let width = u32::try_from(width).ok()?;
            let height = u32::try_from(height).ok()?;
            if width == 0 || height == 0 {
                return None;
            }
            let expected = (width as usize)
                .checked_mul(height as usize)?
                .checked_mul(4)?;
            (expected == rgba.len()).then_some([width, height])
        };
        let [width, height] = dimensions().ok_or("Dimensions de l’image invalides.")?;
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(rgba, width, height, ExtendedColorType::Rgba8)
            .map_err(|error| error.to_string())?;
        let png: Arc<[u8]> = png.into();
        Ok(Self {
            source: ImageSource::Memory {
                id: AssetId::of(&png),
                png,
            },
            pixels: [width, height],
            preview: Arc::default(),
        })
    }

    pub fn pixel_size(&self) -> Vec2 {
        Vec2::new(self.pixels[0] as f32, self.pixels[1] as f32)
    }

    pub fn paint_thumbnail(&self, painter: &Painter, area: Rect) {
        let size = self.pixel_size();
        let size = size * (area.size() / size).min_elem();
        let side = size.max_elem() * painter.pixels_per_point();
        if area.intersects(painter.clip_rect())
            && let Ok(Some(texture)) = self.preview(painter, f64::from(side), false)
        {
            painter.image(
                texture.id(),
                Rect::from_center_size(area.center(), size),
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }

    pub fn preload<'a>(images: impl IntoIterator<Item = &'a Self>) {
        // TODO: for documents with many images, preload around the viewport and
        // bound the RAM cache. For now one small preview per image keeps pan smooth.
        image_previews::preload(
            images
                .into_iter()
                .filter(|image| !image.preview.is_ready() && image.source.is_memory())
                .map(|image| Decode::new(&image.source, &image.preview, PREVIEW_SIDE))
                .collect(),
        );
    }

    fn preview(
        &self,
        painter: &Painter,
        physical_side: f64,
        pixelated: bool,
    ) -> Result<Option<TextureHandle>, ()> {
        let ctx = painter.ctx();
        let gpu_limit = ctx.input(|input| input.max_texture_side) as u32;
        let longest = self.pixels[0].max(self.pixels[1]);
        let max_side = gpu_limit.min(longest);
        let base_side = PREVIEW_SIDE.min(longest);
        let side = (physical_side.ceil().max(f64::from(base_side)) as u32)
            .checked_next_power_of_two()
            .unwrap_or(u32::MAX)
            .min(max_side);
        let key = (self.source.id(), pixelated);
        let options = if pixelated {
            PIXEL_TEXTURE_OPTIONS
        } else {
            IMAGE_TEXTURE_OPTIONS
        };
        let mut view = ctx
            .memory_mut(|memory| memory.caches.cache::<ImagePreviews>().images.remove(&key))
            .unwrap_or_else(|| ImagePreview {
                source: self.source.clone(),
                last_used: 0,
                previous_side: 0,
                requested_side: 0,
                texture_bytes: 0,
                texture: None,
                detail: DetailPreviewState::Idle,
            });

        // The same image can appear in several blocks at different scales.
        view.requested_side = view.requested_side.max(side);
        let recent_side = view.requested_side.max(view.previous_side);
        // Mipmaps let the current GPU texture cover the neighbouring lower zooms.
        match view.texture.as_ref().map(|(shown, _)| *shown) {
            None => view.update(self, ctx, side, base_side, gpu_limit, options),
            Some(shown) if shown < side || shown > gpu_limit => {
                view.update(self, ctx, side, base_side, gpu_limit, options);
            }
            Some(shown) if shown > recent_side.saturating_mul(2) => {
                view.update(self, ctx, recent_side, base_side, gpu_limit, options);
            }
            Some(_) => {}
        }
        if let Some((shown, _)) = &view.texture
            && *shown >= side
            && physical_side >= f64::from(*shown) * 0.75
        {
            view.preload_nearby_zoom(&self.source, shown.saturating_mul(2).min(max_side));
        }
        let texture = view.texture.as_ref().map(|(_, texture)| texture.clone());
        let failed = texture.is_none()
            && (self.preview.is_failed()
                || matches!(&view.detail, DetailPreviewState::Requested { preview, .. } if preview.is_failed()));
        ctx.memory_mut(|memory| {
            let cache = memory.caches.cache::<ImagePreviews>();
            view.last_used = cache.frame;
            cache.images.insert(key, view);
        });
        if failed { Err(()) } else { Ok(texture) }
    }
}

impl ImagePreview {
    fn preload_nearby_zoom(&mut self, source: &ImageSource, side: u32) {
        if self
            .texture
            .as_ref()
            .is_some_and(|(shown, _)| *shown < side)
            && !matches!(&self.detail, DetailPreviewState::Requested { side: size, .. } if *size == side)
        {
            let preview = Arc::new(Preview::default());
            image_previews::preload_nearby_zoom(Decode::new(source, &preview, side));
            self.detail = DetailPreviewState::Requested { side, preview };
        }
    }

    fn update(
        &mut self,
        raster: &RasterImage,
        ctx: &egui::Context,
        side: u32,
        base_side: u32,
        gpu_limit: u32,
        options: TextureOptions,
    ) {
        let mut base = None;
        if base_side <= gpu_limit && (side == base_side || self.texture.is_none()) {
            base = raster.preview.request(&raster.source, PREVIEW_SIDE, ctx);
        }

        let target = if side == base_side {
            self.detail = DetailPreviewState::Idle;
            base
        } else {
            if !matches!(&self.detail, DetailPreviewState::Requested { side: size, .. } if *size == side)
            {
                self.detail = DetailPreviewState::Requested {
                    side,
                    preview: Arc::default(),
                };
            }
            let DetailPreviewState::Requested { preview: slot, .. } = &self.detail else {
                unreachable!("aperçu détaillé demandé");
            };
            slot.request(&raster.source, side, ctx)
        };

        if let Some(Ok(image)) = target.cloned() {
            if self.upload(ctx, side, image, options) {
                self.detail = DetailPreviewState::Idle;
            } else {
                crate::board::capture::wait_for_asset(ctx);
            }
        } else {
            if target.is_none() {
                crate::board::capture::wait_for_asset(ctx);
            }
            if self.texture.is_none()
                && let Some(Ok(image)) = base
            {
                self.upload(ctx, base_side, Arc::clone(image), options);
            }
        }
    }

    fn upload(
        &mut self,
        ctx: &egui::Context,
        side: u32,
        image: Arc<ColorImage>,
        options: TextureOptions,
    ) -> bool {
        const FRAME_UPLOAD_BYTES: usize = 8 * 1024 * 1024;
        let pass = ctx.cumulative_pass_nr();
        // The extra mip levels occupy at most as much as the base level.
        let bytes = image.pixels.len() * size_of::<Color32>() * 2;
        let allowed = ctx.data_mut(|data| {
            let budget =
                data.get_temp_mut_or_default::<(u64, usize)>(egui::Id::new("image_uploads"));
            if budget.0 != pass {
                *budget = (pass, 0);
            }
            if budget.1 != 0 && budget.1 + bytes > FRAME_UPLOAD_BYTES {
                return false;
            }
            budget.1 += bytes;
            true
        });
        if !allowed {
            ctx.request_repaint();
            return false;
        }
        self.texture = Some((side, ctx.load_texture("image du tableau", image, options)));
        self.texture_bytes = bytes;
        true
    }
}

impl Serialize for RasterImage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let id = self.source.id();
        let stored = match &self.source {
            ImageSource::Memory { png, .. } => asset_store::store_memory(id, png),
            ImageSource::File { path, .. } => asset_store::store_file(id, path),
        }
        .map_err(<S::Error as SerError>::custom)?;
        if stored {
            let mut map = serializer.serialize_map(Some(3))?;
            map.serialize_entry("asset", &id)?;
            map.serialize_entry("width", &self.pixels[0])?;
            map.serialize_entry("height", &self.pixels[1])?;
            map.end()
        } else {
            let png = self
                .source
                .load_png()
                .map_err(<S::Error as SerError>::custom)?;
            serializer.collect_str(&Base64Display::new(&png, &STANDARD))
        }
    }
}

impl<'de> Deserialize<'de> for RasterImage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SavedRaster {
            Embedded(String),
            Sidecar {
                asset: AssetId,
                width: u32,
                height: u32,
            },
        }

        match SavedRaster::deserialize(deserializer)? {
            SavedRaster::Embedded(data) => {
                let png = STANDARD.decode(data).map_err(D::Error::custom)?;
                Self::from_png(png).map_err(D::Error::custom)
            }
            SavedRaster::Sidecar {
                asset,
                width,
                height,
            } if width > 0 && height > 0 => {
                let path = asset_store::path_for(asset).ok_or_else(|| {
                    D::Error::custom("Référence d’image hors contexte de fichier")
                })?;
                Ok(Self {
                    source: ImageSource::File { id: asset, path },
                    pixels: [width, height],
                    preview: Arc::default(),
                })
            }
            SavedRaster::Sidecar { .. } => Err(D::Error::custom("Dimensions d’image invalides")),
        }
    }
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct ImageBlock {
    pub position: WorldPoint,
    pub scale: Zoom,
    pub size: Vec2,
    pub rotation: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) pixelated: bool,
    raster: RasterImage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    svg: Option<SvgPage>,
}

impl ImageBlock {
    pub fn new(position: WorldPoint, scale: Zoom, size: Vec2, raster: RasterImage) -> Self {
        Self {
            position,
            scale,
            size,
            rotation: 0.0,
            pixelated: false,
            raster,
            svg: None,
        }
    }

    pub fn with_svg(mut self, svg: SvgPage) -> Self {
        self.svg = Some(svg);
        self
    }

    pub fn raster(&self) -> &RasterImage {
        &self.raster
    }

    pub(crate) fn is_pdf_page(&self) -> bool {
        self.svg.is_some()
    }

    pub(super) fn is_valid(&self) -> bool {
        self.size.x > 0.0
            && self.size.y > 0.0
            && self.size.max_elem() <= f32::MAX / 4.0
            && (-180.0..=180.0).contains(&self.rotation)
    }

    pub(super) fn resize_edge(&mut self, axis: usize, size: f64) {
        let next = size.clamp(f64::from(f32::MIN_POSITIVE), f64::from(f32::MAX / 4.0)) as f32;
        let mut local = Vec2::ZERO;
        local[axis] = (next - self.size[axis]) * 0.5;
        let offset = Rot2::from_angle(self.rotation.to_radians()) * local;
        self.position = self.position.offset(&self.scale.world_delta(offset));
        self.size[axis] = next;
    }

    pub(super) fn corners(&self) -> [WorldPoint; 4] {
        let half = self.size * 0.5;
        let turn = Rot2::from_angle(self.rotation.to_radians());
        [
            Vec2::new(-half.x, -half.y),
            Vec2::new(half.x, -half.y),
            Vec2::new(half.x, half.y),
            Vec2::new(-half.x, half.y),
        ]
        .map(|offset| self.position.offset(&self.scale.world_delta(turn * offset)))
    }

    pub(super) fn world_bounds(&self) -> WorldBounds {
        WorldBounds::from_points(self.corners().iter()).expect("quatre sommets d’image")
    }

    pub(super) fn paint(&self, painter: &Painter, camera: &Camera, viewport: Rect) -> ItemGeometry {
        let corners = self.corners();
        let polygon = projected_polygon(&corners, camera, viewport);
        let bounds = polygon.iter().fold(Rect::NOTHING, |bounds, vertex| {
            bounds.union(Rect::from_min_max(vertex.pos, vertex.pos))
        });
        if polygon.len() < 3
            || !bounds.intersects(viewport)
            || bounds.size().max_elem() * painter.pixels_per_point() < 1.0
        {
            return ItemGeometry::footprints(Vec::new());
        }

        let hit = polygon.iter().map(|vertex| vertex.pos).collect();
        if self.is_pdf_page() && !bounds.intersect(painter.clip_rect()).is_positive() {
            return ItemGeometry::footprints(vec![hit]);
        }
        let physical_side = camera.zoom.units_on_screen(
            self.scale,
            f64::from(self.size.max_elem()) * f64::from(painter.pixels_per_point()),
        );
        if physical_side > f64::from(self.raster.pixel_size().max_elem())
            && let Some(svg) = &self.svg
            && svg.paint(self, painter, camera, viewport, bounds)
        {
            return ItemGeometry::footprints(vec![hit]);
        }
        if self.pixelated && self.paint_visible_pixels(painter, camera, viewport, &corners) {
            return ItemGeometry::footprints(vec![hit]);
        }
        let preview = self.raster.preview(painter, physical_side, self.pixelated);
        if let Ok(Some(texture)) = preview {
            let mut mesh = Mesh::with_texture(texture.id());
            mesh.indices
                .extend((1..polygon.len() as u32 - 1).flat_map(|i| [0, i, i + 1]));
            mesh.vertices = polygon;
            painter.add(egui::Shape::mesh(mesh));
        } else {
            let area = bounds.intersect(viewport);
            painter.rect_filled(area, 0.0, Color32::DARK_GRAY);
            if preview.is_err() {
                painter.text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    "Image illisible",
                    FontId::proportional(14.0),
                    Color32::WHITE,
                );
            }
        }
        ItemGeometry::footprints(vec![hit])
    }

    fn paint_visible_pixels(
        &self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        corners: &[WorldPoint; 4],
    ) -> bool {
        let [width, height] = self.raster.pixels;
        // The base preview keeps JourneyMap tiles at their original resolution.
        // Power-of-two dimensions give exact binary fractions for pixel edges.
        if !(width.is_power_of_two()
            && height.is_power_of_two()
            && width.max(height) <= PREVIEW_SIDE)
        {
            return false;
        }
        let pixel = self.size / self.raster.pixel_size();
        let screen_pixel = camera
            .zoom
            .units_on_screen(self.scale, f64::from(pixel.min_elem()));
        if screen_pixel < f64::from(2.0 * viewport.size().max_elem()) {
            return false;
        }
        let preview = self
            .raster
            .preview
            .request(&self.raster.source, PREVIEW_SIDE, painter.ctx());
        let Some(Ok(image)) = preview else {
            if preview.is_none() {
                crate::board::capture::wait_for_asset(painter.ctx());
            }
            return false;
        };
        super::image_pixels::paint(painter, camera, viewport, corners, image);
        true
    }
}

pub(super) fn projected_polygon(
    corners: &[WorldPoint; 4],
    camera: &Camera,
    viewport: Rect,
) -> Vec<Vertex> {
    let uv = [Pos2::ZERO, pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
    let projector = camera.projector(viewport);
    let projected = corners.each_ref().map(|point| projector.project(point));
    if projected
        .iter()
        .all(|&point| (point - viewport.center()).abs().max_elem() < 65_536.0)
    {
        return projected
            .into_iter()
            .zip(uv)
            .map(|(pos, uv)| vertex(pos, uv))
            .collect();
    }

    // Clip before converting the coordinates to f32, so a very deep zoom
    // preserves both the visible edge of a rotated image and its texture coordinates.
    let center = viewport.center();
    let local = viewport.translate(-center.to_vec2());
    let mut polygon: Vec<_> = corners
        .iter()
        .zip(uv)
        .map(|(point, uv)| {
            let offset = point.difference(&camera.center);
            ClipVertex {
                position: [
                    camera.zoom.exact_screen_length(&offset.x).rational(),
                    camera.zoom.exact_screen_length(&offset.y).rational(),
                ],
                uv,
            }
        })
        .collect();
    for (axis, bound, is_min) in [
        (0, local.left(), true),
        (0, local.right(), false),
        (1, local.top(), true),
        (1, local.bottom(), false),
    ] {
        polygon = clip_polygon(
            polygon,
            axis,
            Coordinate::from_float(f64::from(bound)).rational(),
            is_min,
        );
    }
    polygon
        .into_iter()
        .map(|clipped| {
            let x = clipped.position[0].to_f32().expect("point dans la fenêtre");
            let y = clipped.position[1].to_f32().expect("point dans la fenêtre");
            vertex(center + Vec2::new(x, y), clipped.uv)
        })
        .collect()
}

fn vertex(pos: Pos2, uv: Pos2) -> Vertex {
    Vertex {
        pos,
        uv,
        color: Color32::WHITE,
    }
}

struct ClipVertex {
    position: [BigRational; 2],
    uv: Pos2,
}

fn clip_polygon(
    polygon: Vec<ClipVertex>,
    axis: usize,
    bound: BigRational,
    is_min: bool,
) -> Vec<ClipVertex> {
    let mut clipped = Vec::new();
    let inside = |point: &ClipVertex| {
        if is_min {
            point.position[axis] >= bound
        } else {
            point.position[axis] <= bound
        }
    };
    if let Some(first) = polygon.first() {
        for (start, end) in polygon
            .iter()
            .zip(polygon.iter().skip(1).chain(std::iter::once(first)))
        {
            if inside(start) {
                clipped.push(ClipVertex {
                    position: start.position.clone(),
                    uv: start.uv,
                });
            }
            if inside(start) != inside(end) {
                let t = (&bound - &start.position[axis])
                    / (&end.position[axis] - &start.position[axis]);
                let other = 1 - axis;
                let crossing =
                    &start.position[other] + (&end.position[other] - &start.position[other]) * &t;
                let position = if axis == 0 {
                    [bound.clone(), crossing]
                } else {
                    [crossing, bound.clone()]
                };
                let uv = start.uv + (end.uv - start.uv) * t.to_f32().expect("fraction d’arête");
                clipped.push(ClipVertex { position, uv });
            }
        }
    }
    clipped
}

#[cfg(test)]
mod tests {
    use egui::{Context, LayerId, RawInput, vec2};

    use super::*;
    use crate::{
        board::items::Item,
        document::{Document, asset_store, history::EditHistory},
    };

    fn sample() -> RasterImage {
        RasterImage::from_rgba(2, 1, &[200, 150, 100, 50, 20, 40, 60, 255]).unwrap()
    }

    #[test]
    fn sidecar_images_are_deduplicated_and_deserialized_lazily() {
        let directory = tempfile::tempdir().unwrap();
        let original = sample();
        let bytes = {
            let _context = asset_store::writing(directory.path());
            serde_json::to_vec(&[original.clone(), original.clone()]).unwrap()
        };
        let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(manifest[0]["asset"], manifest[1]["asset"]);
        assert_eq!(
            std::fs::read_dir(directory.path().join("assets"))
                .unwrap()
                .count(),
            1
        );

        let reopened: Vec<RasterImage> = {
            let _context = asset_store::reading(directory.path());
            serde_json::from_slice(&bytes).unwrap()
        };
        assert!(matches!(reopened[0].source, ImageSource::File { .. }));
        assert!(reopened[0] == original);
        assert_eq!(
            reopened[0].source.load_png().unwrap(),
            original.source.load_png().unwrap()
        );
    }

    #[test]
    fn storage_roundtrip_keeps_image_assets_lazy_through_undo_history() {
        use crate::{
            board::{camera::Zoom, coordinates::WorldPoint},
            document::storage::Storage,
        };

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Images.notesgraph");
        let original = sample();
        let image = ImageBlock::new(
            WorldPoint::ZERO,
            Zoom::default(),
            vec2(80.0, 40.0),
            original.clone(),
        );
        let mut document = Document::default();
        let mut history = EditHistory::default();
        assert!(history.put_item(&mut document, None, Item::Image(image)));
        assert!(history.set_image_sampling(&mut document, std::iter::once(0), true));
        assert!(history.set_image_sampling(&mut document, std::iter::once(0), false));
        drop(
            Storage::save_as_with_history(path.clone(), &document, Some(&history), false, false)
                .unwrap(),
        );

        let sidecar = asset_store::directory_for_document(&path).join("assets");
        assert_eq!(std::fs::read_dir(sidecar).unwrap().count(), 1);
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(manifest.get("history").is_none());
        let history_path = asset_store::directory_for_document(&path)
            .join("history")
            .join(manifest["history_ref"].as_str().unwrap());
        let compressed_history = std::fs::File::open(history_path).unwrap();
        let history: serde_json::Value =
            serde_json::from_reader(flate2::read::GzDecoder::new(compressed_history)).unwrap();
        assert_eq!(history.to_string().matches("\"asset\"").count(), 2);
        assert_eq!(manifest.to_string().matches("\"asset\"").count(), 1);

        let (mut reopened_storage, mut reopened) = Storage::open_file(path, None).unwrap();
        assert!(reopened_storage.history_is_loading());
        reopened.saved_history = Some(reopened_storage.wait_for_history().unwrap().unwrap());
        let mut reopened_history = reopened.take_history();
        let Item::Image(image) = &reopened.active().items()[0] else {
            panic!("image item expected");
        };
        assert!(matches!(image.raster.source, ImageSource::File { .. }));
        assert!(image.raster == original);
        assert!(reopened_history.undo(&mut reopened));
        assert!(reopened_history.undo(&mut reopened));
        let Item::Image(image) = &reopened.active().items()[0] else {
            panic!("image expected after undoing revisions");
        };
        assert!(matches!(image.raster.source, ImageSource::File { .. }));
        assert!(image.raster == original);
        assert!(reopened_history.redo(&mut reopened));
        assert!(reopened_history.redo(&mut reopened));
        let Item::Image(image) = &reopened.active().items()[0] else {
            panic!("image item expected after redo");
        };
        assert!(matches!(image.raster.source, ImageSource::File { .. }));
        assert_eq!(
            image.raster.source.load_png().unwrap(),
            original.source.load_png().unwrap()
        );
    }

    #[test]
    fn embedded_pixels_and_transforms_survive_undo_redo_and_reopening() {
        let raster = sample();
        let image = ImageBlock::new(
            WorldPoint::ZERO,
            Zoom::default(),
            vec2(80.0, 40.0),
            raster.clone(),
        );
        let mut document = Document::default();
        let mut history = EditHistory::default();
        history.put_item(&mut document, None, Item::Image(image.clone()));

        let mut transformed = image.clone();
        transformed.rotation = 90.0;
        transformed.size = vec2(140.0, 70.0);
        history.put_item(&mut document, Some(0), Item::Image(transformed));
        assert!(history.undo(&mut document));
        assert!(document.active().items()[0] == Item::Image(image));
        assert!(history.redo(&mut document));

        let bytes = serde_json::to_vec(&document).unwrap();
        let loaded = Document::read(bytes.as_slice()).unwrap();
        let Item::Image(saved) = &loaded.active().items()[0] else {
            panic!("image attendue");
        };
        assert_eq!(saved.rotation, 90.0);
        assert_eq!(saved.size, vec2(140.0, 70.0));
        assert!(saved.raster == raster);
        let png = saved.raster.source.load_png().unwrap();
        let pixels = image::load_from_memory_with_format(&png, ImageFormat::Png)
            .unwrap()
            .into_rgba8();
        assert_eq!(pixels.as_raw(), &[200, 150, 100, 50, 20, 40, 60, 255]);
    }

    #[test]
    fn preloaded_image_reuses_textures_at_nearby_zooms_and_after_leaving_the_view() {
        use std::{
            thread,
            time::{Duration, Instant},
        };

        let ctx = Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let raster = RasterImage::from_rgba(1024, 512, &vec![255; 1024 * 512 * 4]).unwrap();
        RasterImage::preload([&raster]);
        let wait_for = |ready: &dyn Fn() -> bool| {
            let limit = Instant::now() + Duration::from_secs(5);
            while !ready() {
                assert!(Instant::now() < limit, "aperçu préparé en arrière-plan");
                thread::sleep(Duration::from_millis(2));
            }
        };
        wait_for(&|| raster.preview.is_ready());

        let frame = |side, pixelated| {
            let mut view = None;
            let output = ctx.run(RawInput::default(), |ctx| {
                let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
                view = raster
                    .preview(&painter, side, pixelated)
                    .unwrap()
                    .map(|texture| (texture.id(), texture.size()));
            });
            let (id, size) = view.expect("aperçu préparé disponible dès la première image");
            let options = output
                .textures_delta
                .set
                .iter()
                .find_map(|(texture, delta)| (*texture == id).then_some(delta.options));
            (id, size, options)
        };

        let (first, size, uploaded) = frame(300.0, false);
        assert_eq!(size, [512, 256]);
        assert_eq!(uploaded, Some(IMAGE_TEXTURE_OPTIONS));
        let empty = ctx.run(RawInput::default(), |_| {});
        assert!(!empty.textures_delta.free.contains(&first));
        let (pixel_texture, size, uploaded) = frame(300.0, true);
        assert_eq!(size, [512, 256]);
        assert_eq!(uploaded, Some(PIXEL_TEXTURE_OPTIONS));
        assert_ne!(pixel_texture, first);
        assert_eq!(frame(300.0, false), (first, [512, 256], None));
        assert_eq!(frame(400.0, false), (first, [512, 256], None));

        // At this zoom the next resolution is prepared before it is requested.
        wait_for(&|| {
            ctx.memory_mut(|memory| {
                let detail = &memory.caches.cache::<ImagePreviews>().images
                    [&(raster.source.id(), false)]
                    .detail;
                matches!(detail, DetailPreviewState::Requested { side: 1024, preview } if preview.is_ready())
            })
        });
        let (detailed, size, uploaded) = frame(600.0, false);
        assert_eq!(size, [1024, 512]);
        assert_eq!(uploaded, Some(IMAGE_TEXTURE_OPTIONS));

        for side in [500.0, 600.0, 500.0, 900.0, 500.0, 600.0] {
            assert_eq!(frame(side, false), (detailed, [1024, 512], None));
        }

        let mut freed = false;
        for _ in 0..RETAIN_FRAMES {
            freed |= ctx
                .run(RawInput::default(), |_| {})
                .textures_delta
                .free
                .contains(&detailed);
        }
        assert!(freed);
        assert_eq!(frame(300.0, false).1, [512, 256]);
    }

    #[test]
    fn hits_the_rotated_image_and_clips_at_extreme_zoom() {
        let ctx = Context::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let mut image = ImageBlock::new(
            WorldPoint::ZERO,
            Zoom::default(),
            vec2(100.0, 100.0),
            sample(),
        );
        image.rotation = 45.0;
        let mut camera = Camera::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let shape = image.paint(&painter, &camera, viewport);
            assert!(shape.contains(viewport.center()));
            assert!(!shape.contains(viewport.center() + vec2(50.0, 50.0)));

            let top_left = image.corners()[0].clone();
            camera.center = top_left;
            for _ in 0..1100 {
                camera.zoom_at(2.0, viewport.center(), viewport);
            }
            let clipped = projected_polygon(&image.corners(), &camera, viewport);
            assert!(clipped.len() >= 3);
            assert!(clipped.iter().all(|vertex| viewport.contains(vertex.pos)));
            assert!(
                clipped
                    .iter()
                    .any(|vertex| vertex.uv.distance(Pos2::ZERO) < 0.001)
            );
        });
    }
}
