use std::{
    collections::VecDeque,
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

use egui::{ColorImage, Context};
use image::{ImageFormat, imageops::FilterType};

type Pixels = Result<Arc<ColorImage>, String>;

pub(super) const PREVIEW_SIDE: u32 = 512;

#[derive(Default)]
pub(super) struct Preview {
    requested: AtomicBool,
    pixels: OnceLock<Pixels>,
}

impl Preview {
    pub(super) fn request(
        self: &Arc<Self>,
        png: &Arc<[u8]>,
        side: u32,
        ctx: &Context,
    ) -> Option<&Pixels> {
        if let Some(pixels) = self.pixels.get() {
            return Some(pixels);
        }
        if !self.requested.swap(true, Ordering::Relaxed) {
            let job = Decode::new(png, self, side);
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
        self.pixels.get().is_some_and(Result::is_err)
    }

    pub(super) fn is_ready(&self) -> bool {
        self.pixels.get().is_some()
    }
}

pub(super) struct Decode {
    png: Weak<[u8]>,
    preview: Weak<Preview>,
    side: u32,
}

impl Decode {
    pub(super) fn new(png: &Arc<[u8]>, preview: &Arc<Preview>, side: u32) -> Self {
        Self {
            png: Arc::downgrade(png),
            preview: Arc::downgrade(preview),
            side,
        }
    }

    fn run(self) {
        if let (Some(png), Some(preview)) = (self.png.upgrade(), self.preview.upgrade()) {
            preview.pixels.get_or_init(|| decode(&png, self.side));
        }
    }
}

fn decode(png: &[u8], side: u32) -> Pixels {
    let source = image::load_from_memory_with_format(png, ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    let pixels = if source.width().max(source.height()) > side {
        source.resize(side, side, FilterType::Triangle)
    } else {
        source
    };
    let pixels = pixels.into_rgba8();
    Ok(Arc::new(ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    )))
}

enum Request {
    Visible(Decode, Context),
    Preload(Vec<Decode>),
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
                job.run();
                ctx.request_repaint();
            }
            Some(Request::Preload(jobs)) => preloads.extend(jobs),
            None => {
                if let Some(job) = preloads.pop_front() {
                    job.run();
                }
            }
        }
    }
}
