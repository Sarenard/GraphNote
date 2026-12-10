use std::io;

use crate::board::{
    camera::Zoom,
    coordinates::WorldPoint,
    items::{Item, ItemPosition, NoteDimensions},
    link::{CanvasTarget, LinkBlock},
};

use super::{Board, CanvasId, Document, Waypoint};

pub enum LinkDestination {
    New(String),
    Existing(CanvasTarget),
}

#[derive(Default)]
pub struct EditHistory {
    undo: Vec<Revision>,
    redo: Vec<Revision>,
}

struct Revision {
    canvas: CanvasId,
    change: Change,
}

enum Change {
    Items(ListEdit<Item>),
    ReplaceItems(Vec<(usize, Item)>),
    SpliceItems(Vec<ItemSplice>),
    Move(Vec<(usize, ItemPosition)>),
    ResizeNote(usize, NoteDimensions),
    Waypoint(ListEdit<Waypoint>),
    ChildLink {
        link: ListEdit<Item>,
        child: ChildEdit,
    },
}

struct ItemSplice {
    index: usize,
    remove: usize,
    insert: Vec<Item>,
}

enum ChildEdit {
    Remove(CanvasId),
    Restore(CanvasId, Box<Board>),
}

enum ListEdit<T> {
    Insert(Vec<(usize, T)>),
    Delete(Vec<usize>),
    Replace(usize, T),
}

impl<T: PartialEq> ListEdit<T> {
    fn put(items: &[T], index: Option<usize>, value: T) -> Option<Self> {
        match index {
            Some(index) if items[index] == value => None,
            Some(index) => Some(Self::Replace(index, value)),
            None => Some(Self::Insert(vec![(items.len(), value)])),
        }
    }

    fn apply(self, items: &mut Vec<T>) -> Self {
        match self {
            Self::Replace(index, value) => {
                Self::Replace(index, std::mem::replace(&mut items[index], value))
            }
            Self::Insert(mut entries) if entries.len() == 1 => {
                let (index, value) = entries.pop().expect("un élément à insérer");
                items.insert(index, value);
                Self::Delete(vec![index])
            }
            Self::Insert(entries)
                if entries
                    .first()
                    .is_none_or(|(index, _)| *index == items.len()) =>
            {
                items.reserve(entries.len());
                let mut indices = Vec::with_capacity(entries.len());
                for (index, value) in entries {
                    items.push(value);
                    indices.push(index);
                }
                Self::Delete(indices)
            }
            Self::Insert(entries) => {
                let mut existing = std::mem::take(items).into_iter();
                items.reserve(existing.len() + entries.len());
                let mut indices = Vec::with_capacity(entries.len());
                for (index, value) in entries {
                    items.extend(existing.by_ref().take(index - items.len()));
                    items.push(value);
                    indices.push(index);
                }
                items.extend(existing);
                Self::Delete(indices)
            }
            Self::Delete(indices) => {
                if let Some(&first) = indices.first()
                    && items.len().checked_sub(first) == Some(indices.len())
                {
                    return Self::Insert(indices.into_iter().zip(items.drain(first..)).collect());
                }
                let mut pending = indices.iter().copied().peekable();
                let mut index = 0;
                let removed: Vec<_> = items
                    .extract_if(.., |_| {
                        let take = pending.next_if_eq(&index).is_some();
                        index += 1;
                        take
                    })
                    .collect();
                Self::Insert(indices.into_iter().zip(removed).collect())
            }
        }
    }
}

impl ListEdit<Item> {
    fn apply_items(self, board: &mut Board) -> Self {
        match &self {
            Self::Replace(index, _) => board.item_changed(*index),
            Self::Insert(entries)
                if entries
                    .first()
                    .is_none_or(|(index, _)| *index == board.items.len())
                    && !entries.iter().any(|(_, item)| {
                        matches!(item.content(), Item::Image(image) if image.is_pdf_page())
                    }) => {}
            _ => board.invalidate_items(),
        }
        self.apply(&mut board.items)
    }
}

impl Change {
    fn apply(self, document: &mut Document) -> Self {
        match self {
            Self::Items(items) => Self::Items(items.apply_items(document.active_mut())),
            Self::ReplaceItems(mut entries) => {
                document.active_mut().swap_items(&mut entries);
                Self::ReplaceItems(entries)
            }
            Self::SpliceItems(splices) => {
                let board = document.active_mut();
                let mut existing = std::mem::take(&mut board.items).into_iter();
                let mut consumed = 0;
                let mut inverse = Vec::with_capacity(splices.len());
                board.items.reserve(existing.len());
                for splice in splices {
                    board
                        .items
                        .extend(existing.by_ref().take(splice.index - consumed));
                    inverse.push(ItemSplice {
                        index: board.items.len(),
                        remove: splice.insert.len(),
                        insert: existing.by_ref().take(splice.remove).collect(),
                    });
                    consumed = splice.index + splice.remove;
                    board.items.extend(splice.insert);
                }
                board.items.extend(existing);
                board.invalidate_items();
                Self::SpliceItems(inverse)
            }
            Self::Move(mut positions) => {
                document.active_mut().swap_item_positions(&mut positions);
                Self::Move(positions)
            }
            Self::ResizeNote(index, mut dimensions) => {
                document
                    .active_mut()
                    .swap_note_dimensions(index, &mut dimensions);
                Self::ResizeNote(index, dimensions)
            }
            Self::Waypoint(waypoint) => {
                Self::Waypoint(waypoint.apply(&mut document.active_mut().waypoints))
            }
            Self::ChildLink { link, child } => {
                let link = link.apply_items(document.active_mut());
                let child = match child {
                    ChildEdit::Remove(id) => {
                        ChildEdit::Restore(id, Box::new(document.take_child(id)))
                    }
                    ChildEdit::Restore(id, board) => {
                        document.restore_child(id, *board);
                        ChildEdit::Remove(id)
                    }
                };
                Self::ChildLink { link, child }
            }
        }
    }

    fn without_previews(mut self) -> Self {
        if let Self::ReplaceItems(entries) = &mut self {
            for (_, item) in entries {
                item.clear_preview();
            }
        }
        if let Self::SpliceItems(splices) = &mut self {
            for item in splices.iter_mut().flat_map(|splice| &mut splice.insert) {
                item.clear_preview();
            }
        }
        if let Self::Items(items) | Self::ChildLink { link: items, .. } = &mut self {
            match items {
                ListEdit::Insert(entries) => {
                    for (_, item) in entries {
                        item.clear_preview();
                    }
                }
                ListEdit::Replace(_, item) => item.clear_preview(),
                ListEdit::Delete(_) => {}
            }
        }
        self
    }
}

impl EditHistory {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn put_item(&mut self, document: &mut Document, index: Option<usize>, item: Item) -> bool {
        let item = if let Some(index) = index {
            item.with_placement_of(&document.active().items[index])
        } else {
            item
        };
        let Some(edit) = ListEdit::put(&document.active().items, index, item) else {
            return false;
        };
        self.apply(document, Change::Items(edit));
        true
    }

    pub fn delete_items(&mut self, document: &mut Document, indices: Vec<usize>) {
        self.apply(document, Change::Items(ListEdit::Delete(indices)));
    }

    pub fn replace_items(&mut self, document: &mut Document, entries: Vec<(usize, Item)>) -> bool {
        if entries.is_empty() {
            return false;
        }
        self.apply(document, Change::ReplaceItems(entries));
        true
    }

    pub(crate) fn replace_with_parts(
        &mut self,
        document: &mut Document,
        entries: Vec<(usize, Vec<Item>)>,
    ) -> bool {
        if entries.iter().all(|(_, parts)| parts.len() == 1) {
            return self.replace_items(
                document,
                entries
                    .into_iter()
                    .map(|(index, mut parts)| (index, parts.pop().unwrap()))
                    .collect(),
            );
        }
        let splices = entries
            .into_iter()
            .map(|(index, insert)| ItemSplice {
                index,
                remove: 1,
                insert,
            })
            .collect();
        self.apply(document, Change::SpliceItems(splices));
        true
    }

    pub fn append_items(&mut self, document: &mut Document, items: Vec<Item>) {
        let start = document.active().items.len();
        let entries = (start..).zip(items).collect();
        self.apply(document, Change::Items(ListEdit::Insert(entries)));
    }

    pub fn moved(&mut self, canvas: CanvasId, origins: Vec<(usize, ItemPosition)>) {
        self.record(canvas, Change::Move(origins));
    }

    pub(crate) fn resized_note(
        &mut self,
        canvas: CanvasId,
        index: usize,
        original: NoteDimensions,
    ) {
        self.record(canvas, Change::ResizeNote(index, original));
    }

    pub fn transformed(&mut self, canvas: CanvasId, originals: Vec<(usize, Item)>) {
        self.record(canvas, Change::ReplaceItems(originals));
    }

    pub fn put_waypoint(
        &mut self,
        document: &mut Document,
        index: Option<usize>,
        waypoint: Waypoint,
    ) -> bool {
        let Some(edit) = ListEdit::put(&document.active().waypoints, index, waypoint) else {
            return false;
        };
        self.apply(document, Change::Waypoint(edit));
        true
    }

    pub fn delete_waypoint(&mut self, document: &mut Document, index: usize) {
        self.apply(document, Change::Waypoint(ListEdit::Delete(vec![index])));
    }

    pub fn put_link(
        &mut self,
        document: &mut Document,
        index: Option<usize>,
        position: WorldPoint,
        scale: Zoom,
        label: String,
        destination: LinkDestination,
    ) -> io::Result<bool> {
        let (target, child) = match destination {
            LinkDestination::Existing(target) => (target, None),
            LinkDestination::New(name) => {
                let id = document.add_child(name)?;
                (CanvasTarget::local(id), Some(id))
            }
        };
        let link = Item::Link(LinkBlock {
            position,
            scale,
            label,
            target,
        });
        let link = if let Some(index) = index {
            link.with_placement_of(&document.active().items[index])
        } else {
            link
        };
        let Some(edit) = ListEdit::put(&document.active().items, index, link) else {
            return Ok(false);
        };
        let inverse = edit.apply_items(document.active_mut());
        let change = if let Some(id) = child {
            Change::ChildLink {
                link: inverse,
                child: ChildEdit::Remove(id),
            }
        } else {
            Change::Items(inverse)
        };
        self.record(document.active_id(), change);
        Ok(true)
    }

    pub fn undo(&mut self, document: &mut Document) -> bool {
        Self::step(document, &mut self.undo, &mut self.redo)
    }

    pub fn redo(&mut self, document: &mut Document) -> bool {
        Self::step(document, &mut self.redo, &mut self.undo)
    }

    fn step(document: &mut Document, from: &mut Vec<Revision>, to: &mut Vec<Revision>) -> bool {
        let Some(Revision { canvas, change }) = from.pop() else {
            return false;
        };
        document.activate(canvas).expect("tableau de la révision");
        to.push(Revision {
            canvas,
            change: change.apply(document).without_previews(),
        });
        true
    }

    fn apply(&mut self, document: &mut Document, change: Change) {
        let inverse = change.apply(document);
        self.record(document.active_id(), inverse);
    }

    fn record(&mut self, canvas: CanvasId, inverse: Change) {
        self.redo.clear();
        self.undo.push(Revision {
            canvas,
            change: inverse.without_previews(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        board::{
            camera::Camera,
            items::{Drawing, DrawingPath, NoteKind, TextNote},
        },
        document::ROOT,
    };

    fn note(text: &str) -> Item {
        Item::Note(TextNote::new(WorldPoint::ZERO, text.into(), NoteKind::Text))
    }

    fn sources(document: &Document) -> Vec<&str> {
        document
            .active()
            .items
            .iter()
            .map(|item| match item {
                Item::Note(note) => note.source.as_str(),
                _ => panic!("note attendue"),
            })
            .collect()
    }

    #[test]
    fn undo_restores_batch_order_and_new_edits_clear_redo() {
        let mut document = Document::default();
        document.active_mut().items = vec![note("a"), note("b"), note("c"), note("d")];
        let mut history = EditHistory::default();

        history.delete_items(&mut document, vec![0, 2]);
        assert_eq!(sources(&document), ["b", "d"]);
        assert!(history.undo(&mut document));
        assert_eq!(sources(&document), ["a", "b", "c", "d"]);

        assert!(!history.put_item(&mut document, Some(0), note("a")));
        assert!(history.redo(&mut document));
        assert_eq!(sources(&document), ["b", "d"]);
        assert!(history.undo(&mut document));
        assert!(history.put_item(&mut document, Some(0), note("édité")));
        assert!(!history.redo(&mut document));
        assert_eq!(sources(&document), ["édité", "b", "c", "d"]);
    }

    #[test]
    fn batch_append_undo_and_redo_preserve_existing_items() {
        let mut document = Document::default();
        document.active_mut().items = vec![note("a"), note("b")];
        let mut history = EditHistory::default();
        history.append_items(&mut document, vec![note("c"), note("d"), note("e")]);
        assert_eq!(sources(&document), ["a", "b", "c", "d", "e"]);
        assert!(history.undo(&mut document));
        assert_eq!(sources(&document), ["a", "b"]);
        assert!(history.redo(&mut document));
        assert_eq!(sources(&document), ["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn groups_keep_paint_order_through_history_storage_and_clipboard() {
        let mut document = Document::default();
        let mut history = EditHistory::default();
        history.append_items(&mut document, vec![note("a"), note("b"), note("c")]);
        assert!(history.replace_items(
            &mut document,
            vec![
                (0, note("a").with_group(Some(1))),
                (2, note("c").with_group(Some(1)))
            ],
        ));
        let ids = |document: &Document| {
            document
                .active()
                .items()
                .iter()
                .map(Item::group_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&document), [Some(1), None, Some(1)]);
        assert!(history.undo(&mut document));
        assert_eq!(ids(&document), [None, None, None]);
        assert!(history.redo(&mut document));
        assert!(history.put_item(&mut document, Some(2), note("édité")));
        assert_eq!(ids(&document), [Some(1), None, Some(1)]);

        let saved = serde_json::to_vec(&document).unwrap();
        let reopened = Document::read(saved.as_slice()).unwrap();
        let items = reopened.active().items();
        let sources: Vec<_> = items
            .iter()
            .map(|item| match item.content() {
                Item::Note(note) => note.source.as_str(),
                _ => panic!("note attendue"),
            })
            .collect();
        assert_eq!(sources, ["a", "b", "édité"]);
        let path = std::path::Path::new("/tableau.notesgraph");
        let copied = crate::document::clipboard::copy(path, vec![&items[0], &items[2]]).unwrap();
        let pasted = crate::document::clipboard::paste(&copied, path, &reopened, &WorldPoint::ZERO)
            .unwrap()
            .unwrap();
        assert!(pasted.iter().all(|item| item.group_id() == Some(2)));
    }

    #[test]
    fn move_restores_exact_stroke_and_note_positions() {
        let mut document = Document::default();
        document.active_mut().items = vec![
            Item::Drawing(Drawing::new(
                DrawingPath::Freehand(vec![
                    WorldPoint::from_units(100_000.0, -0.75),
                    WorldPoint::from_units(100_001.25, 1.25),
                ]),
                None,
            )),
            note("a"),
        ];
        let origins: Vec<_> = document
            .active()
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| (index, item.position()))
            .collect();
        let before = serde_json::to_value(&document.active().items).unwrap();
        for (index, origin) in &origins {
            document.active_mut().items[*index]
                .move_from(origin, &WorldPoint::from_units(0.06, 3.25));
        }
        let after = serde_json::to_value(&document.active().items).unwrap();

        let mut history = EditHistory::default();
        history.moved(ROOT, origins);
        assert!(history.undo(&mut document));
        assert_eq!(
            serde_json::to_value(&document.active().items).unwrap(),
            before
        );
        assert!(history.redo(&mut document));
        assert_eq!(
            serde_json::to_value(&document.active().items).unwrap(),
            after
        );
    }

    #[test]
    fn child_and_link_are_undone_together_and_ids_are_not_reused() {
        let mut history = EditHistory::default();
        let mut document = Document::default();
        history
            .put_link(
                &mut document,
                None,
                WorldPoint::ZERO,
                Zoom::default(),
                "Chapitre".into(),
                LinkDestination::New("Chapitre".into()),
            )
            .unwrap();
        let chapter = document.choices()[1].id;
        document.activate(chapter).unwrap();
        history.put_item(&mut document, None, note("Dans le chapitre"));
        assert!(history.undo(&mut document));
        assert_eq!(document.active_id(), chapter);
        assert!(document.active().items.is_empty());
        assert!(history.undo(&mut document));
        assert_eq!(document.active_id(), ROOT);
        assert!(!document.contains(chapter));
        assert!(document.active().items.is_empty());
        document.check().unwrap();

        assert!(history.redo(&mut document));
        assert!(document.contains(chapter));
        document.check().unwrap();
        assert!(history.redo(&mut document));
        assert_eq!(document.active_id(), chapter);
        assert_eq!(sources(&document), ["Dans le chapitre"]);

        history.undo(&mut document);
        history.undo(&mut document);
        let saved = serde_json::to_vec(&document).unwrap();
        let mut reopened = Document::read(saved.as_slice()).unwrap();
        let next = reopened.add_child("Autre".into()).unwrap();
        assert!(next > chapter);
    }

    #[test]
    fn waypoint_edits_leave_navigation_independent() {
        let mut history = EditHistory::default();
        let mut document = Document::default();
        let saved_view = Camera {
            center: WorldPoint::from_units(12.0, 30.0),
            zoom: serde_json::from_str::<Zoom>("2").unwrap(),
        };
        history.put_waypoint(
            &mut document,
            None,
            Waypoint {
                name: "Repère".into(),
                camera: saved_view.clone(),
            },
        );
        let working_view = Camera::default();
        document.active_mut().camera = working_view.clone();
        history.delete_waypoint(&mut document, 0);
        assert!(history.undo(&mut document));
        assert_eq!(document.active().waypoints[0].name, "Repère");
        assert!(document.active().waypoints[0].camera == saved_view);
        assert!(document.active().camera == working_view);
        assert!(history.redo(&mut document));
        assert!(document.active().waypoints.is_empty());
    }
}
