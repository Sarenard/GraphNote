use std::collections::VecDeque;

use egui::{CursorIcon, Pos2, Rect, Response, Ui, pos2};
use resvg::tiny_skia::{Pixmap, Transform};

use crate::board::{
    camera::Camera,
    items::{FilledRegion, Item, ItemGeometry},
};

use super::{NotesGraph, theme::Palette};

#[derive(Debug, PartialEq, Eq)]
enum FillError {
    Open,
    OnEdge,
}

impl NotesGraph {
    pub(super) fn handle_bucket(
        &mut self,
        ui: &Ui,
        response: &Response,
        camera: &Camera,
        geometry: &[(usize, ItemGeometry)],
        palette: Palette,
    ) {
        response.clone().on_hover_cursor(CursorIcon::Crosshair);
        let Some(position) = response
            .interact_pointer_pos()
            .filter(|_| response.clicked())
        else {
            return;
        };
        let density = 2.0_f32.min(3072.0 / response.rect.size().max_elem());
        let rings = fill_visible_region(geometry, response.rect, position, density);
        self.bucket_notice = match rings {
            Ok(rings) => {
                let fill = FilledRegion::new(
                    camera.to_world(response.rect.min, response.rect),
                    camera.zoom,
                    rings,
                    self.ink.unwrap_or(palette.ink),
                );
                self.edits
                    .put_item(&mut self.document, None, Item::Fill(fill));
                self.storage.changed();
                None
            }
            Err(FillError::Open) => Some("Fermez le contour ou dézoomez pour le voir en entier."),
            Err(FillError::OnEdge) => Some("Cliquez à l’intérieur du contour."),
        };
        ui.ctx().request_repaint();
    }
}

fn fill_visible_region(
    geometry: &[(usize, ItemGeometry)],
    viewport: Rect,
    at: Pos2,
    density: f32,
) -> Result<Vec<Vec<Pos2>>, FillError> {
    let size = (viewport.size() * density).ceil();
    let width = size.x as usize;
    let height = size.y as usize;
    if width < 3 || height < 3 {
        return Err(FillError::Open);
    }
    let mut mask = Pixmap::new(width as u32, height as u32).ok_or(FillError::Open)?;
    let transform = Transform::from_scale(density, density)
        .post_translate(-viewport.min.x * density, -viewport.min.y * density);
    for (_, shape) in geometry {
        shape.paint_bucket_mask(&mut mask, transform);
    }
    let mut cells: Vec<u8> = mask
        .pixels()
        .iter()
        .map(|pixel| u8::from(pixel.alpha() != 0))
        .collect();
    drop(mask);
    let seed = (at - viewport.min) * density;
    let start = [
        (seed.x as usize).min(width - 1),
        (seed.y as usize).min(height - 1),
    ];
    let filled = flood(&mut cells, width, height, start)?;
    let mut rings = trace_edges(&cells, width, filled);
    for ring in &mut rings {
        for point in ring {
            *point = *point / density;
        }
    }
    Ok(rings)
}

fn flood(
    cells: &mut [u8],
    width: usize,
    height: usize,
    [x, y]: [usize; 2],
) -> Result<[usize; 4], FillError> {
    let start = y * width + x;
    if cells[start] != 0 {
        return Err(FillError::OnEdge);
    }
    let (mut left, mut top, mut right, mut bottom) = (x, y, x, y);
    let mut pending = VecDeque::from([start]);
    cells[start] = 2;
    while let Some(cell) = pending.pop_front() {
        let (x, y) = (cell % width, cell / width);
        if x == 0 || y == 0 || x + 1 == width || y + 1 == height {
            return Err(FillError::Open);
        }
        left = left.min(x);
        top = top.min(y);
        right = right.max(x);
        bottom = bottom.max(y);
        for next in [cell - 1, cell + 1, cell - width, cell + width] {
            if cells[next] == 0 {
                cells[next] = 2;
                pending.push_back(next);
            }
        }
    }
    Ok([left, top, right, bottom])
}

fn trace_edges(
    cells: &[u8],
    width: usize,
    [left, top, right, bottom]: [usize; 4],
) -> Vec<Vec<Pos2>> {
    let columns = right - left + 2;
    let rows = bottom - top + 2;
    let mut edges = vec![0_u8; columns * rows];
    // Each edge leaves the filled cell on its right, including around holes.
    for y in top..=bottom {
        for x in left..=right {
            let cell = y * width + x;
            if cells[cell] != 2 {
                continue;
            }
            let corner = (y - top) * columns + x - left;
            if cells[cell - width] != 2 {
                edges[corner] |= 1;
            }
            if cells[cell + 1] != 2 {
                edges[corner + 1] |= 2;
            }
            if cells[cell + width] != 2 {
                edges[corner + columns + 1] |= 4;
            }
            if cells[cell - 1] != 2 {
                edges[corner + columns] |= 8;
            }
        }
    }
    let point = |vertex: usize| {
        pos2(
            (left + vertex % columns) as f32,
            (top + vertex / columns) as f32,
        )
    };
    let mut rings = Vec::new();
    for start in 0..edges.len() {
        while edges[start] != 0 {
            let mut ring = vec![point(start)];
            let mut vertex = start;
            let mut direction = edges[start].trailing_zeros();
            loop {
                edges[vertex] &= !(1 << direction);
                vertex = match direction {
                    0 => vertex + 1,
                    1 => vertex + columns,
                    2 => vertex - 1,
                    _ => vertex - columns,
                };
                if vertex == start {
                    break;
                }
                let next = [(direction + 1) % 4, direction, (direction + 3) % 4]
                    .into_iter()
                    .find(|&next| edges[vertex] & (1 << next) != 0)
                    .expect("contour de remplissage fermé");
                if next != direction {
                    ring.push(point(vertex));
                }
                direction = next;
            }
            rings.push(simplify_ring(ring));
        }
    }
    rings
}

fn simplify_ring(mut ring: Vec<Pos2>) -> Vec<Pos2> {
    let first = ring[0];
    let last = ring.len() - 1;
    let split = (1..=last)
        .max_by(|&a, &b| {
            ring[a]
                .distance_sq(first)
                .total_cmp(&ring[b].distance_sq(first))
        })
        .expect("contour de plusieurs points");
    ring.push(first);
    let mut keep = vec![false; ring.len()];
    keep[0] = true;
    keep[split] = true;
    let mut pending = vec![(0, split), (split, last + 1)];
    while let Some((start, end)) = pending.pop() {
        let delta = ring[end] - ring[start];
        let length = delta.length_sq();
        let most_distant = (start + 1..end)
            .map(|index| {
                let offset = ring[index] - ring[start];
                let t = (offset.dot(delta) / length).clamp(0.0, 1.0);
                let error = (offset - t * delta).length_sq();
                (index, error)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((index, error)) = most_distant
            && error > 0.6 * 0.6
        {
            keep[index] = true;
            pending.extend([(start, index), (index, end)]);
        }
    }
    if keep.iter().filter(|&&vertex| vertex).count() >= 3 {
        ring.into_iter()
            .zip(keep)
            .filter_map(|(point, keep)| keep.then_some(point))
            .collect()
    } else {
        ring.pop();
        ring
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        board::items::{Drawing, DrawingPath},
        document::{Document, history::EditHistory},
    };
    use egui::{Color32, Context, LayerId, Painter, RawInput, Vec2};

    #[test]
    fn bucket_fills_a_closed_stroke_preserves_holes_and_saves_the_result() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let camera = Camera::default();
        let ctx = Context::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let square = |min, max| {
                let [a, b, c, d] = [
                    pos2(min, min),
                    pos2(max, min),
                    pos2(max, max),
                    pos2(min, max),
                ];
                let points = [a, b, c, d, a]
                    .into_iter()
                    .map(|pos| camera.to_world(pos, viewport))
                    .collect();
                Drawing::new(DrawingPath::Freehand(points), None)
            };
            let outline = square(10.0, 90.0);
            let hole = square(40.0, 60.0);
            let geometry = [
                (
                    0,
                    outline.paint(&painter, &camera, viewport, Color32::BLACK),
                ),
                (1, hole.paint(&painter, &camera, viewport, Color32::BLACK)),
            ];
            assert_eq!(
                fill_visible_region(&geometry, viewport, pos2(3.0, 3.0), 2.0),
                Err(FillError::Open)
            );
            let rings = fill_visible_region(&geometry, viewport, pos2(20.0, 20.0), 2.0).unwrap();
            assert_eq!(rings.len(), 2);
            let mut document = Document::default();
            let mut history = EditHistory::default();
            history.put_item(
                &mut document,
                None,
                Item::Fill(FilledRegion::new(
                    camera.to_world(viewport.min, viewport),
                    camera.zoom,
                    rings,
                    Color32::BLUE,
                )),
            );
            assert!(history.undo(&mut document));
            assert!(document.active().items().is_empty());
            assert!(history.redo(&mut document));
            let saved = serde_json::to_vec(&document).unwrap();
            let mut reopened = Document::read(saved.as_slice()).unwrap();
            let geometry = reopened.active_mut().paint_items(
                &painter,
                &camera,
                viewport,
                Palette::new(false),
                |_| false,
            );
            assert!(geometry[0].1.contains(pos2(20.0, 20.0)));
            assert!(!geometry[0].1.contains(pos2(50.0, 50.0)));
            assert!(!geometry[0].1.contains(pos2(3.0, 3.0)));
        });
    }
}
