use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
};

use egui::Context;
use tempfile::NamedTempFile;

use super::{background, background::TaskPoll};

pub(super) struct Video {
    frames: Option<SyncSender<Vec<u8>>>,
    result: Receiver<io::Result<PathBuf>>,
    cancelled: Arc<AtomicBool>,
}

impl Video {
    pub fn start(
        ctx: &Context,
        path: PathBuf,
        replace: bool,
        size: [u32; 2],
        fps: u32,
    ) -> io::Result<Self> {
        let (send, receive) = mpsc::sync_channel(2);
        let cancelled = Arc::new(AtomicBool::new(false));
        let abort = Arc::clone(&cancelled);
        let repaint = ctx.clone();
        let result = background::start(ctx, "notesgraph-timelapse-encode", move || {
            encode(&path, replace, size, fps, receive, &abort, &|| {
                repaint.request_repaint()
            })?;
            Ok(path)
        })?;
        Ok(Self {
            frames: Some(send),
            result,
            cancelled,
        })
    }

    pub fn send(&self, pixels: Vec<u8>) -> io::Result<Option<Vec<u8>>> {
        let sender = self.frames.as_ref().expect("export en cours");
        match sender.try_send(pixels) {
            Ok(()) => Ok(None),
            Err(TrySendError::Full(pixels)) => Ok(Some(pixels)),
            Err(TrySendError::Disconnected(_)) => {
                Err(io::Error::other("L’encodeur vidéo s’est arrêté."))
            }
        }
    }

    pub fn finish_frames(&mut self) {
        self.frames = None;
    }

    pub fn poll(&self) -> io::Result<TaskPoll<PathBuf>> {
        background::poll(&self.result, "L’export vidéo a été interrompu.")
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

fn encode(
    path: &Path,
    replace: bool,
    [width, height]: [u32; 2],
    fps: u32,
    frames: Receiver<Vec<u8>>,
    cancelled: &AtomicBool,
    notify: &impl Fn(),
) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("Dossier parent introuvable."))?;
    let output = NamedTempFile::new_in(directory)?;
    let log = NamedTempFile::new()?;
    let mut ffmpeg = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
        ])
        .arg("-video_size")
        .arg(format!("{width}x{height}"))
        .arg("-framerate")
        .arg(fps.to_string())
        .args([
            "-i", "pipe:0", "-vf", "vflip", "-an", "-c:v", "libx264", "-pix_fmt", "yuv420p",
        ])
        .args([
            "-threads",
            "2",
            "-preset",
            "veryfast",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(output.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log.reopen()?))
        .spawn()
        .map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                io::Error::other("Installez FFmpeg avec l’encodeur libx264 pour exporter en MP4.")
            } else {
                error
            }
        })?;
    let mut input = ffmpeg.stdin.take().expect("entrée de FFmpeg");
    let sent = (|| {
        while let Ok(frame) = frames.recv() {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            input.write_all(&frame)?;
            notify();
        }
        Ok::<(), io::Error>(())
    })();
    drop(input);
    if cancelled.load(Ordering::Relaxed) {
        let _ = ffmpeg.kill();
    }
    let status = ffmpeg.wait()?;
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::other("Export annulé."));
    }
    if !status.success() {
        let log = fs::read_to_string(log.path()).unwrap_or_default();
        return Err(io::Error::other(format!(
            "Échec de FFmpeg ({status}). {}",
            log.trim()
        )));
    }
    sent?;
    output.as_file().sync_all()?;
    if replace {
        output.persist(path)?;
    } else {
        output.persist_noclobber(path)?;
    }
    Ok(())
}
