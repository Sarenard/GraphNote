use std::{
    sync::{Arc, Mutex, OnceLock, Weak, mpsc},
    thread,
    time::{Duration, Instant},
};

use egui::{
    Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions,
    cache::FramePublisher, pos2,
};
use resvg::tiny_skia;

use super::{
    camera::{Camera, Zoom},
    coordinates::WorldPoint,
    vector::{Outline, Placement},
    vector_clip,
};

const DETAIL_DELAY: Duration = Duration::from_millis(70);
const PREVIEW_SIDE: f32 = 128.0;
const UV: Rect = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
type RasterTiles = Vec<(Rect, ColorImage)>;
type Pending = OnceLock<RasterTiles>;
type TileCache = FramePublisher<u64, Arc<Mutex<DisplayedTiles>>>;

#[derive(Clone, PartialEq)]
struct View {
    camera: Camera,
    viewport: Rect,
    scale: Zoom,
    unit: f64,
    art: Rect,
    clip: Rect,
    density: f32,
}

impl View {
    fn reproject(&self, bounds: Rect, next: &Self) -> Rect {
        if self.camera == next.camera && self.viewport == next.viewport {
            return bounds;
        }
        let project = |point| {
            let world = self.camera.to_world(point, self.viewport);
            next.camera.to_screen(&world, next.viewport)
        };
        Rect::from_min_max(project(bounds.min), project(bounds.max))
    }

    fn rasterize(
        &self,
        outlines: &[Outline],
        density: f32,
        tile_limit: usize,
        current: &impl Fn() -> bool,
    ) -> RasterTiles {
        let min = (self.clip.min * density).floor();
        let max = (self.clip.max * density).ceil();
        let placement = Placement {
            camera: &self.camera,
            viewport: self.viewport,
            origin: &WorldPoint::ZERO,
            scale: self.scale,
            unit: self.unit,
        };
        let mut tiles = Vec::new();
        let side = tile_limit as f32;
        for y in (min.y as i32..max.y as i32).step_by(tile_limit) {
            for x in (min.x as i32..max.x as i32).step_by(tile_limit) {
                if !current() {
                    return Vec::new();
                }
                let min = pos2(x as f32, y as f32);
                let max = pos2((min.x + side).min(max.x), (min.y + side).min(max.y));
                let visible = Rect::from_min_max(min / density, max / density);
                if let Some(image) = render_tile(
                    outlines,
                    &placement,
                    visible,
                    [max.x - min.x, max.y - min.y],
                    density,
                    current,
                    self.art,
                ) {
                    tiles.push((visible, image));
                }
            }
        }
        tiles
    }
}

struct ReadyTiles {
    view: View,
    coverage: Rect,
    textures: Vec<(Rect, TextureHandle)>,
}

impl ReadyTiles {
    fn upload(painter: &Painter, view: View, tiles: RasterTiles) -> Self {
        let mut coverage = Rect::NOTHING;
        let textures = tiles
            .into_iter()
            .map(|(bounds, image)| {
                coverage = coverage.union(bounds);
                let texture =
                    painter
                        .ctx()
                        .load_texture("détail vectoriel", image, TextureOptions::LINEAR);
                (bounds, texture)
            })
            .collect();
        Self {
            view,
            coverage,
            textures,
        }
    }

    fn covers(&self, view: &View) -> bool {
        self.coverage.is_positive()
            && self.view.scale == view.scale
            && self.view.unit == view.unit
            && view.camera.zoom.units_on_screen(self.view.camera.zoom, 1.0) <= 2.0
            && self
                .view
                .reproject(self.coverage, view)
                .expand(0.01)
                .contains_rect(view.clip)
    }

    fn paint(&self, painter: &Painter, view: &View, tint: Color32) {
        for (bounds, texture) in &self.textures {
            painter.image(texture.id(), self.view.reproject(*bounds, view), UV, tint);
        }
    }
}

struct DisplayedTiles {
    view: View,
    changed: Instant,
    ready: Option<ReadyTiles>,
    detail_state: DetailState,
}

enum DetailState {
    Needed,
    Rendering(Arc<Pending>),
    Settled,
}

pub(super) fn paint(
    painter: &Painter,
    placement: &Placement<'_>,
    id: u64,
    outlines: &Arc<Vec<Outline>>,
    art: Rect,
    visible: Rect,
    tint: Color32,
) {
    let clip = visible.intersect(painter.clip_rect());
    if !clip.is_positive() {
        return;
    }
    let ppp = painter.pixels_per_point();
    let clip = Rect::from_min_max(
        (clip.min * ppp).floor() / ppp,
        (clip.max * ppp).ceil() / ppp,
    );
    let view = View {
        camera: Camera {
            center: placement.camera.center.difference(placement.origin),
            zoom: placement.camera.zoom,
        },
        viewport: placement.viewport,
        scale: placement.scale,
        unit: placement.unit,
        art,
        clip,
        density: ppp.min((4_000_000.0 / clip.area()).sqrt()),
    };
    let ctx = painter.ctx();
    let state = ctx.memory_mut(|memory| {
        let cache = memory.caches.cache::<TileCache>();
        let state = cache.get(&id).cloned().unwrap_or_else(|| {
            Arc::new(Mutex::new(DisplayedTiles {
                view: view.clone(),
                changed: Instant::now(),
                ready: None,
                detail_state: DetailState::Needed,
            }))
        });
        cache.set(id, Arc::clone(&state));
        state
    });
    let mut state = state.lock().expect("cache des tuiles de texte");
    if state.view != view {
        state.view = view.clone();
        state.changed = Instant::now();
        state.detail_state = DetailState::Needed;
    }
    if let DetailState::Rendering(detail) = &mut state.detail_state
        && let Some(images) = Arc::get_mut(detail).and_then(OnceLock::take)
    {
        state.ready = Some(ReadyTiles::upload(painter, view.clone(), images));
        state.detail_state = DetailState::Settled;
    }

    let tile_limit = ctx.input(|input| input.max_texture_side).clamp(1, 2048);
    if state
        .ready
        .as_ref()
        .is_none_or(|tiles| !tiles.covers(&view))
    {
        let mut preview = view.clone();
        let art_screen = Rect::from_min_max(placement.project(art.min), placement.project(art.max));
        preview.clip = clip
            .expand2(clip.size() * 0.25)
            .intersect(art_screen.union(clip));
        let density = view
            .density
            .min(PREVIEW_SIDE / preview.clip.size().max_elem());
        let images = preview.rasterize(outlines, density, tile_limit, &|| true);
        state.ready = Some(ReadyTiles::upload(painter, preview, images));
        if density == view.density {
            state.detail_state = DetailState::Settled;
        }
    }
    if let Some(ready) = &state.ready {
        ready.paint(
            &painter.with_clip_rect(painter.clip_rect().intersect(placement.viewport)),
            &view,
            tint,
        );
    }

    if matches!(state.detail_state, DetailState::Needed) {
        let wait = DETAIL_DELAY.saturating_sub(state.changed.elapsed());
        if wait.is_zero() {
            let detail = Arc::new(Pending::new());
            if submit(Job {
                view,
                outlines: Arc::downgrade(outlines),
                output: Arc::downgrade(&detail),
                tile_limit,
                ctx: ctx.clone(),
            }) {
                state.detail_state = DetailState::Rendering(detail);
            } else {
                state.detail_state = DetailState::Settled;
            }
        } else {
            ctx.request_repaint_after(wait);
        }
    }
    if !matches!(state.detail_state, DetailState::Settled) {
        super::capture::wait_for_asset(ctx);
    }
}

struct Job {
    view: View,
    outlines: Weak<Vec<Outline>>,
    output: Weak<Pending>,
    tile_limit: usize,
    ctx: Context,
}

impl Job {
    fn run(self) {
        let current = || self.output.strong_count() != 0;
        if !current() {
            return;
        }
        let Some(outlines) = self.outlines.upgrade() else {
            return;
        };
        let images = self
            .view
            .rasterize(&outlines, self.view.density, self.tile_limit, &current);
        if let Some(output) = self.output.upgrade() {
            let _ = output.set(images);
            drop(output);
            drop(self.output);
            self.ctx.request_repaint();
        }
    }
}

fn submit(job: Job) -> bool {
    static WORKER: OnceLock<Option<mpsc::Sender<Job>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (send, receive) = mpsc::channel::<Job>();
            thread::Builder::new()
                .name("notesgraph-vector-tiles".into())
                .spawn(move || {
                    while let Ok(job) = receive.recv() {
                        job.run();
                    }
                })
                .ok()
                .map(|_| send)
        })
        .as_ref()
        .is_some_and(|sender| sender.send(job).is_ok())
}

fn render_tile(
    outlines: &[Outline],
    placement: &Placement<'_>,
    visible: Rect,
    [width, height]: [f32; 2],
    density: f32,
    current: &impl Fn() -> bool,
    art: Rect,
) -> Option<ColorImage> {
    let mut pixels = tiny_skia::Pixmap::new(width as u32, height as u32)?;
    let local_clip = placement.local_clip(visible.expand(density.recip()));
    let scale = placement
        .camera
        .zoom
        .units_on_screen(placement.scale, placement.unit)
        * f64::from(density);
    let origin = (placement
        .camera
        .to_screen(placement.origin, placement.viewport)
        - visible.min)
        * density;
    let extent = art
        .min
        .to_vec2()
        .abs()
        .max(art.max.to_vec2().abs())
        .max_elem();
    let affine =
        (f64::from(origin.abs().max_elem()) + f64::from(extent) * scale < 8192.0).then(|| {
            tiny_skia::Transform::from_scale(scale as f32, scale as f32)
                .post_translate(origin.x, origin.y)
        });
    for outline in outlines {
        if !current() {
            return None;
        }
        let bounds = outline.path.bounds();
        let bounds = Rect::from_min_max(
            pos2(bounds.left(), bounds.top()),
            pos2(bounds.right(), bounds.bottom()),
        );
        if !local_clip.map_or_else(
            || {
                visible.intersects(Rect::from_min_max(
                    placement.project(bounds.min),
                    placement.project(bounds.max),
                ))
            },
            |clip| clip.intersects(bounds),
        ) {
            continue;
        }
        if let Some(transform) = affine {
            pixels.fill_path(&outline.path, &outline.paint, outline.fill, transform, None);
        } else if let Some(path) = vector_clip::clip(&outline.path, placement, visible, density) {
            pixels.fill_path(
                &path,
                &outline.paint,
                outline.fill,
                tiny_skia::Transform::identity(),
                None,
            );
        }
    }
    Some(ColorImage::from_rgba_premultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.data(),
    ))
}
