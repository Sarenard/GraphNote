use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use egui::{ColorImage, Context};
use image::{DynamicImage, ImageFormat, imageops::FilterType};

use super::image::ImageSource;
use crate::document::asset_store::AssetId;

type Pixels = Result<Arc<ColorImage>, String>;

pub(super) const PREVIEW_SIDE: u32 = 512;

#[derive(Default)]
pub(super) struct Preview {
    requested: AtomicBool,
    pixels: OnceLock<Pixels>,
}

pub(super) enum PreviewState {
    NotRequested,
    Decoding,
    Ready,
    Failed,
}

impl Preview {
    pub(super) fn state(&self) -> PreviewState {
        match self.pixels.get() {
            Some(Ok(_)) => PreviewState::Ready,
            Some(Err(_)) => PreviewState::Failed,
            None if self.requested.load(Ordering::Relaxed) => PreviewState::Decoding,
            None => PreviewState::NotRequested,
        }
    }

    pub(super) fn request(
        self: &Arc<Self>,
        source: &ImageSource,
        side: u32,
        ctx: &Context,
    ) -> Option<&Pixels> {
        if let Some(pixels) = self.pixels.get() {
            return Some(pixels);
        }
        if !self.requested.swap(true, Ordering::Relaxed) {
            let job = Decode::new(source, self, side);
            if !submit(Request::Visible(job, ctx.clone())) {
                return Some(
                    self.pixels
                        .get_or_init(|| Err("Décodage indisponible".into())),
                );
            }
        }
        self.pixels.get()
    }

    pub(super) fn is_failed(&self) -> bool {
        matches!(self.state(), PreviewState::Failed)
    }

    pub(super) fn is_ready(&self) -> bool {
        matches!(self.state(), PreviewState::Ready | PreviewState::Failed)
    }
}

pub(super) struct Decode {
    source: DecodeSource,
    preview: Weak<Preview>,
    side: u32,
}

enum DecodeSource {
    Memory(Weak<[u8]>, AssetId),
    File(PathBuf, AssetId),
}

impl Decode {
    pub(super) fn new(source: &ImageSource, preview: &Arc<Preview>, side: u32) -> Self {
        Self {
            source: match source {
                ImageSource::Memory { id, png } => DecodeSource::Memory(Arc::downgrade(png), *id),
                ImageSource::File { id, path } => DecodeSource::File(path.clone(), *id),
            },
            preview: Arc::downgrade(preview),
            side,
        }
    }

    fn run(self, decoder: &mut Decoder) {
        let Some(preview) = self.preview.upgrade() else {
            return;
        };
        let (png, id) = match self.source {
            DecodeSource::Memory(png, id) => (png.upgrade(), id),
            DecodeSource::File(path, id) => match fs::read(path) {
                Ok(png) => (Some(Arc::from(png)), id),
                Err(error) => {
                    preview.pixels.get_or_init(|| Err(error.to_string()));
                    return;
                }
            },
        };
        if let Some(png) = png {
            preview
                .pixels
                .get_or_init(|| decoder.decode(&png, id, self.side));
        }
    }
}

#[derive(Default)]
struct Decoder {
    last: Option<(AssetId, DynamicImage)>,
}

impl Decoder {
    fn decode(&mut self, png: &Arc<[u8]>, id: AssetId, side: u32) -> Pixels {
        let source = match self.last.take().filter(|(previous, _)| *previous == id) {
            Some((_, image)) => image,
            None => image::load_from_memory_with_format(png, ImageFormat::Png)
                .map_err(|error| error.to_string())?,
        };
        let preview = if source.width().max(source.height()) > side {
            let resized = source.resize(side, side, FilterType::Triangle).into_rgba8();
            color_image(&resized)
        } else if let Some(rgba) = source.as_rgba8() {
            color_image(rgba)
        } else {
            color_image(&source.to_rgba8())
        };
        // Keep only the last decoded source for consecutive requests at adjacent zooms.
        if png.len() <= 16 * 1024 * 1024 {
            self.last = Some((id, source));
        }
        Ok(Arc::new(preview))
    }
}

fn color_image(pixels: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    )
}

enum Request {
    Visible(Decode, Context),
    NearbyZoom(Decode),
    Preload(Vec<Decode>),
}

pub(super) fn preload_nearby_zoom(job: Decode) {
    submit(Request::NearbyZoom(job));
}

pub(super) fn preload(jobs: Vec<Decode>) {
    if !jobs.is_empty() {
        submit(Request::Preload(jobs));
    }
}

fn submit(request: Request) -> bool {
    static DECODER: OnceLock<Option<Sender<Request>>> = OnceLock::new();
    DECODER
        .get_or_init(|| {
            let (send, receive) = mpsc::channel();
            thread::Builder::new()
                .name("notesgraph-image-preview".into())
                .spawn(move || run(receive))
                .ok()
                .map(|_| send)
        })
        .as_ref()
        .is_some_and(|sender| sender.send(request).is_ok())
}

fn run(receive: Receiver<Request>) {
    let mut preloads: VecDeque<Decode> = VecDeque::new();
    let mut decoder = Decoder::default();
    loop {
        // Check for visible images before starting the next offscreen preview.
        let request = if preloads.is_empty() {
            let Ok(request) = receive.recv() else { break };
            Some(request)
        } else {
            receive.try_recv().ok()
        };
        match request {
            Some(Request::Visible(job, ctx)) => {
                job.run(&mut decoder);
                ctx.request_repaint();
            }
            Some(Request::NearbyZoom(job)) => preloads.push_front(job),
            Some(Request::Preload(jobs)) => preloads.extend(jobs),
            None => {
                if let Some(job) = preloads.pop_front() {
                    job.run(&mut decoder);
                }
            }
        }
    }
}
