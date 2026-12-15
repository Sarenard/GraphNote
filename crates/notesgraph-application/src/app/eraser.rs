use std::collections::{BTreeMap, BTreeSet};

use egui::{CursorIcon, Event, Key, Painter, PointerButton, Pos2, Rect, Response, Stroke, Ui};

use crate::{
    board::{
        camera::Camera,
        items::{CutPreview, ErasePath, ItemGeometry},
    },
    document::{Board, ErasePreview},
};

use super::{NotesGraph, application::PointerGesture, theme::ACCENT};

pub(super) const DEFAULT_DIAMETER: f32 = 18.0;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum EraserMode {
    #[default]
    Objects,
    Parts,
}

pub(super) struct Eraser {
    last: Pos2,
    marks: Erasure,
}

enum Erasure {
    Objects(BTreeSet<usize>),
    Parts {
        points: Vec<Pos2>,
        hits: BTreeMap<usize, CutPreview>,
    },
}

struct EraseView<'a> {
    camera: &'a Camera,
    viewport: Rect,
    geometry: &'a [(usize, ItemGeometry)],
    pixels_per_point: f32,
    radius: f32,
}

impl EraseView<'_> {
    fn touched(&self, board: &mut Board, start: Pos2, end: Pos2, mode: EraserMode) -> Vec<usize> {
        let area = Rect::from_two_pos(start, end)
            .expand(self.radius)
            .intersect(self.viewport);
        if area.is_negative() {
            return Vec::new();
        }
        let projector = self.camera.projector(self.viewport);
        board
            .items_overlapping(area, self.camera, self.viewport)
            .into_iter()
            .filter(
                |&index| match self.geometry.binary_search_by_key(&index, |entry| entry.0) {
                    Ok(painted) => {
                        let shape = &self.geometry[painted].1;
                        match mode {
                            EraserMode::Objects => shape.touches_segment(start, end, self.radius),
                            EraserMode::Parts => shape.touches_underlying(start, end, self.radius),
                        }
                    }
                    Err(_) if mode == EraserMode::Parts => board.items()[index]
                        .visibility_bounds()
                        .is_some_and(|world| {
                            let bounds = Rect::from_min_max(
                                projector.project(&world.min),
                                projector.project(&world.max),
                            );
                            bounds.size().max_elem() * self.pixels_per_point <= 1.0
                                && ItemGeometry::card(bounds).touches_underlying(
                                    start,
                                    end,
                                    self.radius,
                                )
                        }),
                    Err(_) => false,
                },
            )
            .collect()
    }
}

impl Eraser {
    fn new(mode: EraserMode, at: Pos2) -> Self {
        Self {
            last: at,
            marks: match mode {
                EraserMode::Objects => Erasure::Objects(BTreeSet::new()),
                EraserMode::Parts => Erasure::Parts {
                    points: vec![at],
                    hits: BTreeMap::new(),
                },
            },
        }
    }

    pub(super) fn preview(&self) -> ErasePreview<'_> {
        match &self.marks {
            Erasure::Objects(hits) => ErasePreview::Objects(hits),
            Erasure::Parts { hits, .. } => ErasePreview::Parts(hits),
        }
    }

    fn refresh_preview(&mut self, radius: f32, pixels_per_point: f32) {
        if let Erasure::Parts { points, hits } = &mut self.marks {
            for preview in hits.values_mut() {
                preview.refresh_tail(points, radius, pixels_per_point);
            }
        }
    }

    fn sweep(&mut self, end: Pos2, view: &EraseView<'_>, board: &mut Board) -> bool {
        let changed = match &mut self.marks {
            Erasure::Objects(hits) => {
                let count = hits.len();
                let touched = view.touched(board, self.last, end, EraserMode::Objects);
                let items = board.items();
                let groups: BTreeSet<_> = touched
                    .into_iter()
                    .filter_map(|index| {
                        hits.insert(index)
                            .then(|| items[index].group_id())
                            .flatten()
                    })
                    .collect();
                if !groups.is_empty() {
                    hits.extend(items.iter().enumerate().filter_map(|(index, item)| {
                        item.group_id()
                            .filter(|id| groups.contains(id))
                            .map(|_| index)
                    }));
                }
                hits.len() != count
            }
            Erasure::Parts { points, hits } => {
                let start = points.len() - 1;
                let moved = self.last != end;
                if moved {
                    points.push(end);
                }
                let stop = points.len() - 1;
                for index in view.touched(board, self.last, end, EraserMode::Parts) {
                    hits.entry(index).or_default().record(
                        points,
                        start,
                        stop,
                        view.radius,
                        view.pixels_per_point,
                    );
                }
                moved && !hits.is_empty()
            }
        };
        self.last = end;
        changed
    }
}

impl NotesGraph {
    pub(super) fn handle_eraser(
        &mut self,
        ui: &Ui,
        response: &Response,
        painter: &Painter,
        camera: &Camera,
        geometry: &[(usize, ItemGeometry)],
    ) {
        if let Some(position) = response.hover_pos() {
            painter.circle_stroke(
                position,
                self.eraser_width * 0.5,
                Stroke::new(1.0_f32, ACCENT),
            );
            response.clone().on_hover_cursor(CursorIcon::Crosshair);
        }

        let mut finished = None;
        let view = EraseView {
            camera,
            viewport: response.rect,
            geometry,
            pixels_per_point: ui.pixels_per_point(),
            radius: self.eraser_width * 0.5,
        };
        let board = self.document.active_mut();
        let changed = ui.input(|input| {
            if !input.focused || input.key_pressed(Key::Escape) {
                let was_erasing = self.pointer_gesture.is_erasing();
                if was_erasing {
                    self.pointer_gesture = PointerGesture::Idle;
                }
                return was_erasing;
            }
            let mut changed = false;
            for event in &input.events {
                match *event {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        ..
                    } if response.contains_pointer() && response.rect.contains(pos) => {
                        let mut gesture = Eraser::new(self.eraser_mode, pos);
                        gesture.sweep(pos, &view, board);
                        self.pointer_gesture = PointerGesture::Erasing(gesture);
                        changed = true;
                    }
                    Event::PointerMoved(pos)
                        if let PointerGesture::Erasing(gesture) = &mut self.pointer_gesture =>
                    {
                        changed |= gesture.sweep(pos, &view, board);
                    }
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        ..
                    } if self.pointer_gesture.is_erasing() => {
                        let PointerGesture::Erasing(mut gesture) =
                            std::mem::replace(&mut self.pointer_gesture, PointerGesture::Idle)
                        else {
                            unreachable!();
                        };
                        gesture.sweep(pos, &view, board);
                        finished = Some(gesture.marks);
                        changed = true;
                    }
                    Event::PointerGone if self.pointer_gesture.is_erasing() => {
                        self.pointer_gesture = PointerGesture::Idle;
                        changed = true;
                    }
                    _ => {}
                }
            }
            changed
        });
        if let PointerGesture::Erasing(gesture) = &mut self.pointer_gesture {
            gesture.refresh_preview(view.radius, view.pixels_per_point);
        }
        let edited = match finished {
            Some(Erasure::Objects(hits)) if !hits.is_empty() => {
                self.edits
                    .delete_items(&mut self.document, hits.into_iter().collect());
                true
            }
            Some(Erasure::Parts { points, hits }) if !hits.is_empty() => {
                let items = board.items();
                let points: Vec<_> = points
                    .into_iter()
                    .map(|pos| camera.to_world(pos, response.rect))
                    .collect();
                let radius = camera.zoom.world_length(view.radius);
                let edits = hits
                    .into_iter()
                    .map(|(index, preview)| {
                        let item = &items[index];
                        let cuts = preview
                            .into_ranges()
                            .into_iter()
                            .map(|range| ErasePath::new(&points[range], item.anchor(), &radius))
                            .collect();
                        (index, item.erase_parts(cuts, painter))
                    })
                    .collect();
                self.edits.replace_with_parts(&mut self.document, edits)
            }
            _ => false,
        };
        if edited {
            self.selection.clear();
            self.storage.changed();
            self.pen_anchor = None;
        }
        if changed {
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, Rect, Vec2, pos2};

    use crate::{
        app::tool::Tool,
        board::{
            coordinates::{Coordinate, WorldPoint},
            items::{Drawing, DrawingPath, Item, NoteKind, TextNote},
        },
        document::{Document, storage::Storage},
    };

    #[test]
    fn a_local_gesture_cuts_all_overlapping_objects_in_one_undo_step() {
        let ctx = Context::default();
        let directory = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(directory.path().join("Test.notesgraph"), &document, false).unwrap();
        let mut app = NotesGraph::new(&ctx, storage, document);
        app.tool = Tool::Eraser;
        app.eraser_mode = EraserMode::Parts;
        let card = Item::Note(TextNote::new(
            WorldPoint::from_units(-45.0, -25.0),
            "Une note".into(),
            NoteKind::Text,
        ));
        let line = |y| {
            Item::Drawing(Drawing::new(
                DrawingPath::Freehand(vec![
                    WorldPoint::from_units(-95.0, y),
                    WorldPoint::from_units(95.0, y),
                ]),
                None,
            ))
            .with_group(Some(1))
        };
        let mut tiny = Drawing::new(DrawingPath::Freehand(vec![WorldPoint::ZERO]), None);
        tiny.set_width(Coordinate::from_float(0.1));
        app.edits.append_items(
            &mut app.document,
            vec![
                card,
                line(0.0),
                line(80.0),
                Item::Drawing(tiny).with_group(Some(1)),
            ],
        );
        let original = serde_json::to_value(app.document.active().items()).unwrap();

        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 400.0));
        let button = |at, pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let run = |app: &mut NotesGraph, events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..RawInput::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            app.show_canvas(ui, super::super::theme::Palette::new(true), false);
                        });
                },
            );
        };
        let start = pos2(250.0, 155.0);
        let end = pos2(250.0, 250.0);
        run(&mut app, vec![]);
        run(
            &mut app,
            vec![Event::PointerMoved(start), button(start, true)],
        );
        run(&mut app, vec![Event::PointerMoved(end)]);
        run(&mut app, vec![button(end, false)]);
        let items = app.document.active().items();
        assert_eq!(items.len(), 5);
        assert!(
            items[..2]
                .iter()
                .all(|item| matches!(item.content(), Item::Note(_)))
        );
        assert!(
            items[2..4]
                .iter()
                .all(|item| matches!(item.content(), Item::Drawing(_)))
        );
        assert!(items[..4].iter().all(|item| item.group_id().is_none()));
        let cut = serde_json::to_value(items).unwrap();
        assert_eq!(cut[4], original[2]);
        let saved = serde_json::to_vec(&app.document).unwrap();
        let reopened = Document::read(saved.as_slice()).unwrap();
        assert_eq!(
            serde_json::to_value(reopened.active().items()).unwrap(),
            cut
        );
        assert!(app.edits.undo(&mut app.document));
        assert_eq!(
            serde_json::to_value(app.document.active().items()).unwrap(),
            original
        );
        assert!(app.edits.redo(&mut app.document));
        assert_eq!(
            serde_json::to_value(app.document.active().items()).unwrap(),
            cut
        );

        app.tool = Tool::Select;
        let left = pos2(180.0, 200.0);
        let right = pos2(320.0, 200.0);
        let click = |app: &mut NotesGraph, point| {
            run(app, vec![Event::PointerMoved(point), button(point, true)]);
            run(app, vec![button(point, false)]);
        };
        click(&mut app, left);
        let left_index = app.selection.indices().next().unwrap();
        assert_eq!(app.selection.len(), 1);
        click(&mut app, right);
        let right_index = app.selection.indices().next().unwrap();
        assert_eq!(app.selection.len(), 1);
        assert_ne!(left_index, right_index);

        let moved_to = right + Vec2::new(0.0, 45.0);
        run(&mut app, vec![button(right, true)]);
        run(&mut app, vec![Event::PointerMoved(moved_to)]);
        run(&mut app, vec![button(moved_to, false)]);
        let moved = serde_json::to_value(app.document.active().items()).unwrap();
        assert_eq!(moved[left_index], cut[left_index]);
        assert_ne!(moved[right_index], cut[right_index]);
        assert!(app.edits.undo(&mut app.document));

        app.tool = Tool::Eraser;
        app.eraser_mode = EraserMode::Objects;
        let second_line = pos2(250.0, 280.0);
        click(&mut app, second_line);
        assert_eq!(app.document.active().items().len(), 4);
        assert!(app.edits.undo(&mut app.document));
        assert_eq!(
            serde_json::to_value(app.document.active().items()).unwrap(),
            cut
        );
    }
}
