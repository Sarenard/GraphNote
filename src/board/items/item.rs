use egui::{Painter, Rect, Vec2};

use super::{
    Drawing, FilledRegion, ImageBlock, ItemGeometry, NoteKind, TextNote, geometry::ShapeHit,
};
use crate::app::theme::Palette;
use crate::board::{
    camera::{Camera, Zoom},
    coordinates::{WorldBounds, WorldPoint},
    link::LinkBlock,
};

#[derive(Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Item {
    Note(TextNote),
    Drawing(Drawing),
    Fill(FilledRegion),
    Link(LinkBlock),
    Image(ImageBlock),
    Grouped { id: u64, item: Box<Item> },
}

impl Item {
    pub fn group_id(&self) -> Option<u64> {
        match self {
            Self::Grouped { id, .. } => Some(*id),
            _ => None,
        }
    }

    pub fn with_group(self, id: Option<u64>) -> Self {
        let item = match self {
            Self::Grouped { item, .. } => *item,
            item => item,
        };
        match id {
            Some(id) => Self::Grouped {
                id,
                item: Box::new(item),
            },
            None => item,
        }
    }

    pub fn content(&self) -> &Self {
        match self {
            Self::Grouped { item, .. } => item,
            item => item,
        }
    }

    pub fn content_mut(&mut self) -> &mut Self {
        match self {
            Self::Grouped { item, .. } => item,
            item => item,
        }
    }

    pub fn with_placement_of(self, existing: &Self) -> Self {
        self.with_group(existing.group_id())
    }

    pub fn is_valid(&self) -> bool {
        match self {
            Self::Note(note) => {
                !note.source.trim().is_empty()
                    && note.style.is_valid()
                    && (note.kind != NoteKind::Latex || note.source.chars().count() <= 4096)
            }
            Self::Drawing(drawing) => drawing.is_valid(),
            Self::Fill(fill) => fill.is_valid(),
            Self::Image(image) => image.is_valid(),
            Self::Grouped { id, item } => *id != 0 && item.group_id().is_none() && item.is_valid(),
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
            Self::Fill(fill) => fill.paint(painter, camera, viewport),
            Self::Image(image) => image.paint(painter, camera, viewport),
            Self::Link(link) => ItemGeometry {
                bounds: link.paint(painter, camera, viewport, palette),
                shape: ShapeHit::Card,
            },
            Self::Grouped { item, .. } => item.paint(painter, camera, viewport, palette),
        }
    }

    pub fn clear_preview(&mut self) {
        match self {
            Self::Note(note) => note.clear_preview(),
            Self::Fill(fill) => fill.clear_preview(),
            Self::Grouped { item, .. } => item.clear_preview(),
            Self::Drawing(_) | Self::Image(_) | Self::Link(_) => {}
        }
    }

    pub fn visibility_bounds(&self) -> Option<WorldBounds> {
        let card = |position: &WorldPoint, scale: Zoom, size: Vec2| WorldBounds {
            min: position.clone(),
            max: position.offset(&scale.world_delta(size)),
        };
        match self {
            Self::Drawing(drawing) => drawing.visibility_bounds(),
            Self::Fill(fill) => Some(fill.world_bounds()),
            Self::Note(note) => Some(note.visibility_bounds()),
            Self::Link(link) => Some(card(&link.position, link.scale, link.size_upper_bound())),
            Self::Image(image) => Some(image.world_bounds()),
            Self::Grouped { item, .. } => item.visibility_bounds(),
        }
    }

    pub fn selection_bounds(
        &self,
        geometry: Option<&ItemGeometry>,
        camera: &Camera,
        viewport: Rect,
    ) -> Rect {
        let anchor =
            |point: &WorldPoint| Rect::from_min_size(camera.to_screen(point, viewport), Vec2::ZERO);
        let bounds = geometry.map_or(Rect::NOTHING, |geometry| geometry.bounds);
        match self {
            Self::Grouped { item, .. } => item.selection_bounds(geometry, camera, viewport),
            Self::Drawing(drawing) => drawing.selection_bounds(camera, viewport).union(bounds),
            Self::Note(note) if bounds.is_negative() => anchor(&note.position),
            Self::Link(link) if bounds.is_negative() => anchor(&link.position),
            Self::Image(image) => {
                let world = image.world_bounds();
                Rect::from_min_max(
                    camera.to_screen(&world.min, viewport),
                    camera.to_screen(&world.max, viewport),
                )
            }
            Self::Fill(fill) => {
                let world = fill.world_bounds();
                Rect::from_min_max(
                    camera.to_screen(&world.min, viewport),
                    camera.to_screen(&world.max, viewport),
                )
            }
            _ => bounds,
        }
    }

    pub fn position(&self) -> ItemPosition {
        match self {
            Self::Note(note) => ItemPosition::Point(note.position.clone()),
            Self::Link(link) => ItemPosition::Point(link.position.clone()),
            Self::Image(image) => ItemPosition::Point(image.position.clone()),
            Self::Fill(fill) => ItemPosition::Point(fill.position.clone()),
            Self::Drawing(drawing) => drawing.position(),
            Self::Grouped { item, .. } => item.position(),
        }
    }

    pub fn move_from(&mut self, origin: &ItemPosition, delta: &WorldPoint) {
        match (self, origin) {
            (Self::Note(note), ItemPosition::Point(point)) => note.position = point.offset(delta),
            (Self::Link(link), ItemPosition::Point(point)) => link.position = point.offset(delta),
            (Self::Fill(fill), ItemPosition::Point(point)) => fill.position = point.offset(delta),
            (Self::Image(image), ItemPosition::Point(point)) => {
                image.position = point.offset(delta)
            }
            (Self::Drawing(drawing), position) => drawing.move_from(position, delta),
            (Self::Grouped { item, .. }, position) => item.move_from(position, delta),
            _ => unreachable!("position d’un autre type d’objet"),
        }
    }

    pub fn swap_position(&mut self, position: &mut ItemPosition) {
        use std::mem::swap;
        match (self, position) {
            (Self::Note(note), ItemPosition::Point(point)) => swap(&mut note.position, point),
            (Self::Link(link), ItemPosition::Point(point)) => swap(&mut link.position, point),
            (Self::Fill(fill), ItemPosition::Point(point)) => swap(&mut fill.position, point),
            (Self::Image(image), ItemPosition::Point(point)) => swap(&mut image.position, point),
            (Self::Drawing(drawing), position) => drawing.swap_position(position),
            (Self::Grouped { item, .. }, position) => item.swap_position(position),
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
