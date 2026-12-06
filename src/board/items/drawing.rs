use std::{cell::OnceCell, sync::OnceLock};

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};

use super::{ItemGeometry, ItemPosition, brush};
use crate::board::{
    camera::{Camera, Zoom},
    coordinates::{Coordinate, WorldBounds, WorldPoint},
};

#[derive(PartialEq, serde::Deserialize, serde::Serialize)]
pub enum DrawingPath {
    Freehand(Vec<WorldPoint>),
    Arrow { start: WorldPoint, end: WorldPoint },
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(from = "SavedDrawing")]
pub struct Drawing {
    path: DrawingPath,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Color32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    width: Option<Coordinate>,
    #[serde(skip)]
    bounds: OnceCell<Option<WorldBounds>>,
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

impl Drawing {
    pub fn new(path: DrawingPath, color: Option<Color32>) -> Self {
        Self {
            path,
            color,
            width: None,
            bounds: OnceCell::new(),
        }
    }

    #[cfg(test)]
    pub fn path(&self) -> &DrawingPath {
        &self.path
    }

    pub fn path_mut(&mut self) -> &mut DrawingPath {
        self.bounds.take();
        &mut self.path
    }

    pub fn set_width(&mut self, width: Coordinate) {
        self.bounds.take();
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
                let mut bounds = match &self.path {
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

    pub(super) fn visibility_bounds(&self) -> Option<WorldBounds> {
        let mut bounds = self.world_bounds()?.clone();
        if matches!(self.path, DrawingPath::Arrow { .. }) {
            bounds.expand(&Coordinate::from_float(20.0));
        }
        Some(bounds)
    }

    pub(super) fn is_valid(&self) -> bool {
        if self.width.as_ref().is_some_and(|width| !width.positive()) {
            return false;
        }
        match &self.path {
            DrawingPath::Freehand(points) => !points.is_empty(),
            DrawingPath::Arrow { .. } => true,
        }
    }

    pub(super) fn position(&self) -> ItemPosition {
        match &self.path {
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
        match &self.path {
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
        let world_width = self.world_width();
        let screen_width = camera.zoom.screen_length(world_width);
        if screen_width > (4.0 * viewport.size().max_elem()).max(4096.0)
            && let DrawingPath::Freehand(points) = &self.path
        {
            return brush::paint(painter, camera, viewport, points, world_width, ink);
        }
        let width = screen_width.clamp(0.25, 100_000.0);
        let stroke = Stroke::new(width, ink);
        let clip = viewport.expand(width * 0.5 + 8.0);
        let runs = match &self.path {
            DrawingPath::Freehand(points) => screen_runs(points, camera, viewport, clip),
            DrawingPath::Arrow { start, end } => {
                let start_screen = camera.to_screen(start, viewport);
                let tip = camera.to_screen(end, viewport);
                let mut runs = camera
                    .clip_segment(start, end, [start_screen, tip], viewport, clip)
                    .map(|pair| vec![pair.to_vec()])
                    .unwrap_or_default();
                if clip.expand(128.0).contains(tip) {
                    let shaft = runs.first().map_or(start_screen, |shaft| shaft[0]);
                    let line = tip - shaft;
                    let wing = camera
                        .zoom
                        .screen_length(&Coordinate::from_float(14.0))
                        .min(line.length() * 0.45)
                        .min(128.0);
                    let direction = line.normalized();
                    let base = tip - direction * wing;
                    let offset = direction.rot90() * (wing * 0.55);
                    runs.push(vec![base + offset, tip, base - offset]);
                }
                runs
            }
        };
        for run in &runs {
            match run.as_slice() {
                [single] => {
                    painter.circle_filled(*single, width * 0.5, ink);
                }
                _ => {
                    painter.add(Shape::line(run.clone(), stroke));
                }
            }
        }
        ItemGeometry::path(runs, width)
    }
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
    let mut projected = camera.to_screen(first, viewport);
    if points.len() == 1 {
        return if clip.contains(projected) {
            vec![vec![projected]]
        } else {
            Vec::new()
        };
    }
    let mut runs: Vec<Vec<Pos2>> = Vec::new();
    for pair in points.windows(2) {
        let next = camera.to_screen(&pair[1], viewport);
        if let Some([start, end]) =
            camera.clip_segment(&pair[0], &pair[1], [projected, next], viewport, clip)
        {
            if let Some(last) = runs.last_mut()
                && last.last() == Some(&start)
            {
                last.push(end);
            } else {
                runs.push(vec![start, end]);
            }
        }
        projected = next;
    }
    runs
}
