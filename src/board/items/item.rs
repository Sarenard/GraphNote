use egui::{Painter, Pos2, Rect, Vec2};

use super::{
    Drawing, FilledRegion, ImageBlock, ItemGeometry, NoteKind, TextNote,
    cutout::{CutPreview, ErasePath, ErasedItem, paint_cutouts},
    transform::{Placement, TransformedItem},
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
    Transformed(TransformedItem),
    Erased(ErasedItem),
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
            Self::Grouped { item, .. } => item.content(),
            Self::Transformed(item) => item.item.content(),
            Self::Erased(item) => item.item.content(),
            item => item,
        }
    }

    pub fn content_mut(&mut self) -> &mut Self {
        match self {
            Self::Grouped { item, .. } => item.content_mut(),
            Self::Transformed(item) => {
                item.clear_bounds();
                item.item.content_mut()
            }
            Self::Erased(item) => item.item.content_mut(),
            item => item,
        }
    }

    pub fn with_placement_of(self, existing: &Self) -> Self {
        let placed = match existing.ungrouped() {
            Self::Transformed(item) => {
                Self::Transformed(TransformedItem::new(self, item.placement.clone()))
            }
            Self::Erased(item) => Self::Erased(item.with_item(self.with_placement_of(&item.item))),
            _ => self,
        };
        placed.with_group(existing.group_id())
    }

    fn ungrouped(&self) -> &Self {
        match self {
            Self::Grouped { item, .. } => item,
            item => item,
        }
    }

    fn placement_item(&self) -> &Self {
        match self.ungrouped() {
            Self::Erased(item) => &item.item,
            item => item,
        }
    }

    pub(crate) fn add_cutouts(self, cuts: Vec<ErasePath>) -> Self {
        match self {
            Self::Grouped { id, item } => item.add_cutouts(cuts).with_group(Some(id)),
            Self::Erased(mut item) => {
                item.add(cuts);
                Self::Erased(item)
            }
            item => Self::Erased(ErasedItem::new(item, cuts)),
        }
    }

    pub(crate) fn erase_parts(&self, cuts: Vec<ErasePath>, painter: &Painter) -> Vec<Self> {
        let group = self.group_id();
        let Self::Erased(erased) = self.ungrouped().clone().add_cutouts(cuts) else {
            unreachable!("objet masqué");
        };
        erased.split(painter, group)
    }

    pub(crate) fn batch_drawing(&self) -> Option<&Drawing> {
        match self.ungrouped() {
            Self::Drawing(drawing) => Some(drawing),
            _ => None,
        }
    }

    pub fn transformed(&self, pivot: &WorldPoint, angle: f64, scale: f64) -> Option<Self> {
        let placement = self.next_placement(pivot, angle, scale)?;
        let placed = Self::Transformed(TransformedItem::new(self.content().clone(), placement));
        let placed = if let Self::Erased(original) = self.ungrouped() {
            let mut item = original.with_item(placed);
            item.transform_cuts(original, angle, scale);
            Self::Erased(item)
        } else {
            placed
        };
        Some(placed.with_group(self.group_id()))
    }

    pub(crate) fn next_placement(
        &self,
        pivot: &WorldPoint,
        angle: f64,
        scale: f64,
    ) -> Option<Placement> {
        TransformedItem::next_placement(self.placement_item(), pivot, angle, scale)
    }

    pub(crate) fn update_placement(
        &mut self,
        original: &Self,
        placement: Placement,
        angle: f64,
        scale: f64,
    ) {
        match self {
            Self::Grouped { item, .. } => {
                item.update_placement(original.ungrouped(), placement, angle, scale)
            }
            Self::Erased(item) => {
                let Self::Erased(original) = original else {
                    unreachable!("masque d’origine")
                };
                item.item
                    .update_placement(&original.item, placement, angle, scale);
                item.transform_cuts(original, angle, scale);
            }
            Self::Transformed(item) => {
                item.placement = placement;
                item.clear_bounds();
            }
            _ => unreachable!("objet en cours de transformation"),
        }
    }

    pub fn is_valid(&self) -> bool {
        match self {
            Self::Note(note) => {
                !note.source.trim().is_empty()
                    && note.style.is_valid()
                    && (note.kind != NoteKind::Latex
                        || note.source.chars().count() <= crate::board::formula::MAX_SOURCE_CHARS)
            }
            Self::Drawing(drawing) => drawing.is_valid(),
            Self::Fill(fill) => fill.is_valid(),
            Self::Image(image) => image.is_valid(),
            Self::Grouped { id, item } => *id != 0 && item.group_id().is_none() && item.is_valid(),
            Self::Transformed(item) => item.is_valid(),
            Self::Erased(item) => item.is_valid(),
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
            Self::Note(note) => ItemGeometry::card(note.paint(painter, camera, viewport, palette)),
            Self::Drawing(drawing) => drawing.paint(painter, camera, viewport, palette.ink),
            Self::Fill(fill) => fill.paint(painter, camera, viewport),
            Self::Image(image) => image.paint(painter, camera, viewport),
            Self::Link(link) => ItemGeometry::card(link.paint(painter, camera, viewport, palette)),
            Self::Grouped { item, .. } => item.paint(painter, camera, viewport, palette),
            Self::Transformed(item) => item.paint(painter, camera, viewport, palette),
            Self::Erased(item) => item.paint(painter, camera, viewport, palette, None),
        }
    }

    pub(crate) fn paint_with_cutouts(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
        cutouts: Option<&CutPreview>,
    ) -> ItemGeometry {
        if cutouts.is_none() {
            return self.paint(painter, camera, viewport, palette);
        }
        match self {
            Self::Grouped { item, .. } => {
                item.paint_with_cutouts(painter, camera, viewport, palette, cutouts)
            }
            Self::Erased(item) => item.paint(painter, camera, viewport, palette, cutouts),
            item => paint_cutouts(painter, None, cutouts, None, || {
                item.paint(painter, camera, viewport, palette)
            }),
        }
    }

    pub fn clear_preview(&mut self) {
        match self {
            Self::Note(note) => note.clear_preview(),
            Self::Fill(fill) => fill.clear_preview(),
            Self::Grouped { item, .. } => item.clear_preview(),
            Self::Erased(item) => item.clear_preview(),
            Self::Transformed(item) => {
                item.clear_bounds();
                item.item.clear_preview();
            }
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
            Self::Transformed(item) => item.visibility_bounds(),
            Self::Erased(item) => item
                .fragment_bounds()
                .or_else(|| item.item.visibility_bounds()),
        }
    }

    pub fn selection_bounds(
        &self,
        geometry: Option<&ItemGeometry>,
        camera: &Camera,
        viewport: Rect,
    ) -> Rect {
        let bounds = geometry.map_or(Rect::NOTHING, |geometry| geometry.bounds);
        match self {
            Self::Grouped { item, .. } => item.selection_bounds(geometry, camera, viewport),
            Self::Transformed(item) => item.selection_bounds(geometry, camera, viewport),
            Self::Erased(item) => item.fragment_bounds().map_or_else(
                || item.item.selection_bounds(geometry, camera, viewport),
                |world| {
                    let project = camera.projector(viewport);
                    Rect::from_min_max(project.project(&world.min), project.project(&world.max))
                },
            ),
            Self::Drawing(drawing) => drawing.selection_bounds(camera, viewport).union(bounds),
            _ if bounds.is_negative() || matches!(self, Self::Image(_) | Self::Fill(_)) => {
                self.visibility_bounds().map_or(Rect::NOTHING, |world| {
                    let projector = camera.projector(viewport);
                    Rect::from_min_max(projector.project(&world.min), projector.project(&world.max))
                })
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
            Self::Transformed(item) => ItemPosition::Point(item.placement.position.clone()),
            Self::Erased(item) => item.item.position(),
        }
    }

    pub(crate) fn resize_frame(&self, camera: &Camera, viewport: Rect) -> Option<ResizeFrame> {
        if matches!(self.ungrouped(), Self::Erased(item) if item.fragment_bounds().is_some()) {
            return None;
        }
        let (origin, zoom, size, rotation) = match self.content() {
            Self::Note(note) => (note.position.clone(), note.scale, note.layout_size()?, 0.0),
            Self::Image(image) => (
                image.corners()[0].clone(),
                image.scale,
                [f64::from(image.size.x), f64::from(image.size.y)],
                f64::from(image.rotation.to_radians()),
            ),
            _ => return None,
        };
        let transformed = match self.placement_item() {
            Self::Transformed(item) => Some(item),
            _ => None,
        };
        let (angle, scale) = transformed.map_or((rotation, 1.0), |item| {
            (rotation + item.placement.angle, item.placement.scale)
        });
        let screen_unit = camera.zoom.units_on_screen(zoom, scale);
        if !screen_unit.is_finite() || screen_unit <= 0.0 {
            return None;
        }
        let to_world = |point: WorldPoint| match transformed {
            Some(item) => item.to_world(&point),
            None => point,
        };
        let projector = camera.projector(viewport);
        let [width, height] = size;
        let (sin, cos) = rotation.sin_cos();
        let edge_points = [
            [width, height],
            [width, height * 0.5],
            [width * 0.5, height],
        ]
        .map(|[x, y]| {
            let offset = zoom.world_delta_units([x * cos - y * sin, x * sin + y * cos]);
            projector.project(&to_world(origin.offset(&offset)))
        });
        Some(ResizeFrame {
            edge_points,
            pivot: to_world(origin),
            size,
            screen_unit,
            angle,
        })
    }

    pub(crate) fn resized_edge(&self, axis: usize, size: f64) -> Self {
        let mut item = self.clone();
        match item.content_mut() {
            Self::Note(note) => {
                let size = size.clamp(f64::from(note.style.min_side()), f64::from(f32::MAX)) as f32;
                if axis == 0 {
                    note.style.min_width = size;
                    note.style.wrap_to_width = true;
                } else {
                    note.style.min_height = size;
                }
            }
            Self::Image(image) => image.resize_edge(axis, size),
            _ => unreachable!("objet redimensionnable"),
        }
        item
    }

    pub fn anchor(&self) -> &WorldPoint {
        match self {
            Self::Note(note) => &note.position,
            Self::Link(link) => &link.position,
            Self::Image(image) => &image.position,
            Self::Fill(fill) => &fill.position,
            Self::Drawing(drawing) => drawing.anchor(),
            Self::Grouped { item, .. } => item.anchor(),
            Self::Transformed(item) => &item.placement.position,
            Self::Erased(item) => item.item.anchor(),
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
            (Self::Erased(item), position) => item.item.move_from(position, delta),
            (Self::Transformed(item), ItemPosition::Point(point)) => {
                item.placement.position = point.offset(delta);
            }
            _ => unreachable!("position d’un autre type d’objet"),
        }
    }

    pub(crate) fn move_by(&mut self, delta: &WorldPoint) {
        match self {
            Self::Note(note) => note.position = note.position.offset(delta),
            Self::Link(link) => link.position = link.position.offset(delta),
            Self::Fill(fill) => fill.position = fill.position.offset(delta),
            Self::Image(image) => image.position = image.position.offset(delta),
            Self::Drawing(drawing) => drawing.move_by(delta),
            Self::Grouped { item, .. } => item.move_by(delta),
            Self::Transformed(item) => {
                item.placement.position = item.placement.position.offset(delta);
            }
            Self::Erased(item) => item.item.move_by(delta),
        }
    }

    pub(crate) fn accepts_position(&self, position: &ItemPosition) -> bool {
        match self {
            Self::Grouped { item, .. } => item.accepts_position(position),
            Self::Erased(item) => item.item.accepts_position(position),
            Self::Drawing(drawing) => match position {
                ItemPosition::Stroke(points) => !drawing.is_arrow() && !points.is_empty(),
                ItemPosition::Arrow(..) => drawing.is_arrow(),
                ItemPosition::Point(_) => false,
            },
            _ => matches!(position, ItemPosition::Point(_)),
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
            (Self::Erased(item), position) => item.item.swap_position(position),
            (Self::Transformed(item), ItemPosition::Point(point)) => {
                swap(&mut item.placement.position, point)
            }
            _ => unreachable!("position d’un autre type d’objet"),
        }
    }
}

pub(crate) struct ResizeFrame {
    pub edge_points: [Pos2; 3],
    pub pivot: WorldPoint,
    pub size: [f64; 2],
    pub screen_unit: f64,
    pub angle: f64,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub enum ItemPosition {
    Point(WorldPoint),
    Stroke(Vec<WorldPoint>),
    Arrow(WorldPoint, WorldPoint),
}
