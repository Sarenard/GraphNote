use std::{f64::consts::TAU, sync::Arc};

use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::{simplify::SimplifyShape, single::SingleFloatOverlay},
    mesh::float::{
        stroke::offset::StrokeOffset,
        style::{LineCap, LineJoin, StrokeStyle},
    },
};
use num_traits::ToPrimitive;
use serde::{Deserialize, Serialize};

use crate::board::{
    camera::Camera,
    coordinates::{Coordinate, WorldBounds, WorldPoint},
    vector_clip::{clip_half_plane, linear_crossing, rational_crossing},
};

use super::{Item, cutout::ErasePath, transform::TransformedItem};

type Contour = Vec<[f64; 2]>;

// Keep the contours relative to the original item's anchor, like the eraser paths.
#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Fragment {
    rings: Arc<[Vec<WorldPoint>]>,
    #[serde(skip)]
    bounds: std::sync::OnceLock<Option<WorldBounds>>,
}

impl PartialEq for Fragment {
    fn eq(&self, other: &Self) -> bool {
        self.rings == other.rings
    }
}

impl Fragment {
    fn new(rings: Vec<Vec<WorldPoint>>) -> Self {
        Self {
            rings: rings.into(),
            bounds: Default::default(),
        }
    }

    pub(super) fn is_valid(&self) -> bool {
        !self.rings.is_empty() && self.rings.iter().all(|ring| ring.len() >= 3)
    }

    fn local_bounds(&self) -> Option<&WorldBounds> {
        self.bounds
            .get_or_init(|| WorldBounds::from_points(self.rings.iter().flatten()))
            .as_ref()
    }

    pub(super) fn world_bounds(&self, anchor: &WorldPoint) -> Option<WorldBounds> {
        let local = self.local_bounds()?;
        Some(WorldBounds {
            min: anchor.offset(&local.min),
            max: anchor.offset(&local.max),
        })
    }

    pub(super) fn transformed(&self, linear: &super::transform::Linear) -> Self {
        Self::new(
            self.rings
                .iter()
                .map(|ring| ring.iter().map(|point| linear.apply(point)).collect())
                .collect(),
        )
    }

    pub(super) fn project(&self, camera: &Camera, viewport: Rect) -> Vec<Vec<Pos2>> {
        let clip = viewport.expand(1.0).translate(-viewport.center().to_vec2());
        let limits = [[clip.left(), clip.right()], [clip.top(), clip.bottom()]];
        let fast = self.local_bounds().is_some_and(|bounds| {
            bounds.corners().iter().all(|point| {
                let delta = point.difference(&camera.center);
                camera.zoom.screen_length_f64(&delta.x).abs() <= 1e6
                    && camera.zoom.screen_length_f64(&delta.y).abs() <= 1e6
            })
        });
        self.rings
            .iter()
            .filter_map(|ring| {
                let deltas = ring.iter().map(|point| point.difference(&camera.center));
                let points = if fast {
                    let points = deltas
                        .map(|delta| {
                            [delta.x, delta.y].map(|axis| camera.zoom.screen_length_f64(&axis))
                        })
                        .collect();
                    clip_ring(points, limits.map(|limits| limits.map(f64::from)))
                } else {
                    let mut points = deltas
                        .map(|delta| {
                            [delta.x, delta.y]
                                .map(|axis| camera.zoom.exact_screen_length(&axis).rational())
                        })
                        .collect();
                    for (axis, [min, max]) in limits.into_iter().enumerate() {
                        let edge = |value| Coordinate::from_float(f64::from(value)).rational();
                        points = clip_half_plane(points, axis, edge(min), true, rational_crossing);
                        points = clip_half_plane(points, axis, edge(max), false, rational_crossing);
                    }
                    points
                        .into_iter()
                        .map(|point| point.map(|axis| axis.to_f64().unwrap()))
                        .collect()
                };
                (points.len() >= 3).then(|| {
                    points
                        .into_iter()
                        .map(|[x, y]| viewport.center() + egui::vec2(x as f32, y as f32))
                        .collect()
                })
            })
            .collect()
    }

    pub(super) fn mask(rings: &[Vec<Pos2>]) -> Shape {
        let mut mesh = Mesh::default();
        for ring in rings {
            let start = mesh.vertices.len() as u32;
            for &point in ring {
                mesh.colored_vertex(point, Color32::WHITE);
            }
            // The stencil toggles for each triangle. Their parity fills
            // concave contours and holes, including contours clipped by the view.
            for i in 1..ring.len() as u32 - 1 {
                mesh.add_triangle(start, start + i, start + i + 1);
            }
        }
        Shape::mesh(mesh)
    }
}

struct Footprint {
    rings: Vec<Vec<WorldPoint>>,
    radius: Option<Coordinate>,
}

impl Footprint {
    fn of(item: &Item, painter: &Painter) -> Self {
        let card = |bounds: WorldBounds| Self {
            rings: vec![bounds.corners().into()],
            radius: None,
        };
        match item {
            Item::Drawing(drawing) => drawing.with_paths(&Camera::default(), |paths| Self {
                rings: paths.iter().map(|path| path.to_vec()).collect(),
                radius: Some(drawing.world_width().clone().shift(-1)),
            }),
            Item::Image(image) => Self {
                rings: vec![image.corners().into()],
                radius: None,
            },
            Item::Fill(fill) => Self {
                rings: fill.world_rings().collect(),
                radius: None,
            },
            Item::Note(note) => card(note.erasure_bounds()),
            Item::Link(link) => card(link.erasure_bounds(painter)),
            Item::Transformed(transformed) => Self::transformed(transformed, painter),
            Item::Grouped { .. } | Item::Erased(_) => {
                unreachable!("empreinte de l’objet d’origine")
            }
        }
    }

    fn transformed(item: &TransformedItem, painter: &Painter) -> Self {
        let mut footprint = Self::of(&item.item, painter);
        for point in footprint.rings.iter_mut().flatten() {
            *point = item.to_world(point);
        }
        if let Some(radius) = &mut footprint.radius {
            *radius = &*radius * &Coordinate::from_float(item.placement.scale);
        }
        footprint
    }
}

pub(super) struct Remainder {
    pub(super) parts: Vec<Fragment>,
    pub(super) unresolved_cuts: Vec<ErasePath>,
}

pub(super) fn remaining(
    item: &Item,
    fragment: Option<&Fragment>,
    cuts: &[ErasePath],
    painter: &Painter,
) -> Option<Remainder> {
    let anchor = item.anchor();
    let footprint = fragment.map_or_else(
        || Footprint::of(item, painter),
        |fragment| Footprint {
            rings: fragment
                .rings
                .iter()
                .map(|ring| ring.iter().map(|point| anchor.offset(point)).collect())
                .collect(),
            radius: None,
        },
    );
    let mut bounds = WorldBounds::from_points(footprint.rings.iter().flatten())?;
    if let Some(radius) = &footprint.radius {
        bounds.expand(radius);
    }
    let extent = bounds.extent();
    if !extent.positive() {
        return None;
    }
    let exponent = -extent.magnitude_exponent();
    let normalize = |point: &WorldPoint, origin: &WorldPoint| {
        let offset = point.difference(origin);
        [offset.x.scaled(exponent), offset.y.scaled(exponent)]
    };
    let local_origin = bounds.min.difference(anchor);
    let extent = normalize(&bounds.max, &bounds.min);
    let limits = extent.map(|side| [-0.01, side + 0.01]);
    let mut erasures = Vec::new();
    let mut unresolved_cuts = Vec::new();
    for cut in cuts {
        let Some(local) = cut.local_bounds() else {
            continue;
        };
        let absolute = WorldBounds {
            min: anchor.offset(&local.min),
            max: anchor.offset(&local.max),
        };
        if !bounds.intersects(&absolute) {
            continue;
        }
        if cut.covers(&bounds, anchor) {
            return Some(Remainder {
                parts: Vec::new(),
                unresolved_cuts: Vec::new(),
            });
        }
        let radius = cut.radius.scaled(exponent);
        let points: Contour = cut
            .points
            .iter()
            .map(|point| normalize(point, &local_origin))
            .collect();
        let Some(outlines) = rounded_stroke(points, radius) else {
            // Keep the high-precision mask for cuts that the polygon
            // operation cannot resolve at the scale of this object.
            unresolved_cuts.push(cut.clone());
            continue;
        };
        erasures.extend(outlines.into_iter().filter_map(|ring| {
            let ring = clip_ring(ring, limits);
            (ring.len() >= 3).then_some(ring)
        }));
    }
    if erasures.is_empty() {
        return None;
    }

    let mut subject = Vec::new();
    for ring in footprint.rings {
        let ring: Contour = ring
            .iter()
            .map(|point| normalize(point, &bounds.min))
            .collect();
        if let Some(radius) = &footprint.radius {
            subject.extend(rounded_stroke(ring, radius.scaled(exponent))?);
        } else {
            subject.push(ring);
        }
    }
    let fill_rule = if footprint.radius.is_some() {
        FillRule::NonZero
    } else {
        FillRule::EvenOdd
    };
    let subject = subject.simplify_shape_as::<i64>(fill_rule);
    if subject.is_empty() {
        return None;
    }
    let shapes = subject.overlay_as::<i64>(&erasures, OverlayRule::Difference, FillRule::NonZero);
    Some(Remainder {
        unresolved_cuts,
        parts: shapes
            .into_iter()
            .map(|rings| {
                Fragment::new(
                    rings
                        .into_iter()
                        .map(|ring| {
                            ring.into_iter()
                                .map(|[x, y]| {
                                    local_origin.offset(&WorldPoint {
                                        x: Coordinate::from_float(x).shift(-exponent),
                                        y: Coordinate::from_float(y).shift(-exponent),
                                    })
                                })
                                .collect()
                        })
                        .collect(),
                )
            })
            .collect(),
    })
}

fn rounded_stroke(mut path: Contour, radius: f64) -> Option<Vec<Contour>> {
    let largest = path
        .iter()
        .flatten()
        .map(|axis| axis.abs())
        .fold(radius, f64::max);
    if !radius.is_finite() || largest > 1e12 || radius < largest.max(1.0) * 1e-14 {
        return None;
    }
    path.dedup();
    if let [point] = path.as_slice() {
        let ring = (0..64)
            .map(|i| {
                let (sin, cos) = (TAU * f64::from(i) / 64.0).sin_cos();
                [point[0] + radius * cos, point[1] + radius * sin]
            })
            .collect();
        return Some(vec![ring]);
    }
    let step = TAU / 64.0;
    let style = StrokeStyle {
        width: 2.0 * radius,
        start_cap: LineCap::Round(step),
        end_cap: LineCap::Round(step),
        join: LineJoin::Round(step),
        ..Default::default()
    };
    Some(
        path.stroke_as::<i64>(style, false)
            .into_iter()
            .flatten()
            .collect(),
    )
}

fn clip_ring(mut points: Contour, limits: [[f64; 2]; 2]) -> Contour {
    for (axis, [min, max]) in limits.into_iter().enumerate() {
        points = clip_half_plane(points, axis, min, true, linear_crossing);
        points = clip_half_plane(points, axis, max, false, linear_crossing);
    }
    points
}

#[cfg(test)]
mod tests {
    use egui::{Context, LayerId, RawInput, vec2};

    use crate::board::items::{ImageBlock, RasterImage};

    use super::*;

    #[test]
    fn holes_keep_their_object_and_later_passages_can_split_it_again() {
        let context = Context::default();
        let _ = context.run(RawInput::default(), |ctx| {
            let viewport = Rect::from_center_size(Pos2::ZERO, vec2(200.0, 200.0));
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let image = Item::Image(ImageBlock::new(
                WorldPoint::ZERO,
                Default::default(),
                vec2(100.0, 60.0),
                RasterImage::from_rgba(1, 1, &[255; 4]).unwrap(),
            ));
            let cut = |points: &[[f64; 2]]| {
                ErasePath::new(
                    &points
                        .iter()
                        .map(|&[x, y]| WorldPoint::from_units(x, y))
                        .collect::<Vec<_>>(),
                    &WorldPoint::ZERO,
                    &Coordinate::from_float(6.0),
                )
            };

            let [with_hole] = image
                .erase_parts(vec![cut(&[[-20.0, 0.0]])], &painter)
                .try_into()
                .ok()
                .unwrap();
            let parts = with_hole.erase_parts(vec![cut(&[[0.0, -40.0], [0.0, 40.0]])], &painter);
            assert_eq!(parts.len(), 2);

            let mut left = parts
                .into_iter()
                .find(|item| item.visibility_bounds().unwrap().max.x < Coordinate::ZERO)
                .unwrap();
            let shape = left.paint(
                &painter,
                &Camera::default(),
                viewport,
                crate::app::theme::Palette::new(true),
            );
            assert!(shape.contains(Pos2::new(-40.0, 0.0)));
            assert!(!shape.contains(Pos2::new(-20.0, 0.0)));
            assert!(!shape.contains(Pos2::new(30.0, 0.0)));

            let microscopic_cut = ErasePath::new(
                &[WorldPoint::from_units(-30.0, -20.0)],
                left.anchor(),
                &Coordinate::from_float(1e-14),
            );
            let [left] = left
                .erase_parts(vec![microscopic_cut], &painter)
                .try_into()
                .ok()
                .unwrap();
            let top_bottom = left.erase_parts(vec![cut(&[[-60.0, 0.0], [10.0, 0.0]])], &painter);
            assert_eq!(top_bottom.len(), 2);
            let mut rotated = top_bottom[0]
                .transformed(&WorldPoint::ZERO, std::f64::consts::FRAC_PI_2, 1.0)
                .unwrap();
            let shape = rotated.paint(
                &painter,
                &Camera::default(),
                viewport,
                crate::app::theme::Palette::new(true),
            );
            let bounds = rotated.visibility_bounds().unwrap();
            assert!(shape.contains(Pos2::new(
                (bounds.min.x.scaled(0) + bounds.max.x.scaled(0)) as f32 * 0.5,
                -40.0
            )));
            assert!(!shape.contains(Pos2::new(0.0, -40.0)));
        });
    }
}
