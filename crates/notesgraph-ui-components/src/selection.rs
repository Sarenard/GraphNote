use std::collections::{BTreeSet, HashSet};

use eframe::egui::{
    Color32, CursorIcon, Key, Painter, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::{
    board::{
        camera::Camera,
        items::{Item, ItemGeometry, ItemPosition, ResizeFrame},
    },
    document::Board,
    theme::ACCENT,
};

use super::{
    resize::{self, ResizeDrag},
    selection_transform::{Handles, TransformDrag},
};

const DRAG_THRESHOLD: f32 = 3.0;

#[derive(Default)]
pub struct Selection {
    indices: BTreeSet<usize>,
    drag: Option<Drag>,
    mode: SelectionMode,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SelectionMode {
    #[default]
    Select,
    Transform,
}

enum Drag {
    Move {
        start: Pos2,
        last: Pos2,
        origins: Option<Vec<(usize, ItemPosition)>>,
    },
    Area {
        start: Pos2,
        end: Pos2,
        additive: bool,
        hit: Option<usize>,
    },
    Transform(TransformDrag),
    Resize(ResizeDrag),
}

pub enum SelectionEdit {
    Move(Vec<(usize, ItemPosition)>),
    Transform(Vec<(usize, Item)>),
    Resize(Vec<(usize, Item)>),
    Delete(Vec<usize>),
}

pub struct SelectionView<'a> {
    pub items: &'a [Item],
    pub geometry: &'a [(usize, ItemGeometry)],
    pub camera: &'a Camera,
    pub viewport: Rect,
}

impl SelectionView<'_> {
    fn outline(&self, index: usize) -> Rect {
        let geometry = self
            .geometry
            .binary_search_by_key(&index, |(item, _)| *item)
            .ok()
            .map(|position| &self.geometry[position].1);
        self.items[index].selection_bounds(geometry, self.camera, self.viewport)
    }
}

impl Selection {
    pub fn clear(&mut self) {
        self.indices.clear();
        self.drag = None;
        self.mode = SelectionMode::Select;
    }

    pub fn len(&self) -> usize {
        self.indices.len()
    }

    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.indices.iter().copied()
    }

    pub fn select(&mut self, indices: std::ops::Range<usize>) {
        self.indices = indices.collect();
        self.mode = SelectionMode::Select;
    }

    pub fn is_transform_mode(&self) -> bool {
        self.mode == SelectionMode::Transform
    }

    pub fn toggle_transform_mode(&mut self) {
        self.mode = match self.mode {
            SelectionMode::Select => SelectionMode::Transform,
            SelectionMode::Transform => SelectionMode::Select,
        };
    }

    pub fn contains(&self, index: usize) -> bool {
        self.indices.contains(&index)
    }

    pub fn select_hit(&mut self, items: &[Item], index: usize, additive: bool) {
        let remove = additive && self.indices.contains(&index);
        if !additive {
            self.indices.clear();
        }
        let mut select = |index| {
            if remove {
                self.indices.remove(&index);
            } else {
                self.indices.insert(index);
            }
        };
        if let Some(group) = items[index].group_id() {
            for (index, item) in items.iter().enumerate() {
                if item.group_id() == Some(group) {
                    select(index);
                }
            }
        } else {
            select(index);
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn is_moving(&self) -> bool {
        matches!(
            self.drag,
            Some(
                Drag::Move {
                    origins: Some(_),
                    ..
                } | Drag::Transform(TransformDrag {
                    originals: Some(_),
                    ..
                })
            )
        ) || matches!(&self.drag, Some(Drag::Resize(resize)) if !resize.originals.is_empty())
    }

    pub fn cancel_move(&mut self, board: &mut Board) {
        match self.drag.take() {
            Some(Drag::Move {
                origins: Some(mut origins),
                ..
            }) => board.swap_item_positions(&mut origins),
            Some(Drag::Transform(TransformDrag {
                originals: Some(mut originals),
                ..
            })) => board.swap_items(&mut originals),
            Some(Drag::Resize(mut resize)) => board.swap_items(&mut resize.originals),
            _ => {}
        }
    }

    pub fn edit(
        &mut self,
        ui: &Ui,
        camera: &Camera,
        viewport: Rect,
        board: &mut Board,
    ) -> Option<SelectionEdit> {
        let _timing = notesgraph_profiling::time_scope!("process selection input");
        ui.input(|input| {
            if input.key_pressed(Key::Escape) {
                let resizing = matches!(self.drag, Some(Drag::Resize(_)));
                self.cancel_move(board);
                if self.is_transform_mode() {
                    self.mode = SelectionMode::Select;
                } else if !resizing {
                    self.clear();
                }
                return None;
            }
            if !input.focused {
                self.cancel_move(board);
                return None;
            }

            if let Some(Drag::Transform(drag)) = &mut self.drag {
                if let Some(pointer) = input.pointer.interact_pos() {
                    drag.update(
                        pointer,
                        input.modifiers.shift,
                        camera,
                        viewport,
                        board,
                        self.indices.iter().copied(),
                    );
                }
                if !input.pointer.button_down(PointerButton::Primary)
                    && let Some(Drag::Transform(drag)) = self.drag.take()
                {
                    return drag.originals.map(SelectionEdit::Transform);
                }
                return None;
            }

            if let Some(Drag::Resize(resize)) = &mut self.drag {
                if let Some(pointer) = input.pointer.interact_pos() {
                    resize.update(board, pointer);
                }
                if !input.pointer.button_down(PointerButton::Primary)
                    && let Some(Drag::Resize(resize)) = self.drag.take()
                    && !resize.originals.is_empty()
                {
                    return Some(SelectionEdit::Resize(resize.originals));
                }
                return None;
            }

            if let Some(Drag::Move {
                start,
                last,
                origins,
            }) = &mut self.drag
            {
                if let Some(position) = input.pointer.interact_pos()
                    && position != *last
                    && (origins.is_some() || start.distance(position) >= DRAG_THRESHOLD)
                {
                    let origins = origins.get_or_insert_with(|| {
                        self.indices
                            .iter()
                            .map(|&index| (index, board.items()[index].position()))
                            .collect()
                    });
                    let delta = camera.zoom.world_delta(position - *start);
                    board.move_items(origins, &delta);
                    *last = position;
                }
                if !input.pointer.button_down(PointerButton::Primary)
                    && let Some(Drag::Move {
                        start,
                        last,
                        origins: Some(origins),
                    }) = self.drag.take()
                    && last != start
                {
                    return Some(SelectionEdit::Move(origins));
                }
                return None;
            }

            if self.drag.is_none()
                && !self.indices.is_empty()
                && (input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace))
            {
                self.mode = SelectionMode::Select;
                return Some(SelectionEdit::Delete(
                    std::mem::take(&mut self.indices).into_iter().collect(),
                ));
            }
            None
        })
    }

    pub fn update(
        &mut self,
        ui: &Ui,
        response: &Response,
        board: &mut Board,
        geometry: &[(usize, ItemGeometry)],
        camera: &Camera,
    ) {
        let pixels_per_point = ui.pixels_per_point();
        let viewport = response.rect;
        ui.input(|input| {
            if !input.focused || input.key_pressed(Key::Escape) {
                return;
            }
            let pointer = &input.pointer;
            if self.drag.is_none()
                && response.contains_pointer()
                && pointer.primary_pressed()
                && let Some(position) = pointer.press_origin().or_else(|| pointer.interact_pos())
                && response.rect.contains(position)
            {
                let hit = pick_item(
                    board,
                    geometry,
                    camera,
                    viewport,
                    position,
                    pixels_per_point,
                );
                let view = SelectionView {
                    items: board.items(),
                    geometry,
                    camera,
                    viewport,
                };
                self.begin(
                    position,
                    input.modifiers.shift,
                    &view,
                    pixels_per_point,
                    hit,
                );
            }

            if let Some(Drag::Area { end, .. }) = &mut self.drag
                && let Some(position) = pointer.interact_pos()
            {
                *end = position;
            }

            if !pointer.button_down(PointerButton::Primary)
                && matches!(self.drag, Some(Drag::Area { .. }))
                && let Some(Drag::Area {
                    start,
                    end,
                    additive,
                    hit,
                }) = self.drag.take()
            {
                if !additive {
                    self.indices.clear();
                }
                if start.distance(end) >= DRAG_THRESHOLD {
                    let area = Rect::from_two_pos(start, end).intersect(viewport);
                    self.indices
                        .extend(contained_items(board, geometry, camera, viewport, area));
                } else if let Some(index) = hit {
                    self.select_hit(board.items(), index, additive);
                }
                if self.indices.is_empty() {
                    self.mode = SelectionMode::Select;
                }
            }
        });

        if let Some(Drag::Resize(resize)) = &self.drag {
            ui.ctx().set_cursor_icon(resize.cursor());
        } else if matches!(self.drag, Some(Drag::Move { .. } | Drag::Transform(_))) {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if let Some(position) = response.hover_pos() {
            let view = SelectionView {
                items: board.items(),
                geometry,
                camera,
                viewport,
            };
            if self.is_transform_mode()
                && let Some(handle) = Handles::new(self.bounds(&view), viewport)
                    .and_then(|handles| handles.hit(position))
            {
                ui.ctx().set_cursor_icon(handle.cursor());
            } else if let Some((_, frame)) = self.resize_frame(&view)
                && let Some(handle) = resize::hit(&frame, position)
            {
                ui.ctx().set_cursor_icon(handle.cursor(frame.angle));
            }
        }
    }

    fn begin(
        &mut self,
        position: Pos2,
        additive: bool,
        view: &SelectionView<'_>,
        pixels_per_point: f32,
        hit: Option<usize>,
    ) {
        if self.is_transform_mode()
            && let Some(handles) = Handles::new(self.bounds(view), view.viewport)
            && let Some(handle) = handles.hit(position)
        {
            self.drag = Some(Drag::Transform(TransformDrag::new(
                handles, handle, position,
            )));
            return;
        }
        if let Some((index, frame)) = self.resize_frame(view)
            && let Some(handle) = resize::hit(&frame, position)
        {
            self.drag = Some(Drag::Resize(ResizeDrag::new(
                index, frame, handle, position,
            )));
            return;
        }
        if !additive
            && (hit.is_some_and(|index| self.indices.contains(&index))
                || (hit.is_none()
                    && self.indices.len() > 1
                    && selection_frame(self.bounds(view), 7.0, pixels_per_point)
                        .contains(position)))
        {
            self.drag = Some(Drag::Move {
                start: position,
                last: position,
                origins: None,
            });
        } else {
            self.drag = Some(Drag::Area {
                start: position,
                end: position,
                additive,
                hit,
            });
        }
    }

    pub fn bounds(&self, view: &SelectionView<'_>) -> Rect {
        self.indices.iter().fold(Rect::NOTHING, |bounds, &index| {
            bounds.union(view.outline(index))
        })
    }

    fn resize_frame(&self, view: &SelectionView<'_>) -> Option<(usize, ResizeFrame)> {
        if self.is_transform_mode() || self.indices.len() != 1 {
            return None;
        }
        let index = self.indices().next()?;
        Some((
            index,
            view.items[index].resize_frame(view.camera, view.viewport)?,
        ))
    }

    pub fn paint(&self, painter: &Painter, view: &SelectionView<'_>) {
        let _timing = notesgraph_profiling::time_scope!("paint selection handles");
        let pixels_per_point = painter.pixels_per_point();
        let pixel = pixels_per_point.recip();
        let stroke = Stroke::new(pixel, ACCENT);
        let clip = view.viewport.expand(8.0 * pixel);
        if let Some(Drag::Transform(drag)) = &self.drag {
            drag.handles.paint(painter, drag.delta);
        } else if self.is_transform_mode() {
            if let Some(handles) = Handles::new(self.bounds(view), view.viewport) {
                handles.paint(painter, (0.0, 1.0));
            }
        } else {
            self.paint_outlines(painter, view, pixel, stroke, clip);
            if let Some((_, frame)) = self.resize_frame(view) {
                resize::paint(painter, &frame);
            }
        }
        if let Some(Drag::Area { start, end, .. }) = self.drag
            && start.distance(end) >= DRAG_THRESHOLD
        {
            painter.rect(
                Rect::from_two_pos(start, end),
                2.0,
                Color32::from_rgba_unmultiplied(79, 156, 133, 34),
                stroke,
                StrokeKind::Inside,
            );
        }
    }

    fn paint_outlines(
        &self,
        painter: &Painter,
        view: &SelectionView<'_>,
        pixel: f32,
        stroke: Stroke,
        clip: Rect,
    ) {
        let pixels_per_point = painter.pixels_per_point();
        for &index in &self.indices {
            let frame = selection_frame(view.outline(index), 3.0, pixels_per_point);
            if frame.intersects(view.viewport) {
                painter.rect_stroke(
                    frame.intersect(clip),
                    4.0 * pixel,
                    stroke,
                    StrokeKind::Outside,
                );
            }
        }
        if self.indices.len() > 1 {
            let frame = selection_frame(self.bounds(view), 7.0, pixels_per_point);
            if frame.intersects(view.viewport) {
                let outer = Stroke::new(pixel, ACCENT.gamma_multiply(0.55));
                painter.rect_stroke(
                    frame.intersect(clip),
                    4.0 * pixel,
                    outer,
                    StrokeKind::Outside,
                );
            }
        }
    }
}

fn contained_items(
    board: &mut Board,
    geometry: &[(usize, ItemGeometry)],
    camera: &Camera,
    viewport: Rect,
    area: Rect,
) -> Vec<usize> {
    let candidates = board.items_overlapping(area, camera, viewport);
    let projector = camera.projector(viewport);
    let mut contained: Vec<_> = candidates
        .into_iter()
        .filter(|&index| {
            let item = &board.items()[index];
            let bounds = if let Ok(painted) = geometry.binary_search_by_key(&index, |entry| entry.0)
            {
                item.selection_bounds(Some(&geometry[painted].1), camera, viewport)
            } else if let Some(world) = item.visibility_bounds() {
                Rect::from_min_max(projector.project(&world.min), projector.project(&world.max))
            } else {
                return false;
            };
            area.contains_rect(bounds)
        })
        .collect();
    let items = board.items();
    let groups: HashSet<_> = contained
        .iter()
        .filter_map(|&index| items[index].group_id())
        .collect();
    if !groups.is_empty() {
        let incomplete: HashSet<_> = items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                item.group_id()
                    .filter(|id| groups.contains(id) && contained.binary_search(&index).is_err())
            })
            .collect();
        contained.retain(|&index| {
            items[index]
                .group_id()
                .is_none_or(|id| !incomplete.contains(&id))
        });
    }
    contained
}

pub fn pick_item(
    board: &mut Board,
    geometry: &[(usize, ItemGeometry)],
    camera: &Camera,
    viewport: Rect,
    position: Pos2,
    pixels_per_point: f32,
) -> Option<usize> {
    let painted = hit_test(geometry, position);
    if painted.is_some_and(|index| !matches!(board.items()[index].content(), Item::Fill(_))) {
        return painted;
    }
    let pixel = pixels_per_point.recip();
    let area = Rect::from_center_size(position, Vec2::splat(6.0 * pixel));
    unrendered_items(board, geometry, camera, viewport, area, pixel)
        .min_by(|(_, a), (_, b)| {
            a.center()
                .distance_sq(position)
                .total_cmp(&b.center().distance_sq(position))
        })
        .map(|(index, _)| index)
        .or(painted)
}

fn unrendered_items<'a>(
    board: &'a mut Board,
    geometry: &'a [(usize, ItemGeometry)],
    camera: &'a Camera,
    viewport: Rect,
    area: Rect,
    pixel: f32,
) -> impl DoubleEndedIterator<Item = (usize, Rect)> + 'a {
    let candidates = board.items_overlapping(area, camera, viewport);
    let projector = camera.projector(viewport);
    candidates.into_iter().rev().filter_map(move |index| {
        if geometry
            .binary_search_by_key(&index, |(item, _)| *item)
            .is_ok()
        {
            return None;
        }
        let world = board.items()[index].visibility_bounds()?;
        let bounds =
            Rect::from_min_max(projector.project(&world.min), projector.project(&world.max));
        (bounds.size().max_elem() <= pixel && bounds.intersects(area)).then_some((index, bounds))
    })
}

fn selection_frame(bounds: Rect, padding: f32, pixels_per_point: f32) -> Rect {
    if bounds.is_negative() {
        return Rect::NOTHING;
    }
    let extent = bounds.size() * (pixels_per_point * 0.5) + Vec2::splat(padding);
    let extent = extent.ceil().max(Vec2::splat(5.0));
    let center = (bounds.center().to_vec2() * pixels_per_point).round();
    Rect::from_center_size(
        (center / pixels_per_point).to_pos2(),
        extent * (2.0 / pixels_per_point),
    )
}

pub fn hit_test(geometry: &[(usize, ItemGeometry)], position: Pos2) -> Option<usize> {
    let mut region = None;
    for (index, item) in geometry.iter().rev() {
        if item.contains(position) {
            if !item.is_region() {
                return Some(*index);
            }
            region.get_or_insert(*index);
        }
    }
    region
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, LayerId, RawInput, pos2};

    use crate::{
        board::{
            coordinates::WorldPoint,
            items::{Drawing, DrawingPath, ImageBlock, RasterImage},
        },
        document::{Document, PaintMode, history::EditHistory},
        theme::Palette,
    };

    #[test]
    fn selection_finds_subpixel_strokes_without_painting_them() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let camera = Camera::default();
        let mut document = Document::default();
        let mut edits = EditHistory::default();
        for x in [0.0, 40.0] {
            let mut drawing = Drawing::new(
                DrawingPath::Freehand(vec![WorldPoint::from_units(x, 0.0)]),
                None,
            );
            drawing.set_width(camera.zoom.world_length(0.1));
            edits.put_item(&mut document, None, Item::Drawing(drawing));
        }
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let board = document.active_mut();
            let geometry = board.paint_items(
                &painter,
                &camera,
                viewport,
                Palette::new(false),
                PaintMode::Batched,
                None,
            );
            assert!(geometry.is_empty());
            let area = Rect::from_center_size(viewport.center(), Vec2::splat(10.0));
            let selected: Vec<_> = unrendered_items(board, &geometry, &camera, viewport, area, 1.0)
                .map(|(index, _)| index)
                .collect();
            assert_eq!(selected, [0]);
            assert_eq!(
                contained_items(board, &geometry, &camera, viewport, area),
                [0]
            );
        });
    }

    #[test]
    fn marquee_on_an_unselected_image_selects_only_the_enclosed_stroke() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(200.0));
        let camera = Camera::default();
        let mut document = Document::default();
        let mut edits = EditHistory::default();
        edits.append_items(
            &mut document,
            vec![
                Item::Image(ImageBlock::new(
                    WorldPoint::from_units(-80.0, -80.0),
                    camera.zoom,
                    Vec2::splat(160.0),
                    RasterImage::from_rgba(1, 1, &[255; 4]).unwrap(),
                )),
                Item::Drawing(Drawing::new(
                    DrawingPath::Freehand(vec![WorldPoint::ZERO]),
                    None,
                )),
                Item::Drawing(Drawing::new(
                    DrawingPath::Freehand(vec![
                        WorldPoint::ZERO,
                        WorldPoint::from_units(150.0, 0.0),
                    ]),
                    None,
                )),
            ],
        );
        let ctx = Context::default();
        let start = pos2(85.0, 85.0);
        let end = pos2(115.0, 115.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut selection = Selection::default();
        for events in [
            vec![],
            vec![egui::Event::PointerMoved(start), button(start, true)],
            vec![egui::Event::PointerMoved(end), button(end, false)],
        ] {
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
                            let (response, painter) = ui.allocate_painter(
                                ui.available_size(),
                                egui::Sense::click_and_drag(),
                            );
                            let board = document.active_mut();
                            let geometry = board.paint_items(
                                &painter,
                                &camera,
                                viewport,
                                Palette::new(false),
                                PaintMode::Batched,
                                None,
                            );
                            selection.edit(ui, &camera, viewport, board);
                            selection.update(ui, &response, board, &geometry, &camera);
                        });
                },
            );
        }
        assert_eq!(selection.indices().collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn outlines_keep_a_physical_minimum_for_tiny_objects() {
        let bounds = Rect::from_min_size(pos2(10.03, 20.02), Vec2::splat(0.01));
        let frame = selection_frame(bounds, 3.0, 2.0);
        let shifted = bounds.translate(Vec2::splat(0.10));
        assert_eq!(frame, selection_frame(shifted, 3.0, 2.0));
        assert_eq!(frame.size() * 2.0, Vec2::splat(10.0));
    }

    #[test]
    fn selection_uses_the_whole_drawing_when_the_painted_path_is_clipped() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let camera = Camera::default();
        let mut item = Item::Drawing(Drawing::new(
            DrawingPath::Freehand(vec![
                WorldPoint::from_units(-100_000.0, 0.0),
                WorldPoint::from_units(20.0, 0.0),
            ]),
            None,
        ));
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let shape = item.paint(&painter, &camera, viewport, Palette::new(true));
            let bounds = item.selection_bounds(Some(&shape), &camera, viewport);
            assert!(shape.bounds.left() > -20.0);
            assert!(bounds.left() < -99_000.0);

            let original = item.position();
            item.move_from(&original, &WorldPoint::from_units(15.0, 8.0));
            let shape = item.paint(&painter, &camera, viewport, Palette::new(true));
            let moved = item.selection_bounds(Some(&shape), &camera, viewport);
            let expected = bounds.translate(Vec2::new(15.0, 8.0));
            assert!(moved.min.distance(expected.min) < 0.02);
            assert!(moved.max.distance(expected.max) < 0.02);
        });
    }
}
