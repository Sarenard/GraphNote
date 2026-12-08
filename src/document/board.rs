use egui::{Painter, Rect};
use serde::{Deserialize, Serialize};

use crate::{
    app::theme::Palette,
    board::{
        camera::{Background, Camera},
        coordinates::{Coordinate, WorldBounds, WorldPoint},
        items::{Item, ItemGeometry, ItemPosition},
    },
};

use super::{CanvasId, Waypoint, visibility::VisibilityIndex};

#[derive(Default, Deserialize, Serialize)]
pub struct Board {
    pub name: String,
    pub(super) parent: Option<CanvasId>,
    pub camera: Camera,
    #[serde(default, skip_serializing_if = "Background::is_grid")]
    pub background: Background,
    pub(super) items: Vec<Item>,
    pub waypoints: Vec<Waypoint>,
    #[serde(skip)]
    pub(super) visibility: VisibilityIndex,
}

impl Board {
    pub(super) fn snapshot(&self) -> Self {
        Self {
            name: self.name.clone(),
            parent: self.parent,
            camera: self.camera.clone(),
            background: self.background,
            items: self
                .items
                .iter()
                .cloned()
                .map(|mut item| {
                    item.clear_preview();
                    item
                })
                .collect(),
            waypoints: self.waypoints.clone(),
            visibility: VisibilityIndex::default(),
        }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn last_group_id(&self) -> u64 {
        self.items
            .iter()
            .filter_map(Item::group_id)
            .max()
            .unwrap_or_default()
    }

    pub(crate) fn swap_items(&mut self, entries: &mut [(usize, Item)]) {
        for (index, item) in entries {
            std::mem::swap(&mut self.items[*index], item);
            self.visibility.item_changed(*index);
        }
    }

    pub fn items_overlapping(&mut self, area: Rect, camera: &Camera, viewport: Rect) -> Vec<usize> {
        let bounds = WorldBounds {
            min: camera.to_world(area.min, viewport),
            max: camera.to_world(area.max, viewport),
        };
        self.visibility
            .visible(&self.items, &bounds, &Coordinate::ZERO)
    }

    pub fn move_items(&mut self, origins: &[(usize, ItemPosition)], delta: &WorldPoint) {
        for (index, position) in origins {
            self.items[*index].move_from(position, delta);
            self.visibility.item_changed(*index);
        }
    }

    pub fn swap_item_positions(&mut self, positions: &mut [(usize, ItemPosition)]) {
        for (index, position) in positions {
            self.items[*index].swap_position(position);
            self.visibility.item_changed(*index);
        }
    }

    pub fn paint_items(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
        hidden: impl Fn(usize) -> bool,
    ) -> Vec<(usize, ItemGeometry)> {
        let pixel = painter.pixels_per_point().recip();
        let margin = viewport.expand(pixel);
        let area = WorldBounds {
            min: camera.to_world(margin.min, viewport),
            max: camera.to_world(margin.max, viewport),
        };
        let pixel = camera.zoom.world_length(pixel);
        let visible = self.visibility.visible(&self.items, &area, &pixel);
        let is_fill = |index: &usize| matches!(self.items[*index].content(), Item::Fill(_));
        let fill_count = visible.iter().filter(|index| is_fill(index)).count();
        let mut visible = visible;
        if fill_count != 0 {
            visible.sort_by_key(|index| !is_fill(index));
        }
        let mut geometry: Vec<_> = visible
            .into_iter()
            .filter(|&index| !hidden(index))
            .map(|index| {
                let new_layout =
                    matches!(self.items[index].content(), Item::Note(note) if !note.has_layout());
                let geometry = self.items[index].paint(painter, camera, viewport, palette);
                if new_layout {
                    self.visibility.item_changed(index);
                }
                (index, geometry)
            })
            .filter(|(_, geometry)| viewport.intersects(geometry.bounds))
            .collect();
        if fill_count != 0 {
            geometry.sort_unstable_by_key(|(index, _)| *index);
        }
        geometry
    }
}
