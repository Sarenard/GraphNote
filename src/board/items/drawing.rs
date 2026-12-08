use std::{
    cell::{OnceCell, RefCell},
    collections::VecDeque,
    sync::{Arc, OnceLock},
};

use egui::{Color32, Mesh, Painter, Pos2, Rect, emath::TSTransform};

use super::{ItemGeometry, ItemPosition, brush, geometry::point_segment_distance_sq, stroke_mesh};
use crate::board::{
    camera::{Camera, Zoom},
    coordinates::{Coordinate, WorldBounds, WorldPoint},
};

#[derive(Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum DrawingPath {
    Freehand(Vec<WorldPoint>),
    Arrow { start: WorldPoint, end: WorldPoint },
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(from = "SavedDrawing")]
pub struct Drawing {
    path: Arc<DrawingPath>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Color32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    width: Option<Coordinate>,
    #[serde(skip)]
    bounds: OnceCell<Option<WorldBounds>>,
    #[serde(skip)]
    detail: RefCell<VecDeque<StrokeDetail>>,
}

struct StrokeDetail {
    scale: Zoom,
    pixels_per_point: f32,
    offsets: Vec<Pos2>,
    mesh: Option<(Color32, Mesh)>,
}

struct ProjectedStroke {
    runs: Vec<Vec<Pos2>>,
    mesh: Option<Mesh>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum SavedDrawing {
    Styled {
        path: DrawingPath,
        #[serde(default)]
        color: Option<Color32>,
        #[serde(default)]
        width: Option<Coordinate>,
    },
    Legacy(DrawingPath),
}

impl From<SavedDrawing> for Drawing {
    fn from(saved: SavedDrawing) -> Self {
        match saved {
            SavedDrawing::Styled { path, color, width } => {
                let mut drawing = Self::new(path, color);
                drawing.width = width;
                drawing
            }
            SavedDrawing::Legacy(path) => Self::new(path, None),
        }
    }
}

impl PartialEq for Drawing {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.color == other.color && self.width == other.width
    }
}

impl Clone for Drawing {
    fn clone(&self) -> Self {
        Self {
            path: Arc::clone(&self.path),
            color: self.color,
            width: self.width.clone(),
            bounds: OnceCell::new(),
            detail: RefCell::default(),
        }
    }
}

impl Drawing {
    pub fn new(path: DrawingPath, color: Option<Color32>) -> Self {
        Self {
            path: Arc::new(path),
            color,
            width: None,
            bounds: OnceCell::new(),
            detail: RefCell::default(),
        }
    }

    #[cfg(test)]
    pub fn path(&self) -> &DrawingPath {
        &self.path
    }

    pub fn path_mut(&mut self) -> &mut DrawingPath {
        self.bounds.take();
        self.detail.get_mut().clear();
        Arc::make_mut(&mut self.path)
    }

    pub fn set_width(&mut self, width: Coordinate) {
        self.bounds.take();
        self.detail.get_mut().clear();
        self.width = Some(width);
    }

    fn world_width(&self) -> &Coordinate {
        static DEFAULT_WIDTH: OnceLock<Coordinate> = OnceLock::new();
        self.width
            .as_ref()
            .unwrap_or_else(|| DEFAULT_WIDTH.get_or_init(|| Coordinate::from_float(2.6)))
    }

    pub(super) fn world_bounds(&self) -> Option<&WorldBounds> {
        self.bounds
            .get_or_init(|| {
                let mut bounds = match self.path.as_ref() {
                    DrawingPath::Freehand(points) => WorldBounds::from_points(points.iter())?,
                    DrawingPath::Arrow { start, end } => {
                        WorldBounds::from_points([start, end].into_iter())?
                    }
                };
                bounds.expand(&self.world_width().clone().shift(-1));
                Some(bounds)
            })
            .as_ref()
    }

    pub(super) fn selection_bounds(&self, camera: &Camera, viewport: Rect) -> Rect {
        self.world_bounds().map_or(Rect::NOTHING, |bounds| {
            Rect::from_min_max(
                camera.to_screen(&bounds.min, viewport),
                camera.to_screen(&bounds.max, viewport),
            )
        })
    }

    pub(super) fn anchor(&self) -> &WorldPoint {
        match self.path.as_ref() {
            DrawingPath::Freehand(points) => &points[0],
            DrawingPath::Arrow { start, .. } => start,
        }
    }

    pub(super) fn transformed_bounds(
        &self,
        map: impl Fn(&WorldPoint) -> WorldPoint,
        scale: f64,
    ) -> Option<WorldBounds> {
        let mut bounds = match self.path.as_ref() {
            DrawingPath::Freehand(points) => WorldBounds::enclosing(points.iter().map(map)),
            DrawingPath::Arrow { start, end } => {
                WorldBounds::enclosing([start, end].into_iter().map(map))
            }
        }?;
        bounds.expand(&(self.world_width() * &Coordinate::from_float(scale * 0.5)));
        Some(bounds)
    }

    pub(super) fn is_arrow(&self) -> bool {
        matches!(self.path.as_ref(), DrawingPath::Arrow { .. })
    }

    pub(super) fn visibility_bounds(&self) -> Option<WorldBounds> {
        let mut bounds = self.world_bounds()?.clone();
        if matches!(self.path.as_ref(), DrawingPath::Arrow { .. }) {
            bounds.expand(&Coordinate::from_float(20.0));
        }
        Some(bounds)
    }

    pub(super) fn is_valid(&self) -> bool {
        if self.width.as_ref().is_some_and(|width| !width.positive()) {
            return false;
        }
        match self.path.as_ref() {
            DrawingPath::Freehand(points) => !points.is_empty(),
            DrawingPath::Arrow { .. } => true,
        }
    }

    pub(super) fn position(&self) -> ItemPosition {
        match self.path.as_ref() {
            DrawingPath::Freehand(points) => ItemPosition::Stroke(points.clone()),
            DrawingPath::Arrow { start, end } => ItemPosition::Arrow(start.clone(), end.clone()),
        }
    }

    pub(super) fn move_from(&mut self, position: &ItemPosition, delta: &WorldPoint) {
        match (self.path_mut(), position) {
            (DrawingPath::Freehand(points), ItemPosition::Stroke(original)) => {
                for (point, start) in points.iter_mut().zip(original) {
                    *point = start.offset(delta);
                }
            }
            (DrawingPath::Arrow { start, end }, ItemPosition::Arrow(from, to)) => {
                *start = from.offset(delta);
                *end = to.offset(delta);
            }
            _ => unreachable!("position d’un autre type de trait"),
        }
    }

    pub(super) fn swap_position(&mut self, position: &mut ItemPosition) {
        use std::mem::swap;
        match (self.path_mut(), position) {
            (DrawingPath::Freehand(points), ItemPosition::Stroke(original)) => {
                swap(points, original)
            }
            (DrawingPath::Arrow { start, end }, ItemPosition::Arrow(from, to)) => {
                swap(start, from);
                swap(end, to);
            }
            _ => unreachable!("position d’un autre type de trait"),
        }
    }
    pub fn extend(&mut self, point: WorldPoint, zoom: Zoom) {
        match self.path_mut() {
            DrawingPath::Freehand(points) => {
                if points
                    .last()
                    .is_none_or(|last| zoom.screen_delta(&last.difference(&point)).length() >= 0.75)
                {
                    points.push(point);
                }
            }
            DrawingPath::Arrow { end, .. } => *end = point,
        }
    }

    pub fn is_visible(&self, zoom: Zoom) -> bool {
        match self.path.as_ref() {
            DrawingPath::Freehand(points) => !points.is_empty(),
            DrawingPath::Arrow { start, end } => {
                zoom.screen_delta(&start.difference(end)).length() >= 5.0
            }
        }
    }

    pub fn paint(
        &self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        ink: Color32,
    ) -> ItemGeometry {
        let ink = self.color.unwrap_or(ink);
        let width = self.world_width();
        let screen_width = camera.zoom.screen_length(width);
        let shaft;
        let head;
        let paths: &[&[WorldPoint]] = match self.path.as_ref() {
            DrawingPath::Freehand(points) => &[points],
            DrawingPath::Arrow { start, end } => {
                let delta = end.difference(start);
                let direction = delta.direction();
                let length = camera.zoom.screen_delta(&delta).length();
                let wing = camera
                    .zoom
                    .screen_length(&Coordinate::from_float(14.0))
                    .min(length * 0.45)
                    .min(128.0);
                let base = -direction * wing;
                let side = direction.rot90() * (wing * 0.55);
                let left = end.offset(&camera.zoom.world_delta(base + side));
                let right = end.offset(&camera.zoom.world_delta(base - side));
                shaft = [start.clone(), end.clone()];
                head = [left, end.clone(), right];
                &[&shaft, &head]
            }
        };
        if screen_width > (4.0 * viewport.size().max_elem()).max(4096.0) {
            return brush::paint(painter, camera, viewport, paths, width, ink);
        }
        let clip = viewport.expand(screen_width * 0.5 + 1.0 / painter.pixels_per_point());
        let pixels_per_point = painter.pixels_per_point();
        let projected = match self.path.as_ref() {
            DrawingPath::Freehand(points) if points.len() >= 8 => {
                self.cached_projection(points, camera, viewport, clip, pixels_per_point, ink)
            }
            _ => None,
        }
        .unwrap_or_else(|| ProjectedStroke {
            runs: paths
                .iter()
                .flat_map(|points| screen_runs(points, camera, viewport, clip))
                .map(|run| simplify_screen_run(run, 0.125 / pixels_per_point))
                .collect(),
            mesh: None,
        });
        let geometry = ItemGeometry::path(projected.runs, screen_width);
        if let Some(mesh) = projected.mesh {
            if geometry.bounds.size().max_elem() * pixels_per_point >= 1.0 {
                painter.add(egui::Shape::mesh(mesh));
            }
        } else {
            geometry.paint_brush(painter, ink);
        }
        geometry
    }

    fn cached_projection(
        &self,
        points: &[WorldPoint],
        camera: &Camera,
        viewport: Rect,
        clip: Rect,
        pixels_per_point: f32,
        ink: Color32,
    ) -> Option<ProjectedStroke> {
        let world = self.world_bounds()?;
        let projector = camera.projector(viewport);
        let bounds =
            Rect::from_min_max(projector.project(&world.min), projector.project(&world.max));
        if [bounds.min, bounds.max].iter().any(|&corner| {
            (corner - viewport.center()).abs().max_elem() * pixels_per_point > 8192.0
        }) {
            return None;
        }

        let scale = camera.zoom.detail_level();
        let mut detail = self.detail.borrow_mut();
        let cached = detail.iter().position(|detail| {
            detail.scale == scale && detail.pixels_per_point == pixels_per_point
        });
        if let Some(index) = cached {
            if index != 0
                && let Some(level) = detail.remove(index)
            {
                detail.push_front(level);
            }
        } else {
            let local = Camera {
                center: points[0].clone(),
                zoom: scale,
            };
            let projector = local.projector(Rect::ZERO);
            let offsets = points
                .iter()
                .map(|point| projector.project(point))
                .collect();
            if detail.len() >= 4 {
                detail.pop_back();
            }
            detail.push_front(StrokeDetail {
                scale,
                pixels_per_point,
                offsets: simplify_screen_run(offsets, 0.16 / pixels_per_point),
                mesh: None,
            });
        }
        let detail = detail.front_mut().expect("niveau de détail du trait");
        let origin = projector.project(&points[0]);
        let ratio = camera.zoom.units_on_screen(detail.scale, 1.0) as f32;
        let mut projected = detail
            .offsets
            .iter()
            .map(|offset| origin + offset.to_vec2() * ratio);
        let runs = if clip.contains_rect(bounds) {
            vec![projected.collect()]
        } else {
            let mut runs = Vec::new();
            let mut start = projected.next()?;
            for end in projected {
                if clip.intersects(Rect::from_two_pos(start, end)) {
                    add_segment(&mut runs, start, end);
                }
                start = end;
            }
            runs
        };
        let width = detail.scale.screen_length(self.world_width());
        let mesh = if stroke_mesh::suitable(width * ratio * pixels_per_point, ink)
            && !runs.is_empty()
        {
            if detail.mesh.as_ref().is_none_or(|(color, _)| *color != ink) {
                let mesh =
                    stroke_mesh::build([detail.offsets.as_slice()], width, pixels_per_point, ink);
                detail.mesh = Some((ink, mesh));
            }
            let mut mesh = detail.mesh.as_ref().expect("maillage du trait").1.clone();
            mesh.transform(TSTransform::new(origin.to_vec2(), ratio));
            Some(mesh)
        } else {
            None
        };
        Some(ProjectedStroke { runs, mesh })
    }
}

fn simplify_screen_run(run: Vec<Pos2>, tolerance: f32) -> Vec<Pos2> {
    if run.len() < 3 {
        return run;
    }
    let limit = tolerance * tolerance;
    let mut keep = vec![false; run.len()];
    let mut pending = Vec::new();
    let last = run.len() - 1;
    keep[0] = true;
    // Work in bounded chunks so a very jagged stroke has linear worst-case cost.
    for start in (0..last).step_by(64) {
        let end = (start + 64).min(last);
        keep[end] = true;
        pending.push((start, end));
        while let Some((start, end)) = pending.pop() {
            let mut maximum = limit;
            let mut farthest = None;
            for index in start + 1..end {
                let distance = point_segment_distance_sq(run[index], run[start], run[end]);
                if distance > maximum {
                    maximum = distance;
                    farthest = Some(index);
                }
            }
            if let Some(index) = farthest {
                keep[index] = true;
                pending.extend([(start, index), (index, end)]);
            }
        }
    }
    run.into_iter()
        .zip(keep)
        .filter_map(|(point, keep)| keep.then_some(point))
        .collect()
}

fn screen_runs(
    points: &[WorldPoint],
    camera: &Camera,
    viewport: Rect,
    clip: Rect,
) -> Vec<Vec<Pos2>> {
    let Some(first) = points.first() else {
        return Vec::new();
    };
    let projector = camera.projector(viewport);
    let mut projected = projector.project(first);
    if points.len() == 1 {
        return if clip.contains(projected) {
            vec![vec![projected]]
        } else {
            Vec::new()
        };
    }
    let mut runs: Vec<Vec<Pos2>> = Vec::new();
    for pair in points.windows(2) {
        let next = projector.project(&pair[1]);
        if let Some([start, end]) =
            camera.clip_segment(&pair[0], &pair[1], [projected, next], viewport, clip)
        {
            add_segment(&mut runs, start, end);
        }
        projected = next;
    }
    runs
}

fn add_segment(runs: &mut Vec<Vec<Pos2>>, start: Pos2, end: Pos2) {
    if let Some(last) = runs.last_mut()
        && last.last() == Some(&start)
    {
        last.push(end);
    } else {
        runs.push(vec![start, end]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, LayerId, RawInput, Vec2, pos2};

    #[test]
    fn a_reversing_trail_keeps_its_shaft_and_radius_across_the_large_brush_transition() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let ctx = Context::default();
        let mut drawing = Drawing::new(
            DrawingPath::Freehand(vec![
                WorldPoint::from_units(-2.0, 0.0),
                WorldPoint::from_units(2.0, 0.0),
                WorldPoint::from_units(2.0, 0.0),
                WorldPoint::from_units(-2.0, 0.0),
            ]),
            None,
        );
        drawing.set_width(Coordinate::from_float(2.0));
        for zoom in [2047.0, 2049.0, 1_000_000.0] {
            let mut camera = Camera {
                center: WorldPoint::from_units(0.125, 1.0),
                ..Camera::default()
            };
            camera.zoom_at(zoom, viewport.center(), viewport);
            let output = ctx.run(RawInput::default(), |ctx| {
                let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
                drawing.paint(&painter, &camera, viewport, Color32::WHITE);
            });
            for x in [20.0, viewport.center().x, viewport.right() - 20.0] {
                let at = |y| {
                    let point = pos2(x, y);
                    output.shapes.iter().any(|entry| {
                        if let egui::Shape::Path(path) = &entry.shape {
                            path.points
                                .iter()
                                .zip(path.points.iter().cycle().skip(1))
                                .all(|(&from, &to)| {
                                    let edge = to - from;
                                    let ray = point - from;
                                    edge.x * ray.y >= edge.y * ray.x
                                })
                        } else {
                            false
                        }
                    })
                };
                assert!(
                    at(viewport.center().y - 2.0),
                    "trait interrompu au zoom {zoom}"
                );
                assert!(
                    !at(viewport.center().y + 2.0),
                    "trait élargi au zoom {zoom}"
                );
            }
        }
    }
}
