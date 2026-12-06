use eframe::egui::{self, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

use crate::{
    app::Palette,
    canvas::{Camera, Zoom, paint_galley},
    formula::LatexNote,
    links::LinkBlock,
    world::{Coordinate, WorldPoint},
};

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub enum NoteKind {
    Text,
    Latex,
}

#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Alignment {
    #[default]
    Start,
    Center,
    End,
}

impl Alignment {
    fn fraction(self) -> f32 {
        match self {
            Self::Start => 0.0,
            Self::Center => 0.5,
            Self::End => 1.0,
        }
    }

    fn horizontal(self) -> egui::Align {
        match self {
            Self::Start => egui::Align::LEFT,
            Self::Center => egui::Align::Center,
            Self::End => egui::Align::RIGHT,
        }
    }
}

#[derive(Clone, Copy, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct NoteStyle {
    pub font_size: u16,
    pub min_width: u16,
    pub min_height: u16,
    pub horizontal: Alignment,
    pub vertical: Alignment,
    pub color: Option<Color32>,
}

impl Default for NoteStyle {
    fn default() -> Self {
        Self {
            font_size: 17,
            min_width: 64,
            min_height: 56,
            horizontal: Alignment::Start,
            vertical: Alignment::Start,
            color: None,
        }
    }
}

impl NoteStyle {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn is_valid(self) -> bool {
        (8..=96).contains(&self.font_size)
            && (32..=2000).contains(&self.min_width)
            && (32..=2000).contains(&self.min_height)
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
pub struct TextNote {
    pub position: WorldPoint,
    pub source: String,
    pub kind: NoteKind,
    #[serde(default, skip_serializing_if = "NoteStyle::is_default")]
    pub style: NoteStyle,
    #[serde(default, skip_serializing_if = "Zoom::is_default")]
    pub scale: Zoom,
    #[serde(skip)]
    formula: Option<(Color32, Result<LatexNote, String>)>,
}

impl PartialEq for TextNote {
    fn eq(&self, other: &Self) -> bool {
        self.position == other.position
            && self.source == other.source
            && self.kind == other.kind
            && self.style == other.style
            && self.scale == other.scale
    }
}

impl TextNote {
    pub fn new(position: WorldPoint, source: String, kind: NoteKind) -> Self {
        Self {
            position,
            source,
            kind,
            style: NoteStyle::default(),
            scale: Zoom::default(),
            formula: None,
        }
    }

    pub fn prepare_formula(
        &mut self,
        ctx: &eframe::egui::Context,
        ink: Color32,
    ) -> Result<(), String> {
        if self.kind == NoteKind::Text {
            return Ok(());
        }
        let ink = self.style.color.unwrap_or(ink);
        let (_, result) = self
            .formula
            .insert((ink, LatexNote::render(ctx, &self.source, ink)));
        result.as_ref().map(|_| ()).map_err(Clone::clone)
    }

    pub fn paint(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
    ) -> Rect {
        let padding = 14.0;
        let ink = self.style.color.unwrap_or(palette.ink);
        if self.kind == NoteKind::Latex
            && self
                .formula
                .as_ref()
                .is_none_or(|(cached_ink, _)| *cached_ink != ink)
        {
            let _ = self.prepare_formula(painter.ctx(), palette.ink);
        }
        let minimum = Vec2::new(self.style.min_width.into(), self.style.min_height.into());
        let card = |content: Vec2| {
            let size = (content + Vec2::splat(2.0 * padding)).max(minimum);
            (
                camera.card_bounds(&self.position, size, self.scale, viewport),
                size,
            )
        };
        let horizontal = self.style.horizontal.fraction();
        let vertical = self.style.vertical.fraction();
        let origin = |room: Vec2, size: Vec2| {
            let extra = (room - size - Vec2::splat(2.0 * padding)).max(Vec2::ZERO);
            Vec2::new(padding + extra.x * horizontal, padding + extra.y * vertical)
        };
        let font = FontId::proportional(f32::from(self.style.font_size));
        let wrap = 512.0_f32.max(f32::from(self.style.min_width) - 28.0);
        if let Some((_, Ok(formula))) = &self.formula {
            let layout = formula.layout(painter, font, ink, wrap);
            let (bounds, size) = card(layout.size);
            if viewport.intersects(bounds) {
                paint_card(painter, bounds, palette);
                if let Some(scale) = camera.zoom.text_scale(self.scale) {
                    let position = self
                        .position
                        .offset(&self.scale.world_delta(origin(size, layout.size)));
                    layout.paint(
                        painter,
                        camera.to_screen(&position, viewport),
                        horizontal,
                        ink,
                        scale,
                    );
                }
            }
            return bounds;
        }

        let mut job = egui::text::LayoutJob::simple(self.source.clone(), font, ink, wrap);
        job.halign = self.style.horizontal.horizontal();
        let text = painter.layout_job(job);
        let (bounds, size) = card(text.size());
        if viewport.intersects(bounds) {
            paint_card(painter, bounds, palette);
            if let Some(scale) = camera.zoom.text_scale(self.scale) {
                let position = self.position.offset(
                    &self
                        .scale
                        .world_delta(origin(size, text.size()) - text.rect.min.to_vec2()),
                );
                paint_galley(
                    painter,
                    camera.to_screen(&position, viewport),
                    text,
                    ink,
                    scale,
                );
            }
        }
        bounds
    }
}

fn paint_card(painter: &Painter, bounds: Rect, palette: Palette) {
    painter.rect(
        bounds,
        7.0,
        palette.chrome,
        Stroke::new(1.0_f32, palette.border),
        StrokeKind::Inside,
    );
}

pub const ACCENT: Color32 = Color32::from_rgb(79, 156, 133);

#[derive(PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Item {
    Note(TextNote),
    Drawing(Drawing),
    Link(LinkBlock),
}

impl Item {
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Note(note) => {
                !note.source.trim().is_empty()
                    && note.style.is_valid()
                    && (note.kind != NoteKind::Latex || note.source.chars().count() <= 4096)
            }
            Self::Drawing(drawing) => drawing.is_valid(),
            Self::Link(link) => {
                !link.label.trim().is_empty()
                    && link
                        .target
                        .file
                        .as_ref()
                        .is_none_or(|path| path.is_absolute())
            }
        }
    }

    pub fn paint(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
    ) -> ItemGeometry {
        match self {
            Self::Note(note) => ItemGeometry {
                bounds: note.paint(painter, camera, viewport, palette),
                shape: ShapeHit::Card,
            },
            Self::Drawing(drawing) => drawing.paint(painter, camera, viewport, palette.ink),
            Self::Link(link) => ItemGeometry {
                bounds: link.paint(painter, camera, viewport, palette),
                shape: ShapeHit::Card,
            },
        }
    }

    pub fn clear_preview(&mut self) {
        if let Self::Note(note) = self {
            note.formula = None;
        }
    }

    pub fn position(&self) -> ItemPosition {
        match self {
            Self::Note(note) => ItemPosition::Point(note.position.clone()),
            Self::Link(link) => ItemPosition::Point(link.position.clone()),
            Self::Drawing(drawing) => drawing.position(),
        }
    }

    pub fn move_from(&mut self, origin: &ItemPosition, delta: &WorldPoint) {
        match (self, origin) {
            (Self::Note(note), ItemPosition::Point(point)) => note.position = point.offset(delta),
            (Self::Link(link), ItemPosition::Point(point)) => link.position = point.offset(delta),
            (Self::Drawing(drawing), position) => drawing.move_from(position, delta),
            _ => unreachable!("position d’un autre type d’objet"),
        }
    }

    pub fn swap_position(&mut self, position: &mut ItemPosition) {
        use std::mem::swap;
        match (self, position) {
            (Self::Note(note), ItemPosition::Point(point)) => swap(&mut note.position, point),
            (Self::Link(link), ItemPosition::Point(point)) => swap(&mut link.position, point),
            (Self::Drawing(drawing), position) => drawing.swap_position(position),
            _ => unreachable!("position d’un autre type d’objet"),
        }
    }
}

pub enum ItemPosition {
    Point(WorldPoint),
    Stroke(Vec<WorldPoint>),
    Arrow(WorldPoint, WorldPoint),
}

impl ItemPosition {
    pub fn anchor(&self) -> &WorldPoint {
        match self {
            Self::Point(point) | Self::Arrow(point, _) => point,
            Self::Stroke(points) => &points[0],
        }
    }
}

pub struct ItemGeometry {
    pub bounds: Rect,
    shape: ShapeHit,
}

enum ShapeHit {
    Card,
    Path { runs: Vec<Vec<Pos2>>, width: f32 },
}

impl ItemGeometry {
    fn path(runs: Vec<Vec<Pos2>>, width: f32) -> Self {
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
        }
    }

    pub fn contains(&self, position: Pos2) -> bool {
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
        }
    }

    pub fn intersects(&self, area: Rect) -> bool {
        if !self.bounds.intersects(area) {
            return false;
        }
        match &self.shape {
            ShapeHit::Card => true,
            ShapeHit::Path { runs, width } => {
                let area = area.expand(width * 0.5);
                runs.iter().any(|run| match run.as_slice() {
                    [single] => area.contains(*single),
                    points => points.windows(2).any(|segment| {
                        let [start, end] = [segment[0], segment[1]];
                        area.intersects(Rect::from_two_pos(start, end))
                            && (start == end
                                || area.intersects_ray(start, (end - start).normalized()))
                    }),
                })
            }
        }
    }
}

#[derive(PartialEq, serde::Deserialize, serde::Serialize)]
pub enum DrawingPath {
    Freehand(Vec<WorldPoint>),
    Arrow { start: WorldPoint, end: WorldPoint },
}

#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "SavedDrawing")]
pub struct Drawing {
    pub path: DrawingPath,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Color32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<Coordinate>,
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
            SavedDrawing::Styled { path, color, width } => Self { path, color, width },
            SavedDrawing::Legacy(path) => Self::new(path, None),
        }
    }
}

impl Drawing {
    pub fn new(path: DrawingPath, color: Option<Color32>) -> Self {
        Self {
            path,
            color,
            width: None,
        }
    }

    fn is_valid(&self) -> bool {
        if self.width.as_ref().is_some_and(|width| !width.positive()) {
            return false;
        }
        match &self.path {
            DrawingPath::Freehand(points) => !points.is_empty(),
            DrawingPath::Arrow { .. } => true,
        }
    }

    fn position(&self) -> ItemPosition {
        match &self.path {
            DrawingPath::Freehand(points) => ItemPosition::Stroke(points.clone()),
            DrawingPath::Arrow { start, end } => ItemPosition::Arrow(start.clone(), end.clone()),
        }
    }

    fn move_from(&mut self, position: &ItemPosition, delta: &WorldPoint) {
        match (&mut self.path, position) {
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

    fn swap_position(&mut self, position: &mut ItemPosition) {
        use std::mem::swap;
        match (&mut self.path, position) {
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
        match &mut self.path {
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
        let fallback = Coordinate::from_float(2.6);
        let width = camera
            .zoom
            .screen_length(self.width.as_ref().unwrap_or(&fallback))
            .clamp(0.25, 100_000.0);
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
