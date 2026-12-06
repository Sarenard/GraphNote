use std::sync::mpsc::{self, Receiver, TryRecvError};

use egui::{Context, Event, Key, RawInput, Vec2};

use crate::board::{camera::Zoom, coordinates::WorldPoint, items::RasterImage};

#[derive(Default)]
pub(super) struct PasteKeys {
    regular_press: [bool; 2],
    text_paste: bool,
    image_paste: bool,
}

impl PasteKeys {
    pub fn observe(&mut self, input: &RawInput, menu_text: bool) {
        if !input.focused {
            *self = Self::default();
            return;
        }
        let mut focus_changed = false;
        for event in &input.events {
            match event {
                Event::WindowFocused(_) => {
                    *self = Self::default();
                    focus_changed = true;
                }
                Event::Paste(_) if !menu_text => self.text_paste = true,
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } if matches!(key, Key::V | Key::Insert) => {
                    let shortcut_key = usize::from(*key == Key::Insert);
                    if *pressed {
                        self.regular_press[shortcut_key] = true;
                    } else if !std::mem::take(&mut self.regular_press[shortcut_key]) {
                        // egui-winit consumes a paste keypress, even when it finds no text.
                        // A release without the ordinary press identifies that shortcut.
                        let shortcut =
                            modifiers.command || (*key == Key::Insert && modifiers.shift);
                        let already_delivered = std::mem::take(&mut self.text_paste);
                        self.image_paste |= !already_delivered && (!focus_changed || shortcut);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn take_image_paste(&mut self) -> bool {
        std::mem::take(&mut self.image_paste)
    }
}

pub(super) struct PasteLocation {
    pub position: WorldPoint,
    pub scale: Zoom,
    pub size_limit: Vec2,
}

pub(super) enum PasteFallback {
    Text(String),
    ReadText,
    None,
}

pub(super) struct PasteJob {
    receiver: Receiver<Result<Option<RasterImage>, String>>,
    pub location: PasteLocation,
    pub fallback: PasteFallback,
}

impl PasteJob {
    pub fn start(
        ctx: &Context,
        location: PasteLocation,
        fallback: PasteFallback,
    ) -> std::io::Result<Self> {
        let (send, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("notesgraph-clipboard".into())
            .spawn(move || {
                let _ = send.send(read_image());
                ctx.request_repaint();
            })?;
        Ok(Self {
            receiver,
            location,
            fallback,
        })
    }

    pub fn poll(&self) -> Option<Result<Option<RasterImage>, String>> {
        match self.receiver.try_recv() {
            Ok(image) => Some(image),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Err("Lecture du presse-papiers interrompue.".into()))
            }
        }
    }
}

fn read_image() -> Result<Option<RasterImage>, String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
    match clipboard.get_image() {
        Ok(image) => RasterImage::from_rgba(image.width, image.height, &image.bytes).map(Some),
        Err(arboard::Error::ContentNotAvailable) => Ok(None),
        Err(error) => Err(format!("Impossible de coller l’image. {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    fn v(pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key: Key::V,
            physical_key: Some(Key::V),
            pressed,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn distinguishes_image_only_paste_from_text_and_ordinary_v() {
        let mut keys = PasteKeys::default();
        keys.observe(
            &RawInput {
                events: vec![v(true, Modifiers::NONE), v(false, Modifiers::NONE)],
                ..Default::default()
            },
            false,
        );
        assert!(!keys.take_image_paste());

        keys.observe(
            &RawInput {
                events: vec![Event::Paste("abc".into())],
                ..Default::default()
            },
            false,
        );
        keys.observe(
            &RawInput {
                events: vec![v(false, Modifiers::COMMAND)],
                ..Default::default()
            },
            false,
        );
        assert!(!keys.take_image_paste());

        keys.observe(
            &RawInput {
                events: vec![v(false, Modifiers::COMMAND)],
                ..Default::default()
            },
            false,
        );
        assert!(keys.take_image_paste());
        assert!(!keys.take_image_paste());

        keys.observe(
            &RawInput {
                events: vec![v(false, Modifiers::NONE)],
                ..Default::default()
            },
            false,
        );
        assert!(keys.take_image_paste());
    }
}
