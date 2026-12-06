use eframe::egui::{self, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

use crate::{app::Palette, canvas::Camera, formula::LatexNote, links::LinkBlock};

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
    pub position: Pos2,
    pub source: String,
    pub kind: NoteKind,
    #[serde(default, skip_serializing_if = "NoteStyle::is_default")]
    pub style: NoteStyle,
    #[serde(skip)]
    formula: Option<(Color32, Result<LatexNote, String>)>,
}

impl PartialEq for TextNote {
    fn eq(&self, other: &Self) -> bool {
        self.position == other.position
            && self.source == other.source
            && self.kind == other.kind
            && self.style == other.style
    }
}

impl TextNote {
    pub fn new(position: Pos2, source: String, kind: NoteKind) -> Self {
        Self {
            position,
            source,
            kind,
            style: NoteStyle::default(),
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
        camera: Camera,
        viewport: Rect,
        palette: Palette,
    ) -> Rect {
        let start = camera.to_screen(self.position, viewport);
        let padding = 14.0 * camera.zoom;
        let ink = self.style.color.unwrap_or(palette.ink);
        let minimum =
            Vec2::new(self.style.min_width.into(), self.style.min_height.into()) * camera.zoom;
        let card = |content: Vec2| {
            Rect::from_min_size(start, (content + Vec2::splat(2.0 * padding)).max(minimum))
        };
        let horizontal = self.style.horizontal.fraction();
        let vertical = self.style.vertical.fraction();
        let content_origin = |bounds: Rect, size: Vec2| {
            let extra = bounds.size() - size - Vec2::splat(2.0 * padding);
            start + Vec2::new(padding + extra.x * horizontal, padding + extra.y * vertical)
        };
        let font = FontId::proportional(f32::from(self.style.font_size) * camera.zoom);
        let wrap = 512.0_f32.max(f32::from(self.style.min_width) - 28.0) * camera.zoom;
        if self.kind == NoteKind::Latex {
            if self
                .formula
                .as_ref()
                .is_none_or(|(cached_ink, _)| *cached_ink != ink)
            {
                let _ = self.prepare_formula(painter.ctx(), palette.ink);
            }
            if let Some((_, Ok(formula))) = &self.formula {
                let layout = formula.layout(painter, font, ink, wrap);
                let size = layout.size;
                let bounds = card(size);
                if viewport.intersects(bounds) {
                    paint_card(painter, bounds, palette);
                    layout.paint(painter, content_origin(bounds, size), horizontal, ink);
                }
                return bounds;
            }
        }

        let mut job = egui::text::LayoutJob::simple(self.source.clone(), font, ink, wrap);
        job.halign = self.style.horizontal.horizontal();
        let text = painter.layout_job(job);
        let bounds = card(text.size());
        if viewport.intersects(bounds) {
            paint_card(painter, bounds, palette);
            let origin = content_origin(bounds, text.size()) - text.rect.min.to_vec2();
            painter.galley(origin, text, ink);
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
        let finite = |point: &Pos2| point.x.is_finite() && point.y.is_finite();
        match self {
            Self::Note(note) => {
                finite(&note.position)
                    && !note.source.trim().is_empty()
                    && note.style.is_valid()
                    && (note.kind != NoteKind::Latex || note.source.chars().count() <= 4096)
            }
            Self::Drawing(drawing) => drawing.is_valid(),
            Self::Link(link) => {
                finite(&link.position)
                    && !link.label.trim().is_empty()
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
        camera: Camera,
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
            Self::Note(note) => ItemPosition::Point(note.position),
            Self::Link(link) => ItemPosition::Point(link.position),
            Self::Drawing(drawing) => drawing.position(),
        }
    }

    pub fn move_from(&mut self, origin: &ItemPosition, delta: Vec2) {
        match (self, origin) {
            (Self::Note(note), ItemPosition::Point(point)) => note.position = *point + delta,
            (Self::Link(link), ItemPosition::Point(point)) => link.position = *point + delta,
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
    Point(Pos2),
    Stroke(Vec<Pos2>),
    Arrow(Pos2, Pos2),
}

impl ItemPosition {
    pub fn anchor(&self) -> Pos2 {
        match self {
            Self::Point(point) | Self::Arrow(point, _) => *point,
            Self::Stroke(points) => points[0],
        }
    }
}

pub struct ItemGeometry {
    pub bounds: Rect,
    shape: ShapeHit,
}

enum ShapeHit {
    Card,
    Path { points: Vec<Pos2>, width: f32 },
}

impl ItemGeometry {
    fn path(points: Vec<Pos2>, width: f32) -> Self {
        let bounds = Rect::from_points(&points).expand(width * 0.5);
        Self {
            bounds,
            shape: ShapeHit::Path { points, width },
        }
    }

    pub fn contains(&self, position: Pos2) -> bool {
        match &self.shape {
            ShapeHit::Card => self.bounds.contains(position),
            ShapeHit::Path { points, width } => {
                let tolerance = 5.0 + width * 0.5;
                self.bounds.expand(5.0).contains(position)
                    && match points.as_slice() {
                        [single] => single.distance(position) <= tolerance,
                        _ => points.windows(2).any(|segment| {
                            let [start, end] = [segment[0], segment[1]];
                            let line = end - start;
                            let t = if line == Vec2::ZERO {
                                0.0
                            } else {
                                ((position - start).dot(line) / line.length_sq()).clamp(0.0, 1.0)
                            };
                            position.distance(start + line * t) <= tolerance
                        }),
                    }
            }
        }
    }

    pub fn intersects(&self, area: Rect) -> bool {
        if !self.bounds.intersects(area) {
            return false;
        }
        match &self.shape {
            ShapeHit::Card => true,
            ShapeHit::Path { points, width } => {
                let area = area.expand(width * 0.5);
                match points.as_slice() {
                    [single] => area.contains(*single),
                    _ => points.windows(2).any(|segment| {
                        let [start, end] = [segment[0], segment[1]];
                        area.intersects(Rect::from_two_pos(start, end))
                            && (start == end
                                || area.intersects_ray(start, (end - start).normalized()))
                    }),
                }
            }
        }
    }
}

#[derive(PartialEq, serde::Deserialize, serde::Serialize)]
pub enum DrawingPath {
    Freehand(Vec<Pos2>),
    Arrow { start: Pos2, end: Pos2 },
}

#[derive(PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "SavedDrawing")]
pub struct Drawing {
    pub path: DrawingPath,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Color32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum SavedDrawing {
    Styled {
        path: DrawingPath,
        #[serde(default)]
        color: Option<Color32>,
        #[serde(default)]
        width: Option<f32>,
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
        if self
            .width
            .is_some_and(|width| !width.is_finite() || width <= 0.0)
        {
            return false;
        }
        let finite = |point: &Pos2| point.x.is_finite() && point.y.is_finite();
        match &self.path {
            DrawingPath::Freehand(points) => !points.is_empty() && points.iter().all(finite),
            DrawingPath::Arrow { start, end } => finite(start) && finite(end),
        }
    }

    fn position(&self) -> ItemPosition {
        match &self.path {
            DrawingPath::Freehand(points) => ItemPosition::Stroke(points.clone()),
            DrawingPath::Arrow { start, end } => ItemPosition::Arrow(*start, *end),
        }
    }

    fn move_from(&mut self, position: &ItemPosition, delta: Vec2) {
        match (&mut self.path, position) {
            (DrawingPath::Freehand(points), ItemPosition::Stroke(original)) => {
                for (point, &start) in points.iter_mut().zip(original) {
                    *point = start + delta;
                }
            }
            (DrawingPath::Arrow { start, end }, ItemPosition::Arrow(from, to)) => {
                *start = *from + delta;
                *end = *to + delta;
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
    pub fn extend(&mut self, point: Pos2, zoom: f32) {
        match &mut self.path {
            DrawingPath::Freehand(points) => {
                if points
                    .last()
                    .is_none_or(|last| last.distance(point) * zoom >= 0.75)
                {
                    points.push(point);
                }
            }
            DrawingPath::Arrow { end, .. } => *end = point,
        }
    }

    pub fn is_visible(&self, zoom: f32) -> bool {
        match &self.path {
            DrawingPath::Freehand(points) => !points.is_empty(),
            DrawingPath::Arrow { start, end } => start.distance(*end) * zoom >= 5.0,
        }
    }

    pub fn paint(
        &self,
        painter: &Painter,
        camera: Camera,
        viewport: Rect,
        ink: Color32,
    ) -> ItemGeometry {
        let ink = self.color.unwrap_or(ink);
        let stroke = Stroke::new((self.width.unwrap_or(2.6) * camera.zoom).max(0.25), ink);
        let screen = |point| camera.to_screen(point, viewport);
        let points = match &self.path {
            DrawingPath::Freehand(points) => {
                let path: Vec<_> = points.iter().copied().map(screen).collect();
                match path.as_slice() {
                    [] => {}
                    [single] => {
                        painter.circle_filled(*single, stroke.width * 0.5, ink);
                    }
                    _ => {
                        if viewport.intersects(Rect::from_points(&path).expand(stroke.width * 0.5))
                        {
                            painter.add(Shape::line(path.clone(), stroke));
                        }
                    }
                }
                path
            }
            DrawingPath::Arrow { start, end } => {
                let [start, tip, left, right] =
                    arrow_points(screen(*start), screen(*end), camera.zoom);
                painter.line_segment([start, tip], stroke);
                painter.add(Shape::line(vec![left, tip, right], stroke));
                vec![start, tip, left, tip, right]
            }
        };
        ItemGeometry::path(points, stroke.width)
    }
}

fn arrow_points(start: Pos2, tip: Pos2, zoom: f32) -> [Pos2; 4] {
    let line = tip - start;
    let direction = line.normalized();
    let wing = (14.0 * zoom).min(line.length() * 0.45);
    let base = tip - direction * wing;
    let offset = direction.rot90() * (wing * 0.55);
    [start, tip, base + offset, base - offset]
}
