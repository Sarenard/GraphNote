mod brush;
mod drawing;
mod geometry;
mod note;

pub use drawing::{Drawing, DrawingPath};
pub use geometry::ItemGeometry;
pub use note::{Alignment, NoteKind, NoteStyle, TextNote};

use egui::{Painter, Rect};

use self::geometry::ShapeHit;
use super::{camera::Camera, coordinates::WorldPoint, link::LinkBlock};
use crate::app::theme::Palette;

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
            note.clear_preview();
        }
    }

    pub fn selection_bounds(
        &self,
        geometry: &ItemGeometry,
        camera: &Camera,
        viewport: Rect,
    ) -> Rect {
        match self {
            Self::Drawing(drawing) => drawing
                .selection_bounds(camera, viewport)
                .union(geometry.bounds),
            _ => geometry.bounds,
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
