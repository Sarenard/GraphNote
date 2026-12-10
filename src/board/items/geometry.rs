use std::sync::Arc;

use egui::{Color32, ColorImage, Mesh, Painter, Pos2, Rect, TextureOptions, Vec2};
use resvg::tiny_skia;

use super::{brush, cutout::CutOutline, stroke_mesh};

pub struct ItemGeometry {
    pub bounds: Rect,
    pub(super) shape: ShapeHit,
    pub(super) cutouts: Option<Arc<[CutOutline]>>,
}

pub(super) enum ShapeHit {
    Card,
    Path {
        runs: Vec<Vec<Pos2>>,
        width: f32,
    },
    Footprints(Vec<Vec<Pos2>>),
    Region {
        rings: Arc<[Vec<Pos2>]>,
        is_fill: bool,
    },
}

impl ItemGeometry {
    pub(crate) fn card(bounds: Rect) -> Self {
        Self {
            bounds,
            shape: ShapeHit::Card,
            cutouts: None,
        }
    }

    pub(super) fn append_brush_mesh(&self, mesh: &mut Mesh, ink: Color32, pixels_per_point: f32) {
        if self.bounds.size().max_elem() * pixels_per_point >= 1.0
            && let ShapeHit::Path { runs, width } = &self.shape
        {
            stroke_mesh::append(
                mesh,
                runs.iter().map(Vec::as_slice),
                *width,
                pixels_per_point,
                ink,
            );
        }
    }

    pub(super) fn rotated(self, rotate: impl Fn(Pos2) -> Pos2 + Copy) -> Self {
        let rotate_paths = |mut paths: Vec<Vec<Pos2>>| {
            for point in paths.iter_mut().flatten() {
                *point = rotate(*point);
            }
            paths
        };
        match self.shape {
            ShapeHit::Card if self.bounds.is_negative() => self,
            ShapeHit::Card => Self::footprints(vec![
                [
                    self.bounds.left_top(),
                    self.bounds.right_top(),
                    self.bounds.right_bottom(),
                    self.bounds.left_bottom(),
                ]
                .map(rotate)
                .to_vec(),
            ]),
            ShapeHit::Path { runs, width } => Self::path(rotate_paths(runs), width),
            ShapeHit::Footprints(polygons) => Self::footprints(rotate_paths(polygons)),
            ShapeHit::Region { rings, is_fill } => {
                let rings = rotate_paths(rings.to_vec());
                let bounds = rings.iter().fold(Rect::NOTHING, |bounds, ring| {
                    bounds.union(Rect::from_points(ring))
                });
                Self::region_with_fill(bounds, rings.into(), is_fill)
            }
        }
    }

    pub(super) fn paint_brush(&self, painter: &Painter, ink: Color32) {
        if self.bounds.size().max_elem() * painter.pixels_per_point() >= 1.0
            && let ShapeHit::Path { runs, width } = &self.shape
        {
            if ink.is_opaque() {
                brush::paint_projected(painter, runs, *width, ink);
            } else {
                self.paint_translucent_brush(painter, ink);
            }
        }
    }

    pub(super) fn paint_translucent_brush(&self, painter: &Painter, ink: Color32) {
        let pixel = painter.pixels_per_point().recip();
        let bounds = self.bounds.expand(pixel).intersect(painter.clip_rect());
        if ink == Color32::TRANSPARENT || !bounds.is_positive() {
            return;
        }
        let max_side = painter.ctx().input(|input| input.max_texture_side) as f32;
        let density = painter
            .pixels_per_point()
            .min(max_side / bounds.size().max_elem());
        let size = (bounds.size() * density).ceil();
        let Some(mut mask) = tiny_skia::Pixmap::new(size.x as u32, size.y as u32) else {
            return;
        };
        let transform = tiny_skia::Transform::from_scale(density, density)
            .post_translate(-bounds.min.x * density, -bounds.min.y * density);
        // Composite the resulting coverage once, even where this stroke crosses itself.
        self.paint_mask(&mut mask, transform, true, 0.0);
        let pixels = mask
            .pixels()
            .iter()
            .map(|pixel| ink.gamma_multiply_u8(pixel.alpha()))
            .collect();
        let texture = painter.ctx().load_texture(
            "trait translucide",
            ColorImage::new([size.x as usize, size.y as usize], pixels),
            TextureOptions::LINEAR,
        );
        painter.image(
            texture.id(),
            Rect::from_min_size(bounds.min, size / density),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    pub(super) fn path(runs: Vec<Vec<Pos2>>, width: f32) -> Self {
        let bounds = runs.iter().fold(Rect::NOTHING, |bounds, run| {
            bounds.union(Rect::from_points(run))
        });
        Self {
            bounds: if bounds.is_negative() {
                bounds
            } else {
                bounds.expand(width * 0.5)
            },
            shape: ShapeHit::Path { runs, width },
            cutouts: None,
        }
    }

    pub fn contains(&self, position: Pos2) -> bool {
        self.contains_underlying(position)
            && !self
                .cutouts
                .as_deref()
                .unwrap_or_default()
                .iter()
                .any(|cut| cut.contains(position))
    }

    fn contains_underlying(&self, position: Pos2) -> bool {
        match &self.shape {
            ShapeHit::Card => self.bounds.contains(position),
            ShapeHit::Path { runs, width } => {
                let tolerance = 5.0 + width * 0.5;
                self.bounds.expand(5.0).contains(position)
                    && runs.iter().any(|run| match run.as_slice() {
                        [single] => single.distance(position) <= tolerance,
                        points => points.windows(2).any(|segment| {
                            let [start, end] = [segment[0], segment[1]];
                            let line = end - start;
                            let t = if line == Vec2::ZERO {
                                0.0
                            } else {
                                ((position - start).dot(line) / line.length_sq()).clamp(0.0, 1.0)
                            };
                            position.distance(start + line * t) <= tolerance
                        }),
                    })
            }
            ShapeHit::Footprints(polygons) => {
                self.bounds.contains(position)
                    && polygons
                        .iter()
                        .any(|polygon| inside_polygon(polygon, position))
            }
            ShapeHit::Region { rings, .. } => {
                self.bounds.contains(position) && inside_region(rings, position)
            }
        }
    }

    pub fn touches_segment(&self, start: Pos2, end: Pos2, radius: f32) -> bool {
        self.touches_underlying(start, end, radius)
            && !self
                .cutouts
                .as_deref()
                .unwrap_or_default()
                .iter()
                .any(|cut| cut.encloses_sweep(start, end, radius))
    }

    pub(crate) fn touches_underlying(&self, start: Pos2, end: Pos2, radius: f32) -> bool {
        let hits_rect = |rect: Rect| {
            rect.intersects(Rect::from_two_pos(start, end))
                && (start == end || rect.intersects_ray(start, (end - start).normalized()))
        };
        if !hits_rect(self.bounds.expand(radius)) {
            return false;
        }
        let hits_polygon = |polygons: &[Vec<Pos2>]| {
            self.contains_underlying(start)
                || self.contains_underlying(end)
                || polygons
                    .iter()
                    .flat_map(|polygon| edges(polygon))
                    .any(|(from, to)| segments_touch(start, end, from, to, radius))
        };
        match &self.shape {
            ShapeHit::Card => true,
            ShapeHit::Path { runs, width } => {
                let radius = radius + width * 0.5;
                runs.iter().any(|run| match run.as_slice() {
                    [point] => point_segment_distance_sq(*point, start, end) <= radius * radius,
                    points => edges_open(points)
                        .any(|(from, to)| segments_touch(start, end, from, to, radius)),
                })
            }
            ShapeHit::Footprints(polygons) => hits_polygon(polygons),
            ShapeHit::Region { rings, .. } => hits_polygon(rings),
        }
    }

    pub(super) fn footprints(polygons: Vec<Vec<Pos2>>) -> Self {
        let bounds = polygons.iter().fold(Rect::NOTHING, |bounds, polygon| {
            bounds.union(Rect::from_points(polygon))
        });
        Self {
            bounds,
            shape: ShapeHit::Footprints(polygons),
            cutouts: None,
        }
    }

    pub(super) fn region(bounds: Rect, rings: Arc<[Vec<Pos2>]>) -> Self {
        Self::region_with_fill(bounds, rings, true)
    }

    pub(super) fn fragment(rings: Arc<[Vec<Pos2>]>, is_fill: bool) -> Self {
        let bounds = rings.iter().fold(Rect::NOTHING, |bounds, ring| {
            bounds.union(Rect::from_points(ring))
        });
        Self::region_with_fill(bounds, rings, is_fill)
    }

    fn region_with_fill(bounds: Rect, rings: Arc<[Vec<Pos2>]>, is_fill: bool) -> Self {
        Self {
            bounds,
            shape: ShapeHit::Region { rings, is_fill },
            cutouts: None,
        }
    }

    pub fn is_region(&self) -> bool {
        matches!(self.shape, ShapeHit::Region { is_fill: true, .. })
    }

    pub fn paint_bucket_mask(&self, mask: &mut tiny_skia::Pixmap, transform: tiny_skia::Transform) {
        if self.is_region() {
            return;
        }
        let min_width = transform.sx.recip();
        let Some(outlines) = &self.cutouts else {
            self.paint_mask(mask, transform, false, min_width);
            return;
        };
        let Some(mut item) = tiny_skia::Pixmap::new(mask.width(), mask.height()) else {
            return;
        };
        self.paint_mask(&mut item, transform, false, min_width);
        let mut cutouts = tiny_skia::PathBuilder::new();
        for cut in outlines.iter() {
            add_polygon(&mut cutouts, &cut.points);
        }
        if let Some(cutouts) = cutouts.finish() {
            let clear = tiny_skia::Paint {
                anti_alias: false,
                blend_mode: tiny_skia::BlendMode::Clear,
                ..Default::default()
            };
            item.fill_path(
                &cutouts,
                &clear,
                tiny_skia::FillRule::Winding,
                transform,
                None,
            );
        }
        mask.draw_pixmap(
            0,
            0,
            item.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
    }

    fn paint_mask(
        &self,
        mask: &mut tiny_skia::Pixmap,
        transform: tiny_skia::Transform,
        anti_alias: bool,
        min_width: f32,
    ) {
        let paint = tiny_skia::Paint {
            anti_alias,
            ..Default::default()
        };
        let mut path = tiny_skia::PathBuilder::new();
        match &self.shape {
            ShapeHit::Region { rings, is_fill } => {
                if !is_fill {
                    for ring in rings.iter() {
                        add_polygon(&mut path, ring);
                    }
                    if let Some(path) = path.finish() {
                        mask.fill_path(
                            &path,
                            &paint,
                            tiny_skia::FillRule::EvenOdd,
                            transform,
                            None,
                        );
                    }
                }
                return;
            }
            ShapeHit::Card => {
                if let Some(rect) = tiny_skia::Rect::from_ltrb(
                    self.bounds.left(),
                    self.bounds.top(),
                    self.bounds.right(),
                    self.bounds.bottom(),
                ) {
                    path.push_rect(rect);
                }
            }
            ShapeHit::Footprints(polygons) => {
                for polygon in polygons {
                    add_polygon(&mut path, polygon);
                }
            }
            ShapeHit::Path { runs, width } => {
                let width = width.max(min_width);
                for run in runs {
                    if let Some((&first, remaining)) = run.split_first() {
                        if remaining.is_empty() || remaining.iter().all(|&point| point == first) {
                            let mut dot = tiny_skia::PathBuilder::new();
                            dot.push_circle(first.x, first.y, width * 0.5);
                            if let Some(dot) = dot.finish() {
                                mask.fill_path(
                                    &dot,
                                    &paint,
                                    tiny_skia::FillRule::Winding,
                                    transform,
                                    None,
                                );
                            }
                        } else {
                            path.move_to(first.x, first.y);
                            for point in remaining {
                                path.line_to(point.x, point.y);
                            }
                        }
                    }
                }
                if let Some(path) = path.finish() {
                    let stroke = tiny_skia::Stroke {
                        width,
                        line_cap: tiny_skia::LineCap::Round,
                        line_join: tiny_skia::LineJoin::Round,
                        ..Default::default()
                    };
                    mask.stroke_path(&path, &paint, &stroke, transform, None);
                }
                return;
            }
        }
        if let Some(path) = path.finish() {
            mask.fill_path(&path, &paint, tiny_skia::FillRule::Winding, transform, None);
        }
    }
}

pub(super) fn add_polygon(path: &mut tiny_skia::PathBuilder, points: &[Pos2]) {
    if let Some((first, rest)) = points.split_first() {
        path.move_to(first.x, first.y);
        for point in rest {
            path.line_to(point.x, point.y);
        }
        path.close();
    }
}

fn inside_region(rings: &[Vec<Pos2>], point: Pos2) -> bool {
    rings
        .iter()
        .flat_map(|ring| edges(ring))
        .filter(|&(a, b)| {
            (a.y > point.y) != (b.y > point.y)
                && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        })
        .count()
        % 2
        == 1
}

fn edges_open(points: &[Pos2]) -> impl Iterator<Item = (Pos2, Pos2)> {
    points.iter().copied().zip(points.iter().copied().skip(1))
}

pub(super) fn point_segment_distance_sq(point: Pos2, from: Pos2, to: Pos2) -> f32 {
    let delta = to - from;
    let length = delta.length_sq();
    if length == 0.0 {
        (point - from).length_sq()
    } else {
        let along = ((point - from).dot(delta) / length).clamp(0.0, 1.0);
        (point - (from + along * delta)).length_sq()
    }
}

fn segments_touch(a: Pos2, b: Pos2, c: Pos2, d: Pos2, radius: f32) -> bool {
    let [first, second] = [b - a, d - c];
    let cross = |left: Vec2, right: Vec2| left.x * right.y - left.y * right.x;
    let determinant = cross(first, second);
    if determinant != 0.0
        && (0.0..=1.0).contains(&(cross(c - a, second) / determinant))
        && (0.0..=1.0).contains(&(cross(c - a, first) / determinant))
    {
        return true;
    }
    [
        point_segment_distance_sq(a, c, d),
        point_segment_distance_sq(b, c, d),
        point_segment_distance_sq(c, a, b),
        point_segment_distance_sq(d, a, b),
    ]
    .into_iter()
    .any(|distance| distance <= radius * radius)
}

fn edges(polygon: &[Pos2]) -> impl Iterator<Item = (Pos2, Pos2)> {
    polygon
        .iter()
        .copied()
        .zip(polygon.iter().copied().cycle().skip(1))
}

fn inside_polygon(polygon: &[Pos2], point: Pos2) -> bool {
    edges(polygon).all(|(start, end)| {
        let edge = end - start;
        let offset = point - start;
        edge.x * offset.y >= edge.y * offset.x
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn a_cut_opens_a_gap_in_the_bucket_mask_without_clearing_other_items() {
        let viewport = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
        let mut line = ItemGeometry::path(vec![vec![pos2(10.0, 50.0), pos2(90.0, 50.0)]], 5.0);
        line.cutouts = Some(
            super::super::cutout::screen_cutouts(&[pos2(50.0, 50.0)], 9.0, 1.0, viewport).into(),
        );
        let mut mask = tiny_skia::Pixmap::new(100, 100).unwrap();
        let transform = tiny_skia::Transform::identity();
        line.paint_bucket_mask(&mut mask, transform);
        assert!(!line.contains(pos2(50.0, 50.0)));
        assert_eq!(mask.pixel(50, 50).unwrap().alpha(), 0);
        assert_eq!(mask.pixel(40, 50).unwrap().alpha(), 255);
        let other_line = ItemGeometry::path(vec![vec![pos2(50.0, 10.0), pos2(50.0, 90.0)]], 4.0);
        other_line.paint_bucket_mask(&mut mask, transform);
        line.paint_bucket_mask(&mut mask, transform);
        assert_eq!(mask.pixel(50, 50).unwrap().alpha(), 255);
    }

    #[test]
    fn a_fast_eraser_sweep_hits_the_stroke_between_pointer_events() {
        let line = ItemGeometry::path(vec![vec![pos2(45.0, 10.0), pos2(45.0, 90.0)]], 2.0);
        assert!(line.touches_segment(pos2(0.0, 50.0), pos2(100.0, 50.0), 9.0));
        assert!(!line.touches_segment(pos2(0.0, -2.0), pos2(100.0, -2.0), 9.0));
    }

    #[test]
    fn a_translucent_stroke_keeps_the_same_opacity_where_it_crosses_itself() {
        let geometry = ItemGeometry::path(
            vec![
                vec![pos2(10.0, 25.0), pos2(40.0, 25.0)],
                vec![pos2(25.0, 10.0), pos2(25.0, 40.0)],
            ],
            8.0,
        );
        let context = egui::Context::default();
        let output = context.run(egui::RawInput::default(), |ctx| {
            let painter = Painter::new(
                ctx.clone(),
                egui::LayerId::background(),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(50.0, 50.0)),
            );
            geometry.paint_brush(&painter, Color32::from_white_alpha(96));
        });
        let image = output
            .textures_delta
            .set
            .iter()
            .find_map(|(_, delta)| {
                let egui::ImageData::Color(image) = &delta.image;
                (image.size == [40, 40]).then_some(image)
            })
            .expect("masque du trait");
        assert_eq!(image[(20, 20)].a(), 96);
        assert_eq!(image[(10, 20)].a(), 96);
        assert_eq!(image[(10, 10)].a(), 0);
    }
}
