use std::sync::mpsc::{self, Receiver, TryRecvError};

use egui::{Context, Event, Key, RawInput, Vec2};

use crate::board::{camera::Zoom, coordinates::WorldPoint, items::RasterImage};

#[derive(Default)]
pub(super) struct PasteKeys {
    regular_press: [KeyPressState; 2],
    text_delivery: TextPasteDelivery,
    image_request: ImagePasteRequest,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum KeyPressState {
    #[default]
    Released,
    Pressed,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum TextPasteDelivery {
    #[default]
    NoTextEvent,
    Delivered,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ImagePasteRequest {
    #[default]
    Idle,
    Pending,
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
                Event::Paste(_) if !menu_text => self.text_delivery = TextPasteDelivery::Delivered,
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } if matches!(key, Key::V | Key::Insert) => {
                    let shortcut_key = usize::from(*key == Key::Insert);
                    if *pressed {
                        self.regular_press[shortcut_key] = KeyPressState::Pressed;
                    } else if std::mem::replace(
                        &mut self.regular_press[shortcut_key],
                        KeyPressState::Released,
                    ) == KeyPressState::Released
                    {
                        // egui-winit consumes a paste keypress, even when it finds no text.
                        // A release without the ordinary press identifies that shortcut.
                        let shortcut =
                            modifiers.command || (*key == Key::Insert && modifiers.shift);
                        let already_delivered = std::mem::replace(
                            &mut self.text_delivery,
                            TextPasteDelivery::NoTextEvent,
                        ) == TextPasteDelivery::Delivered;
                        if !already_delivered && (!focus_changed || shortcut) {
                            self.image_request = ImagePasteRequest::Pending;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    pub fn take_image_paste(&mut self) -> bool {
        std::mem::replace(&mut self.image_request, ImagePasteRequest::Idle)
            == ImagePasteRequest::Pending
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

pub(super) enum PastePoll {
    Pending,
    Complete(Result<Option<RasterImage>, String>),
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

    pub fn poll(&self) -> PastePoll {
        match self.receiver.try_recv() {
            Ok(image) => PastePoll::Complete(image),
            Err(TryRecvError::Empty) => PastePoll::Pending,
            Err(TryRecvError::Disconnected) => {
                PastePoll::Complete(Err("Lecture du presse-papiers interrompue.".into()))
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
