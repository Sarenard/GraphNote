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

const EMPTY: u8 = 0;
const WALL: u8 = 1;
const FILLED: u8 = 2;
const UNDER_INK: u8 = 3;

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
        let density =
            (4.0 * ui.ctx().pixels_per_point()).min(4096.0 / response.rect.size().max_elem());
        let rings = fill_visible_region(geometry, response.rect, position, density);
        self.bucket_notice = match rings {
            Ok(rings) => {
                let fill = FilledRegion::new(
                    camera.to_world(response.rect.min, response.rect),
                    camera.zoom,
                    rings,
                    self.ink_color().unwrap_or(palette.ink),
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
    let mut filled = flood(&mut cells, width, height, start)?;
    for _ in 0..(density * 0.6).round().clamp(1.0, 3.0) as usize {
        filled = extend_under_ink(&mut cells, width, height, filled);
    }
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
    if cells[y * width + x] != EMPTY {
        return Err(FillError::OnEdge);
    }
    let first = mark_span(cells, width, x, y)?;
    let (mut left, mut right, mut top, mut bottom) = (first.left, first.right, y, y);
    // Visit each horizontal span once, while preserving four-way connectivity.
    let mut pending = vec![first];
    while let Some(span) = pending.pop() {
        if span.y == 0 || span.y + 1 == height {
            return Err(FillError::Open);
        }
        left = left.min(span.left);
        right = right.max(span.right);
        top = top.min(span.y);
        bottom = bottom.max(span.y);
        for y in [span.y - 1, span.y + 1] {
            let mut x = span.left;
            while x <= span.right {
                if cells[y * width + x] == EMPTY {
                    let neighbor = mark_span(cells, width, x, y)?;
                    x = neighbor.right + 1;
                    pending.push(neighbor);
                } else {
                    x += 1;
                }
            }
        }
    }
    Ok([left, top, right, bottom])
}

struct Span {
    left: usize,
    right: usize,
    y: usize,
}

fn mark_span(cells: &mut [u8], width: usize, x: usize, y: usize) -> Result<Span, FillError> {
    let row = &mut cells[y * width..][..width];
    let left = row[..x]
        .iter()
        .rposition(|&cell| cell != EMPTY)
        .ok_or(FillError::Open)?
        + 1;
    let right = x + row[x + 1..]
        .iter()
        .position(|&cell| cell != EMPTY)
        .ok_or(FillError::Open)?;
    row[left..=right].fill(FILLED);
    Ok(Span { left, right, y })
}

fn extend_under_ink(
    cells: &mut [u8],
    width: usize,
    height: usize,
    [left, top, right, bottom]: [usize; 4],
) -> [usize; 4] {
    let mut grown = [left, top, right, bottom];
    let rows = top.saturating_sub(1).max(1)..=(bottom + 1).min(height - 2);
    let columns = left.saturating_sub(1).max(1)..=(right + 1).min(width - 2);
    let mut added = Vec::new();
    for y in rows {
        for x in columns.clone() {
            let cell = y * width + x;
            if cells[cell] != WALL {
                continue;
            }
            // Cover the antialiased edge from below, leaving solid ink between the
            // fill and exterior pixels. Keep the original flood's topology.
            if [cell - 1, cell + 1, cell - width, cell + width]
                .into_iter()
                .any(|neighbor| cells[neighbor] == FILLED)
                && [cell - width, cell, cell + width]
                    .into_iter()
                    .all(|row| cells[row - 1..=row + 1].iter().all(|&state| state != EMPTY))
            {
                cells[cell] = UNDER_INK;
                added.push(cell);
                grown[0] = grown[0].min(x);
                grown[1] = grown[1].min(y);
                grown[2] = grown[2].max(x);
                grown[3] = grown[3].max(y);
            }
        }
    }
    for cell in added {
        cells[cell] = FILLED;
    }
    grown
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
            if cells[cell] != FILLED {
                continue;
            }
            let corner = (y - top) * columns + x - left;
            if cells[cell - width] != FILLED {
                edges[corner] |= 1;
            }
            if cells[cell + 1] != FILLED {
                edges[corner + 1] |= 2;
            }
            if cells[cell + width] != FILLED {
                edges[corner + columns + 1] |= 4;
            }
            if cells[cell - 1] != FILLED {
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
    fn fill_reaches_under_diagonal_ink_without_crossing_the_outer_edge() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0));
        let path = vec![
            pos2(50.0, 10.0),
            pos2(90.0, 50.0),
            pos2(50.0, 90.0),
            pos2(10.0, 50.0),
            pos2(50.0, 10.0),
        ];
        let ctx = Context::default();
        let camera = Camera::default();
        let _ = ctx.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let shape = |points: &[Pos2]| {
                let mut drawing = Drawing::new(
                    DrawingPath::Freehand(
                        points
                            .iter()
                            .map(|&point| camera.to_world(point, viewport))
                            .collect(),
                    ),
                    None,
                );
                drawing.set_width(camera.zoom.world_length(4.0));
                drawing.paint(&painter, &camera, viewport, Color32::BLACK)
            };
            let rings = fill_visible_region(&[(0, shape(&path))], viewport, viewport.center(), 4.0)
                .unwrap();
            let [ring] = rings.as_slice() else {
                panic!("le losange doit former un seul contour");
            };
            let diagonal = ring
                .iter()
                .filter_map(|point| {
                    ((75.0..84.0).contains(&point.x) && point.y < 45.0)
                        .then_some(point.y - (point.x - 40.0))
                })
                .collect::<Vec<_>>();
            assert!(!diagonal.is_empty());
            assert!(diagonal.iter().all(|&inset| (0.0..2.7).contains(&inset)));

            assert_eq!(
                fill_visible_region(&[(0, shape(&path[..4]))], viewport, viewport.center(), 4.0),
                Err(FillError::Open)
            );
        });
    }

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
                crate::document::PaintMode::Batched,
                None,
            );
            assert!(geometry[0].1.contains(pos2(20.0, 20.0)));
            assert!(!geometry[0].1.contains(pos2(50.0, 50.0)));
            assert!(!geometry[0].1.contains(pos2(3.0, 3.0)));
        });
    }
}
