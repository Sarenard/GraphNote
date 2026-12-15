use std::{
    io::{self, Write},
    process::Command,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

use egui::{Color32, ColorImage, Context, Event, Rect, UserData, ViewportCommand};

pub struct Ocr {
    state: State,
}

enum State {
    Capture {
        token: UserData,
        crop: Rect,
        deadline: Instant,
    },
    Running(Receiver<Result<String, String>>),
}

pub enum PollState {
    Waiting,
    Complete(Result<String, String>),
}

impl Ocr {
    pub fn start(ctx: &Context, area: Rect) -> Self {
        let scale = ctx.pixels_per_point();
        let crop = Rect::from_min_max(area.min * scale, area.max * scale);
        let token = UserData::new(());
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(token.clone()));
        ctx.request_repaint();
        let deadline = Instant::now() + Duration::from_secs(3);
        Self {
            state: State::Capture {
                token,
                crop,
                deadline,
            },
        }
    }

    pub fn poll(&mut self, ctx: &Context) -> PollState {
        match &self.state {
            State::Capture {
                token,
                crop,
                deadline,
            } => {
                let image = ctx.input(|input| {
                    input.events.iter().find_map(|event| match event {
                        Event::Screenshot {
                            user_data, image, ..
                        } if user_data == token => Some(Arc::clone(image)),
                        _ => None,
                    })
                });
                if let Some(image) = image {
                    let crop = *crop;
                    let ctx = ctx.clone();
                    let (send, receive) = mpsc::channel();
                    let worker = std::thread::Builder::new()
                        .name("notesgraph-ocr".into())
                        .spawn(move || {
                            let result = recognize(&image, crop).map_err(|error| error.to_string());
                            let _ = send.send(result);
                            ctx.request_repaint();
                        });
                    match worker {
                        Ok(_) => self.state = State::Running(receive),
                        Err(error) => return PollState::Complete(Err(error.to_string())),
                    }
                } else if Instant::now() >= *deadline {
                    return PollState::Complete(Err("La capture de la zone OCR a échoué.".into()));
                } else {
                    ctx.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
                }
                PollState::Waiting
            }
            State::Running(receive) => match receive.try_recv() {
                Ok(result) => PollState::Complete(result),
                Err(TryRecvError::Disconnected) => {
                    PollState::Complete(Err("La reconnaissance a été interrompue.".into()))
                }
                Err(TryRecvError::Empty) => PollState::Waiting,
            },
        }
    }
}

fn recognize(image: &ColorImage, crop: Rect) -> io::Result<String> {
    let languages = Command::new("tesseract")
        .arg("--list-langs")
        .output()
        .map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                io::Error::other(
                    "Installez Tesseract et les données de langue pour utiliser l’OCR.",
                )
            } else {
                error
            }
        })?;
    if !languages.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&languages.stderr).into_owned(),
        ));
    }
    let installed = String::from_utf8_lossy(&languages.stdout);
    let languages: Vec<_> = installed
        .lines()
        .skip(1)
        .map(str::trim)
        .filter(|&lang| !lang.is_empty() && lang != "osd")
        .collect();
    let language = match (languages.contains(&"fra"), languages.contains(&"eng")) {
        (true, true) => "fra+eng",
        (true, false) => "fra",
        (false, true) => "eng",
        (false, false) => languages.first().copied().ok_or_else(|| {
            io::Error::other(
                "Installez les données d’une langue pour Tesseract, par exemple fra ou eng.",
            )
        })?,
    };
    let mut temporary = tempfile::Builder::new().suffix(".pgm").tempfile()?;
    write_crop(temporary.as_file_mut(), image, crop)?;
    let output = Command::new("tesseract")
        .arg(temporary.path())
        .args(["stdout", "--psm", "6", "--dpi", "300", "-l", language])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if text.is_empty() {
        return Err(io::Error::other("Aucun texte reconnu dans la zone."));
    }
    Ok(text)
}

fn write_crop(mut output: impl Write, image: &ColorImage, crop: Rect) -> io::Result<()> {
    let [screen_width, screen_height] = image.size;
    let left = (crop.left().floor() as usize).min(screen_width);
    let right = (crop.right().ceil() as usize).min(screen_width);
    let top = (crop.top().floor() as usize).min(screen_height);
    let bottom = (crop.bottom().ceil() as usize).min(screen_height);
    if left >= right || top >= bottom {
        return Err(io::Error::other("La zone OCR est vide."));
    }
    let luminance = |pixel: Color32| {
        let value =
            77 * u16::from(pixel.r()) + 150 * u16::from(pixel.g()) + 29 * u16::from(pixel.b());
        (value >> 8) as u8
    };

    let pixels = &image.pixels;
    let perimeter = pixels[top * screen_width + left..top * screen_width + right]
        .iter()
        .chain(&pixels[(bottom - 1) * screen_width + left..(bottom - 1) * screen_width + right]);
    let dark = perimeter
        .map(|&pixel| usize::from(luminance(pixel)))
        .sum::<usize>()
        < 2 * (right - left) * 128;

    let padding = 12;
    let width = (right - left) * 2 + padding * 2;
    let height = (bottom - top) * 2 + padding * 2;
    writeln!(output, "P5\n{width} {height}\n255")?;
    let white = vec![255; width];
    let mut row = white.clone();
    for _ in 0..padding {
        output.write_all(&white)?;
    }
    for y in top..bottom {
        for (pair, &pixel) in row[padding..width - padding]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&pixels[y * screen_width + left..y * screen_width + right])
        {
            let value = luminance(pixel);
            pair.fill(if dark { 255 - value } else { value });
        }
        output.write_all(&row)?;
        output.write_all(&row)?;
    }
    for _ in 0..padding {
        output.write_all(&white)?;
    }
    output.flush()
}
