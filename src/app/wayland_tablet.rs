use std::{
    error::Error,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

use egui::{Event, PointerButton, Pos2, RawInput, pos2};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_backend::client::{Backend, ObjectId, WaylandError};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat, wl_surface},
};
use wayland_protocols::wp::{
    cursor_shape::v1::client::{wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1},
    tablet::zv2::client::{
        zwp_tablet_manager_v2, zwp_tablet_pad_group_v2, zwp_tablet_pad_ring_v2,
        zwp_tablet_pad_strip_v2, zwp_tablet_pad_v2, zwp_tablet_seat_v2, zwp_tablet_tool_v2,
        zwp_tablet_v2,
    },
};

use wp_cursor_shape_device_v1::WpCursorShapeDeviceV1 as Cursor;
use wp_cursor_shape_manager_v1::WpCursorShapeManagerV1 as CursorManager;
use zwp_tablet_manager_v2::ZwpTabletManagerV2 as TabletManager;
use zwp_tablet_tool_v2::{ButtonState, ZwpTabletToolV2 as Tool};

// Evdev codes carried by zwp_tablet_tool_v2.button.
const BTN_RIGHT: u32 = 0x111;
const BTN_STYLUS3: u32 = 0x149;
const BTN_STYLUS: u32 = 0x14b;
const BTN_STYLUS2: u32 = 0x14c;

pub(super) struct WaylandTablet {
    events: Receiver<Vec<PenEvent>>,
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl WaylandTablet {
    pub(super) fn connect(
        ctx: &egui::Context,
        window: &(impl HasDisplayHandle + HasWindowHandle),
    ) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(window) = window.window_handle().ok()?.as_raw() else {
            return None;
        };

        // eframe owns the display for the lifetime of the app. Drop joins the worker before
        // eframe tears down the window. The surface ID is only used to recognize our window.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let surface = unsafe {
            ObjectId::from_ptr(
                wl_surface::WlSurface::interface(),
                window.surface.as_ptr().cast(),
            )
        }
        .ok()?;
        match Self::start(Connection::from_backend(backend), surface, ctx.clone()) {
            Ok(tablet) => tablet,
            Err(error) => {
                eprintln!("NotesGraph : impossible de connecter le stylet Wayland. {error}");
                None
            }
        }
    }

    fn start(
        connection: Connection,
        surface: ObjectId,
        ctx: egui::Context,
    ) -> Result<Option<Self>, Box<dyn Error>> {
        let (globals, mut queue) = registry_queue_init::<TabletEvents>(&connection)?;
        let handle = queue.handle();
        let Ok(manager) = globals.bind::<TabletManager, _, _>(&handle, 1..=1, ()) else {
            return Ok(None);
        };
        for seat in globals
            .contents()
            .clone_list()
            .into_iter()
            .filter(|global| global.interface == wl_seat::WlSeat::interface().name)
        {
            let seat: wl_seat::WlSeat = globals.registry().bind(seat.name, 1, &handle, ());
            manager.get_tablet_seat(&seat, &handle, ());
        }
        let mut state = TabletEvents {
            surface,
            cursor_manager: globals.bind(&handle, 1..=1, ()).ok(),
            active: None,
            events: Vec::new(),
        };
        let (send, events) = mpsc::channel();
        let (stop, shutdown) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("notesgraph-wayland-tablet".into())
            .spawn(move || {
                // Winit reads the shared socket. Only drain our queue here so that reading
                // tablet events cannot consume winit's wakeup. Repaint only when input arrives.
                let mut needs_flush = true;
                loop {
                    match queue.dispatch_pending(&mut state) {
                        Ok(count) => needs_flush |= count != 0,
                        Err(error) => {
                            eprintln!("NotesGraph : événements du stylet indisponibles. {error}");
                            if let Some((_, mut frame)) = state.active.take() {
                                frame.release(&mut state.events);
                            }
                            let _ = send.send(state.events);
                            ctx.request_repaint();
                            break;
                        }
                    }
                    if !state.events.is_empty() {
                        if send.send(std::mem::take(&mut state.events)).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                    if needs_flush {
                        match queue.flush() {
                            Ok(()) => needs_flush = false,
                            Err(WaylandError::Io(error))
                                if error.kind() == std::io::ErrorKind::WouldBlock => {}
                            Err(_) => break,
                        }
                    }
                    if shutdown.recv_timeout(Duration::from_millis(8))
                        != Err(RecvTimeoutError::Timeout)
                    {
                        break;
                    }
                }
            })?;
        Ok(Some(Self {
            events,
            stop,
            worker: Some(worker),
        }))
    }

    pub(super) fn append_events(&self, zoom_factor: f32, input: &mut RawInput) {
        let modifiers = input.modifiers;
        input
            .events
            .extend(self.events.try_iter().flatten().map(|event| {
                let to_points = |pos: Pos2| (pos.to_vec2() / zoom_factor).to_pos2();
                match event {
                    PenEvent::Move(pos) => Event::PointerMoved(to_points(pos)),
                    PenEvent::Button {
                        pos,
                        button,
                        pressed,
                    } => Event::PointerButton {
                        pos: to_points(pos),
                        button,
                        pressed,
                        modifiers,
                    },
                    PenEvent::Leave => Event::PointerGone,
                }
            }));
    }
}

impl Drop for WaylandTablet {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Debug, PartialEq)]
enum PenEvent {
    Move(Pos2),
    Button {
        pos: Pos2,
        button: PointerButton,
        pressed: bool,
    },
    Leave,
}

#[derive(Default)]
struct PenFrame {
    pos: Option<Pos2>,
    motion: Option<Pos2>,
    contact_change: Option<ContactChange>,
    tip_state: PenButtonState,
    side_buttons: [PenButtonState; 4],
    secondary_state: PenButtonState,
    proximity_change: ProximityChange,
}

#[derive(Clone, Copy)]
enum ContactChange {
    Pressed,
    Released,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ProximityChange {
    #[default]
    None,
    Leave,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PenButtonState {
    #[default]
    Released,
    Pressed,
}

impl PenButtonState {
    fn is_pressed(self) -> bool {
        self == Self::Pressed
    }
}

impl PenFrame {
    fn finish(&mut self, events: &mut Vec<PenEvent>) {
        self.emit_motion(events);
        self.emit_secondary_button(events);
        if let Some(change) = self.contact_change.take()
            && let Some(pos) = self.pos
            && let pressed = matches!(change, ContactChange::Pressed)
            && self.tip_state.is_pressed() != pressed
        {
            self.tip_state = if pressed {
                PenButtonState::Pressed
            } else {
                PenButtonState::Released
            };
            events.push(PenEvent::Button {
                pos,
                button: PointerButton::Primary,
                pressed,
            });
        }
    }

    fn side_button(&mut self, button: u32, state: WEnum<ButtonState>, events: &mut Vec<PenEvent>) {
        let index = match button {
            BTN_STYLUS => 0,
            BTN_STYLUS2 => 1,
            BTN_STYLUS3 => 2,
            BTN_RIGHT => 3,
            _ => return,
        };
        self.side_buttons[index] = match state {
            WEnum::Value(ButtonState::Pressed) => PenButtonState::Pressed,
            WEnum::Value(ButtonState::Released) => PenButtonState::Released,
            _ => return,
        };
        // KWin can send a side-button event without a terminating frame.
        self.emit_motion(events);
        self.emit_secondary_button(events);
    }

    fn emit_motion(&mut self, events: &mut Vec<PenEvent>) {
        if let Some(pos) = self.motion.take() {
            self.pos = Some(pos);
            events.push(PenEvent::Move(pos));
        }
    }

    fn emit_secondary_button(&mut self, events: &mut Vec<PenEvent>) {
        let pressed = self.side_buttons.iter().any(|button| button.is_pressed());
        if let Some(pos) = self.pos
            && self.secondary_state.is_pressed() != pressed
        {
            self.secondary_state = if pressed {
                PenButtonState::Pressed
            } else {
                PenButtonState::Released
            };
            events.push(PenEvent::Button {
                pos,
                button: PointerButton::Secondary,
                pressed,
            });
        }
    }

    fn release(&mut self, events: &mut Vec<PenEvent>) {
        if self.pos.is_some() {
            self.motion = None;
            self.contact_change = Some(ContactChange::Released);
            self.side_buttons.fill(PenButtonState::Released);
            self.finish(events);
            events.push(PenEvent::Leave);
        }
        *self = Self::default();
    }
}

struct TabletEvents {
    surface: ObjectId,
    cursor_manager: Option<CursorManager>,
    active: Option<(ObjectId, PenFrame)>,
    events: Vec<PenEvent>,
}

impl Dispatch<Tool, ()> for TabletEvents {
    fn event(
        state: &mut Self,
        tool: &Tool,
        event: zwp_tablet_tool_v2::Event,
        _: &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        use zwp_tablet_tool_v2::Event::*;
        if let ProximityIn {
            serial, surface, ..
        } = event
        {
            if surface.id() == state.surface {
                if let Some((_, mut previous)) = state.active.take() {
                    previous.release(&mut state.events);
                }
                if let Some(manager) = &state.cursor_manager {
                    let cursor = manager.get_tablet_tool_v2(tool, handle, ());
                    cursor.set_shape(serial, wp_cursor_shape_device_v1::Shape::Default);
                    cursor.destroy();
                }
                state.active = Some((tool.id(), PenFrame::default()));
            }
            return;
        }
        if matches!(event, Removed) {
            tool.destroy();
        }
        let Some((id, frame)) = &mut state.active else {
            return;
        };
        if *id != tool.id() {
            return;
        }
        match event {
            Motion { x, y } => frame.motion = Some(pos2(x as f32, y as f32)),
            Down { .. } => frame.contact_change = Some(ContactChange::Pressed),
            Up => frame.contact_change = Some(ContactChange::Released),
            Button {
                button,
                state: button_state,
                ..
            } => frame.side_button(button, button_state, &mut state.events),
            ProximityOut => frame.proximity_change = ProximityChange::Leave,
            Frame { .. } => {
                frame.finish(&mut state.events);
                if frame.proximity_change == ProximityChange::Leave {
                    frame.release(&mut state.events);
                    state.active = None;
                }
            }
            Removed => {
                frame.release(&mut state.events);
                state.active = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_tablet_seat_v2::ZwpTabletSeatV2, ()> for TabletEvents {
    fn event(
        _: &mut Self,
        _: &zwp_tablet_seat_v2::ZwpTabletSeatV2,
        _: zwp_tablet_seat_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    wayland_client::event_created_child!(TabletEvents, zwp_tablet_seat_v2::ZwpTabletSeatV2, [
        zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE => (zwp_tablet_v2::ZwpTabletV2, ()),
        zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE => (Tool, ()),
        zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE => (zwp_tablet_pad_v2::ZwpTabletPadV2, ()),
    ]);
}

impl Dispatch<zwp_tablet_v2::ZwpTabletV2, ()> for TabletEvents {
    fn event(
        _: &mut Self,
        tablet: &zwp_tablet_v2::ZwpTabletV2,
        event: zwp_tablet_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_tablet_v2::Event::Removed = event {
            tablet.destroy();
        }
    }
}

impl Dispatch<zwp_tablet_pad_v2::ZwpTabletPadV2, ()> for TabletEvents {
    fn event(
        _: &mut Self,
        pad: &zwp_tablet_pad_v2::ZwpTabletPadV2,
        event: zwp_tablet_pad_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_tablet_pad_v2::Event::Group { pad_group } => pad_group.destroy(),
            zwp_tablet_pad_v2::Event::Removed => pad.destroy(),
            _ => {}
        }
    }

    wayland_client::event_created_child!(TabletEvents, zwp_tablet_pad_v2::ZwpTabletPadV2, [
        zwp_tablet_pad_v2::EVT_GROUP_OPCODE => (zwp_tablet_pad_group_v2::ZwpTabletPadGroupV2, ()),
    ]);
}

impl Dispatch<zwp_tablet_pad_group_v2::ZwpTabletPadGroupV2, ()> for TabletEvents {
    fn event(
        _: &mut Self,
        _: &zwp_tablet_pad_group_v2::ZwpTabletPadGroupV2,
        event: zwp_tablet_pad_group_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_tablet_pad_group_v2::Event::Ring { ring } => ring.destroy(),
            zwp_tablet_pad_group_v2::Event::Strip { strip } => strip.destroy(),
            _ => {}
        }
    }

    wayland_client::event_created_child!(TabletEvents, zwp_tablet_pad_group_v2::ZwpTabletPadGroupV2, [
        zwp_tablet_pad_group_v2::EVT_RING_OPCODE => (zwp_tablet_pad_ring_v2::ZwpTabletPadRingV2, ()),
        zwp_tablet_pad_group_v2::EVT_STRIP_OPCODE => (zwp_tablet_pad_strip_v2::ZwpTabletPadStripV2, ()),
    ]);
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for TabletEvents {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

wayland_client::delegate_noop!(TabletEvents: ignore wl_seat::WlSeat);
wayland_client::delegate_noop!(TabletEvents: ignore TabletManager);
wayland_client::delegate_noop!(TabletEvents: ignore CursorManager);
wayland_client::delegate_noop!(TabletEvents: ignore Cursor);
wayland_client::delegate_noop!(TabletEvents: ignore zwp_tablet_pad_ring_v2::ZwpTabletPadRingV2);
wayland_client::delegate_noop!(TabletEvents: ignore zwp_tablet_pad_strip_v2::ZwpTabletPadStripV2);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::{NotesGraph, theme::Palette, tool::Tool},
        board::coordinates::WorldPoint,
        document::{Document, storage::Storage},
    };

    #[test]
    fn pen_contact_uses_the_position_from_its_wayland_frame() {
        let start = pos2(20.0, 40.0);
        let end = pos2(30.0, 45.0);
        let mut frame = PenFrame {
            contact_change: Some(ContactChange::Pressed),
            motion: Some(start),
            ..Default::default()
        };
        let mut events = Vec::new();
        frame.finish(&mut events);
        frame.motion = Some(end);
        frame.contact_change = Some(ContactChange::Released);
        frame.finish(&mut events);
        assert_eq!(
            events,
            [
                PenEvent::Move(start),
                PenEvent::Button {
                    pos: start,
                    button: PointerButton::Primary,
                    pressed: true
                },
                PenEvent::Move(end),
                PenEvent::Button {
                    pos: end,
                    button: PointerButton::Primary,
                    pressed: false
                },
            ]
        );
    }

    #[test]
    fn losing_the_pen_releases_all_pointer_buttons_once() {
        let pos = pos2(22.0, 44.0);
        let mut frame = PenFrame {
            pos: Some(pos),
            tip_state: PenButtonState::Pressed,
            secondary_state: PenButtonState::Pressed,
            side_buttons: [
                PenButtonState::Pressed,
                PenButtonState::Released,
                PenButtonState::Released,
                PenButtonState::Released,
            ],
            ..Default::default()
        };
        let mut events = Vec::new();
        frame.release(&mut events);
        frame.release(&mut events);
        assert_eq!(
            events,
            [
                PenEvent::Button {
                    pos,
                    button: PointerButton::Secondary,
                    pressed: false
                },
                PenEvent::Button {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false
                },
                PenEvent::Leave
            ]
        );
    }

    #[test]
    fn side_buttons_share_the_right_click_even_without_a_wayland_frame() {
        let pos = pos2(20.0, 40.0);
        let mut frame = PenFrame {
            motion: Some(pos),
            ..Default::default()
        };
        let mut events = Vec::new();
        let pressed = WEnum::Value(ButtonState::Pressed);
        let released = WEnum::Value(ButtonState::Released);
        frame.side_button(BTN_STYLUS, pressed, &mut events);
        frame.side_button(BTN_STYLUS2, pressed, &mut events);
        frame.side_button(BTN_STYLUS, released, &mut events);
        frame.side_button(BTN_STYLUS2, released, &mut events);
        assert_eq!(
            events,
            [
                PenEvent::Move(pos),
                PenEvent::Button {
                    pos,
                    button: PointerButton::Secondary,
                    pressed: true
                },
                PenEvent::Button {
                    pos,
                    button: PointerButton::Secondary,
                    pressed: false
                },
            ]
        );
    }

    #[test]
    fn dragging_with_a_side_button_pans_the_canvas_in_pen_mode() {
        let directory = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
        let ctx = egui::Context::default();
        let mut app = NotesGraph::new(&ctx, storage, document);
        app.tool = Tool::Pen;
        let (send, events) = mpsc::channel();
        let (stop, _) = mpsc::channel();
        let tablet = WaylandTablet {
            events,
            stop,
            worker: None,
        };
        let screen = egui::Rect::from_min_max(Pos2::ZERO, pos2(500.0, 500.0));
        let world_origin = WorldPoint::from_units(0.0, 0.0);
        let mut render = |events| {
            send.send(events).unwrap();
            let mut input = RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            tablet.append_events(ctx.zoom_factor(), &mut input);
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.show_canvas(ui, Palette::new(false), false);
                });
            });
            let board = app.document.active();
            (
                board.camera.to_screen(&world_origin, app.viewport),
                board.items().len(),
            )
        };

        let (origin, _) = render(Vec::new());
        let start = screen.center();
        let delta = egui::vec2(65.0, 30.0);
        let mut pen = PenFrame {
            motion: Some(start),
            ..Default::default()
        };
        let mut events = Vec::new();
        pen.side_button(BTN_STYLUS, WEnum::Value(ButtonState::Pressed), &mut events);
        assert_eq!(render(std::mem::take(&mut events)), (origin, 0));
        pen.motion = Some(start + delta);
        pen.finish(&mut events);
        assert_eq!(render(std::mem::take(&mut events)), (origin + delta, 0));
        pen.side_button(BTN_STYLUS, WEnum::Value(ButtonState::Released), &mut events);
        render(std::mem::take(&mut events));
        pen.motion = Some(start);
        pen.finish(&mut events);
        assert_eq!(render(events), (origin + delta, 0));
    }
}
