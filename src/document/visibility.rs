use std::{collections::HashSet, sync::Arc};

use crate::board::{
    coordinates::{Coordinate, WorldBounds},
    items::Item,
};

const LEAF_SIZE: usize = 16;
const MIN_REBUILD_THRESHOLD: usize = 128;

#[derive(Default)]
pub(super) struct VisibilityIndex {
    indexed: Option<Box<IndexedScene>>,
    modified: HashSet<usize>,
    paint_query: Option<PaintQuery>,
}

struct PaintQuery {
    area: WorldBounds,
    pixel: Coordinate,
    len: usize,
    order: Arc<Vec<usize>>,
    has_fills: bool,
}

impl VisibilityIndex {
    pub(super) fn invalidate(&mut self) {
        self.indexed = None;
        self.modified.clear();
        self.paint_query = None;
    }

    pub(super) fn item_changed(&mut self, index: usize) {
        self.paint_query = None;
        if self.indexed.as_ref().is_some_and(|scene| index < scene.len) {
            self.modified.insert(index);
        }
    }

    pub(super) fn paint_order(
        &mut self,
        items: &[Item],
        area: WorldBounds,
        pixel: Coordinate,
    ) -> (Arc<Vec<usize>>, bool) {
        if let Some(query) = &self.paint_query
            && query.len == items.len()
            && query.area == area
            && query.pixel == pixel
        {
            return (Arc::clone(&query.order), query.has_fills);
        }
        let is_fill = |index: &usize| matches!(items[*index].content(), Item::Fill(_));
        let mut order = self.visible(items, &area, &pixel);
        let has_fills = order.iter().any(is_fill);
        if has_fills {
            order.sort_by_key(|index| !is_fill(index));
        }
        let order = Arc::new(order);
        self.paint_query = Some(PaintQuery {
            area,
            pixel,
            len: items.len(),
            order: Arc::clone(&order),
            has_fills,
        });
        (order, has_fills)
    }

    pub(super) fn visible(
        &mut self,
        items: &[Item],
        area: &WorldBounds,
        pixel: &Coordinate,
    ) -> Vec<usize> {
        if self.indexed.as_ref().is_none_or(|scene| {
            items.len() < scene.len
                || items.len() - scene.len + self.modified.len()
                    > MIN_REBUILD_THRESHOLD.max(scene.len / 16)
        }) {
            self.indexed = Some(Box::new(IndexedScene::new(items)));
            self.modified.clear();
        }
        let scene = self
            .indexed
            .as_ref()
            .expect("index de visibilité initialisé");
        let mut visible = Vec::new();
        if let Some(tree) = &scene.tree {
            tree.query(
                &scene.entries,
                area,
                pixel,
                &self.modified,
                &mut visible,
                false,
            );
        }

        // Recheck edits in place and new tail items while the tree remains reusable.
        visible.extend(
            self.modified
                .iter()
                .copied()
                .chain(scene.len..items.len())
                .filter(|&index| {
                    items[index]
                        .visibility_bounds()
                        .is_some_and(|bounds| bounds.intersects(area) && bounds.extent() >= *pixel)
                }),
        );
        visible.sort_unstable();
        visible
    }
}

struct IndexedScene {
    len: usize,
    entries: Vec<Entry>,
    tree: Option<Node>,
}

impl IndexedScene {
    fn new(items: &[Item]) -> Self {
        let mut entries: Vec<_> = items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let bounds = item.visibility_bounds()?;
                Some(Entry {
                    index,
                    extent: bounds.extent(),
                    bounds,
                })
            })
            .collect();
        let tree = (!entries.is_empty()).then(|| Node::build(&mut entries, false));
        Self {
            len: items.len(),
            entries,
            tree,
        }
    }
}

struct Entry {
    index: usize,
    bounds: WorldBounds,
    extent: Coordinate,
}

struct Node {
    bounds: WorldBounds,
    max_extent: Coordinate,
    min_extent: Coordinate,
    split: Option<Split>,
}

struct Split {
    middle: usize,
    low: Box<Node>,
    high: Box<Node>,
}

impl Node {
    fn build(entries: &mut [Entry], vertical: bool) -> Self {
        if entries.len() <= LEAF_SIZE {
            let mut bounds = entries[0].bounds.clone();
            let mut max_extent = &entries[0].extent;
            let mut min_extent = max_extent;
            for entry in &entries[1..] {
                bounds.include(&entry.bounds);
                max_extent = max_extent.max(&entry.extent);
                min_extent = min_extent.min(&entry.extent);
            }
            return Self {
                bounds,
                max_extent: max_extent.clone(),
                min_extent: min_extent.clone(),
                split: None,
            };
        }

        let middle = entries.len() / 2;
        entries.select_nth_unstable_by(middle, |first, second| {
            if vertical {
                first.bounds.min.y.cmp(&second.bounds.min.y)
            } else {
                first.bounds.min.x.cmp(&second.bounds.min.x)
            }
            .then_with(|| first.index.cmp(&second.index))
        });
        let (low, high) = entries.split_at_mut(middle);
        let low = Box::new(Self::build(low, !vertical));
        let high = Box::new(Self::build(high, !vertical));
        let mut bounds = low.bounds.clone();
        bounds.include(&high.bounds);
        let max_extent = (&low.max_extent).max(&high.max_extent).clone();
        let min_extent = (&low.min_extent).min(&high.min_extent).clone();
        Self {
            bounds,
            max_extent,
            min_extent,
            split: Some(Split { middle, low, high }),
        }
    }

    fn query(
        &self,
        entries: &[Entry],
        area: &WorldBounds,
        pixel: &Coordinate,
        modified: &HashSet<usize>,
        found: &mut Vec<usize>,
        inside: bool,
    ) {
        if self.max_extent < *pixel || (!inside && !self.bounds.intersects(area)) {
            return;
        }
        let inside = inside || area.contains(&self.bounds);
        if inside && self.min_extent >= *pixel {
            if modified.is_empty() {
                found.extend(entries.iter().map(|entry| entry.index));
            } else {
                found.extend(
                    entries
                        .iter()
                        .map(|entry| entry.index)
                        .filter(|index| !modified.contains(index)),
                );
            }
            return;
        }
        if let Some(split) = &self.split {
            let (low, high) = entries.split_at(split.middle);
            split.low.query(low, area, pixel, modified, found, inside);
            split.high.query(high, area, pixel, modified, found, inside);
        } else {
            found.extend(
                entries
                    .iter()
                    .filter(|entry| {
                        entry.extent >= *pixel
                            && (inside || entry.bounds.intersects(area))
                            && !modified.contains(&entry.index)
                    })
                    .map(|entry| entry.index),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{
        coordinates::WorldPoint,
        items::{Drawing, DrawingPath},
    };

    fn dot(x: f64, width: f64) -> Item {
        let mut drawing = Drawing::new(
            DrawingPath::Freehand(vec![WorldPoint::from_units(x, 0.0)]),
            None,
        );
        drawing.set_width(Coordinate::from_float(width));
        Item::Drawing(drawing)
    }

    #[test]
    fn paint_order_is_reused_and_refreshed_after_edits_or_view_changes() {
        let mut items = vec![dot(0.0, 2.0), dot(500.0, 2.0)];
        let area = WorldBounds {
            min: WorldPoint::from_units(-10.0, -10.0),
            max: WorldPoint::from_units(10.0, 10.0),
        };
        let mut index = VisibilityIndex::default();
        let one = Coordinate::from_float(1.0);
        let (first, _) = index.paint_order(&items, area.clone(), one.clone());
        let (same, _) = index.paint_order(&items, area.clone(), one.clone());
        assert!(Arc::ptr_eq(&first, &same));
        assert_eq!(*first, [0]);

        items[1] = dot(2.0, 2.0);
        index.item_changed(1);
        let (edited, _) = index.paint_order(&items, area.clone(), one.clone());
        assert_eq!(*edited, [0, 1]);
        items.push(dot(-2.0, 2.0));
        let (appended, _) = index.paint_order(&items, area.clone(), one);
        assert_eq!(*appended, [0, 1, 2]);
        let (zoomed, _) = index.paint_order(&items, area, Coordinate::from_float(3.0));
        assert!(zoomed.is_empty());
    }

    #[test]
    fn visibility_keeps_paint_order_and_accounts_for_edits_and_physical_pixels() {
        let mut items = vec![dot(4.0, 2.0), dot(8.0, 0.75), dot(200.0, 2.0)];
        items.extend((0..40).map(|index| dot(10_000.0 - f64::from(index), 2.0)));
        let area = WorldBounds {
            min: WorldPoint::from_units(-10.0, -10.0),
            max: WorldPoint::from_units(10.0, 10.0),
        };
        let mut index = VisibilityIndex::default();
        let one = Coordinate::from_float(1.0);
        let half = Coordinate::from_float(0.5);
        assert_eq!(index.visible(&items, &area, &one), [0]);
        assert_eq!(index.visible(&items, &area, &half), [0, 1]);
        items[2] = dot(2.0, 2.0);
        index.item_changed(2);
        items[0] = dot(300.0, 2.0);
        index.item_changed(0);
        items.push(dot(-4.0, 2.0));
        assert_eq!(index.visible(&items, &area, &one), [2, items.len() - 1]);
        items.remove(0);
        index.invalidate();
        assert_eq!(index.visible(&items, &area, &one), [1, items.len() - 1]);
    }
}
