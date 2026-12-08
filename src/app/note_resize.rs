use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

use egui::{Color32, CursorIcon, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::{
    board::items::{NoteDimensions, NoteFrame, NoteStyle},
    document::Board,
};

use super::theme::ACCENT;

const SIZE: f32 = 8.0;
const HIT_RADIUS: f32 = 9.0;

#[derive(Clone, Copy)]
pub(super) enum ResizeHandle {
    Corner,
    Width,
    Height,
}

impl ResizeHandle {
    pub(super) fn cursor(self, angle: f64) -> CursorIcon {
        let direction = angle
            + match self {
                Self::Corner => FRAC_PI_4,
                Self::Width => 0.0,
                Self::Height => FRAC_PI_2,
            };
        match ((direction / FRAC_PI_4).round() as i32).rem_euclid(4) {
            0 => CursorIcon::ResizeHorizontal,
            1 => CursorIcon::ResizeNwSe,
            2 => CursorIcon::ResizeVertical,
            _ => CursorIcon::ResizeNeSw,
        }
    }
}

pub(super) fn hit(frame: &NoteFrame, at: Pos2) -> Option<ResizeHandle> {
    handles(frame)
        .filter_map(|(handle, point)| {
            let distance = point.distance_sq(at);
            (distance <= HIT_RADIUS * HIT_RADIUS).then_some((handle, distance))
        })
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(handle, _)| handle)
}

pub(super) fn paint(painter: &Painter, frame: &NoteFrame) {
    for (_, point) in handles(frame) {
        if painter.clip_rect().expand(SIZE * 0.5).contains(point) {
            painter.rect(
                Rect::from_center_size(point, Vec2::splat(SIZE)),
                1.0,
                ACCENT,
                Stroke::new(1.0_f32, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
    }
}

fn handles(frame: &NoteFrame) -> impl Iterator<Item = (ResizeHandle, Pos2)> {
    let corner = frame.edge_points[0];
    [
        ResizeHandle::Corner,
        ResizeHandle::Width,
        ResizeHandle::Height,
    ]
    .into_iter()
    .zip(frame.edge_points)
    .filter(move |(handle, point)| {
        matches!(handle, ResizeHandle::Corner) || corner.distance_sq(*point) >= SIZE * SIZE
    })
}

pub(super) struct NoteResize {
    pub index: usize,
    pub original: NoteDimensions,
    last: NoteDimensions,
    frame: NoteFrame,
    handle: ResizeHandle,
    start: Pos2,
}

impl NoteResize {
    pub(super) fn new(index: usize, frame: NoteFrame, handle: ResizeHandle, start: Pos2) -> Self {
        Self {
            index,
            original: frame.dimensions,
            last: frame.dimensions,
            frame,
            handle,
            start,
        }
    }

    pub(super) fn changed(&self) -> bool {
        self.original != self.last
    }

    pub(super) fn cursor(&self) -> CursorIcon {
        self.handle.cursor(self.frame.angle)
    }

    pub(super) fn update(&mut self, board: &mut Board, pointer: Pos2) {
        let delta = pointer - self.start;
        let (sin, cos) = self.frame.angle.sin_cos();
        let dx = cos * f64::from(delta.x) + sin * f64::from(delta.y);
        let dy = cos * f64::from(delta.y) - sin * f64::from(delta.x);
        let resize = |side: usize, movement: f64| {
            (self.frame.size[side] + movement / self.frame.screen_unit)
                .clamp(f64::from(NoteStyle::MIN_SIDE), f64::from(f32::MAX)) as f32
        };
        let mut next = self.original;
        if !matches!(self.handle, ResizeHandle::Height) && dx.abs() >= 0.5 {
            next.width = resize(0, dx);
            next.wrap_to_width = true;
        }
        if !matches!(self.handle, ResizeHandle::Width) && dy.abs() >= 0.5 {
            next.height = resize(1, dy);
        }
        if next != self.last {
            self.last = next;
            board.swap_note_dimensions(self.index, &mut next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Key, Modifiers, PointerButton, RawInput, vec2};

    use crate::{
        app::{NotesGraph, theme::Palette},
        board::{
            coordinates::WorldPoint,
            items::{Item, NoteKind, TextNote},
        },
        document::{Document, storage::Storage},
    };

    #[test]
    fn dragging_a_selected_notes_handle_reflows_text_and_can_be_undone() {
        let ctx = Context::default();
        let directory = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
        let mut app = NotesGraph::new(&ctx, storage, document);
        let anchor = WorldPoint::from_units(-125.0, -85.0);
        let source = "Un texte assez long pour revenir à la ligne.";
        let note = Item::Note(TextNote::new(
            anchor.clone(),
            source.to_owned(),
            NoteKind::Text,
        ));
        let note = note.transformed(&anchor, FRAC_PI_2, 1.25).unwrap();
        app.edits.put_item(&mut app.document, None, note);
        app.selection.select(0..1);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 900.0));
        let run = |app: &mut NotesGraph, events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            app.show_canvas(ui, Palette::new(false), false);
                        });
                },
            );
        };
        let frame = |app: &NotesGraph| {
            let board = app.document.active();
            board.items()[0]
                .note_frame(&board.camera, app.viewport)
                .unwrap()
        };
        let click = |at, pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        run(&mut app, vec![]);
        let original = frame(&app);
        let right = original.edge_points[1];
        let narrower = right + vec2(0.0, (110.0 - original.size[0]) as f32 * 1.25);
        run(
            &mut app,
            vec![Event::PointerMoved(right), click(right, true)],
        );
        run(&mut app, vec![Event::PointerMoved(narrower)]);
        assert!(app.selection.is_moving());
        run(&mut app, vec![click(narrower, false)]);
        let resized = frame(&app);
        assert!((resized.size[0] - 110.0).abs() < 0.1);
        assert!(resized.size[1] > original.size[1]);
        assert_eq!(resized.dimensions.height, original.dimensions.height);

        let corner = resized.edge_points[0];
        run(
            &mut app,
            vec![Event::PointerMoved(corner), click(corner, true)],
        );
        run(
            &mut app,
            vec![Event::PointerMoved(corner + vec2(-100.0, 80.0))],
        );
        assert!(app.selection.is_moving());
        run(
            &mut app,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(frame(&app).dimensions == resized.dimensions);
        assert!(app.edits.undo(&mut app.document));
        run(&mut app, vec![]);
        assert!(frame(&app).dimensions == original.dimensions);
        assert!(app.edits.redo(&mut app.document));
        run(&mut app, vec![]);
        assert!(frame(&app).dimensions == resized.dimensions);
        let item = &app.document.active().items()[0];
        assert_eq!(item.anchor(), &anchor);
        assert!(matches!(item.content(), Item::Note(note) if note.source == source));
    }
}
