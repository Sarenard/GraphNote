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
    Connection, Dispatch, Proxy, QueueHandle,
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
use zwp_tablet_tool_v2::ZwpTabletToolV2 as Tool;

pub(super) struct WaylandTablet {
    events: Receiver<Vec<PenEvent>>,
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl WaylandTablet {
    pub(super) fn connect(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = cc.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(window) = cc.window_handle().ok()?.as_raw() else {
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
        match Self::start(
            Connection::from_backend(backend),
            surface,
            cc.egui_ctx.clone(),
        ) {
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
                    PenEvent::Tip { pos, pressed } => Event::PointerButton {
                        pos: to_points(pos),
                        button: PointerButton::Primary,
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
    Tip { pos: Pos2, pressed: bool },
    Leave,
}

#[derive(Default)]
struct PenFrame {
    pos: Option<Pos2>,
    motion: Option<Pos2>,
    contact: Option<bool>,
    pressed: bool,
    leave: bool,
}

impl PenFrame {
    fn finish(&mut self, events: &mut Vec<PenEvent>) {
        if let Some(pos) = self.motion.take() {
            self.pos = Some(pos);
            events.push(PenEvent::Move(pos));
        }
        if let Some(pressed) = self.contact.take()
            && let Some(pos) = self.pos
            && self.pressed != pressed
        {
            self.pressed = pressed;
            events.push(PenEvent::Tip { pos, pressed });
        }
    }

    fn release(&mut self, events: &mut Vec<PenEvent>) {
        if let Some(pos) = self.pos {
            if self.pressed {
                events.push(PenEvent::Tip {
                    pos,
                    pressed: false,
                });
            }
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
            Down { .. } => frame.contact = Some(true),
            Up => frame.contact = Some(false),
            ProximityOut => frame.leave = true,
            Frame { .. } => {
                frame.finish(&mut state.events);
                if frame.leave {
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

    #[test]
    fn pen_contact_uses_the_position_from_its_wayland_frame() {
        let start = pos2(20.0, 40.0);
        let end = pos2(30.0, 45.0);
        let mut frame = PenFrame {
            contact: Some(true),
            motion: Some(start),
            ..Default::default()
        };
        let mut events = Vec::new();
        frame.finish(&mut events);
        frame.motion = Some(end);
        frame.contact = Some(false);
        frame.finish(&mut events);
        assert_eq!(
            events,
            [
                PenEvent::Move(start),
                PenEvent::Tip {
                    pos: start,
                    pressed: true
                },
                PenEvent::Move(end),
                PenEvent::Tip {
                    pos: end,
                    pressed: false
                },
            ]
        );
    }

    #[test]
    fn losing_the_pen_releases_the_tip_once_and_clears_the_position() {
        let pos = pos2(22.0, 44.0);
        let mut frame = PenFrame {
            pos: Some(pos),
            pressed: true,
            ..Default::default()
        };
        let mut events = Vec::new();
        frame.release(&mut events);
        frame.release(&mut events);
        assert_eq!(
            events,
            [
                PenEvent::Tip {
                    pos,
                    pressed: false
                },
                PenEvent::Leave
            ]
        );
    }
}
