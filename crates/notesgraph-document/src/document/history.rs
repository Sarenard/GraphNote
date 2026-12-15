use std::{
    collections::{HashMap, HashSet},
    io,
    ops::Range,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::board::{
    camera::Zoom,
    coordinates::WorldPoint,
    items::{Item, ItemPosition, NoteKind},
    link::{CanvasTarget, LinkBlock},
};

use super::{Board, CanvasId, Document, ROOT, Waypoint};

pub enum LinkDestination {
    New(String),
    Existing(CanvasTarget),
}

pub type RevisionId = usize;
pub const INITIAL_REVISION: RevisionId = 0;

#[derive(Clone, serde::Deserialize, serde::Serialize)]
pub struct EditHistory {
    revisions: Vec<Revision>,
    current: RevisionId,
    canvas_names: HashMap<CanvasId, String>,
    revision_names: HashMap<RevisionId, String>,
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct Revision {
    parent: RevisionId,
    #[serde(skip)]
    depth: usize,
    #[serde(skip)]
    children: Vec<RevisionId>,
    preferred_child: Option<RevisionId>,
    canvas: CanvasId,
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timestamp_ms: Option<u64>,
    // Traversing this edge swaps the operation with its inverse. Each branch
    // stores only the data needed to cross its edges in the current state.
    change: Option<Change>,
}

impl Default for EditHistory {
    fn default() -> Self {
        Self::new(ROOT)
    }
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
enum Change {
    Items(ListEdit<Item>),
    ReplaceItems(Vec<(usize, Item)>),
    SpliceItems(Vec<ItemSplice>),
    ReorderItems {
        from: Vec<usize>,
        to: Vec<usize>,
    },
    Move(Vec<(usize, ItemPosition)>),
    MoveBy(Vec<(usize, WorldPoint)>),
    Waypoint(ListEdit<Waypoint>),
    ChildLink {
        link: ListEdit<Item>,
        child: ChildEdit,
    },
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
struct ItemSplice {
    index: usize,
    remove: usize,
    insert: Vec<Item>,
}

#[derive(serde::Deserialize, serde::Serialize)]
enum ChildEdit {
    Remove(CanvasId),
    Restore(CanvasId, Box<Board>),
}

#[derive(Clone, serde::Deserialize, serde::Serialize)]
enum ListEdit<T> {
    Insert(Vec<(usize, T)>),
    Delete(Vec<usize>),
    Replace(usize, T),
}

impl Clone for ChildEdit {
    fn clone(&self) -> Self {
        match self {
            Self::Remove(id) => Self::Remove(*id),
            Self::Restore(id, board) => Self::Restore(*id, Box::new(board.snapshot())),
        }
    }
}

impl<T: PartialEq> ListEdit<T> {
    fn fits(&self, len: usize, valid: impl Fn(&T) -> bool) -> bool {
        match self {
            Self::Replace(index, item) => *index < len && valid(item),
            Self::Insert(entries) => {
                entries.windows(2).all(|pair| pair[0].0 < pair[1].0)
                    && entries
                        .iter()
                        .enumerate()
                        .all(|(offset, (index, item))| *index <= len + offset && valid(item))
            }
            Self::Delete(indices) => {
                indices.windows(2).all(|pair| pair[0] < pair[1])
                    && indices.last().is_none_or(|&index| index < len)
            }
        }
    }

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
    fn fits(&self, document: &Document, canvas: CanvasId) -> bool {
        let Some(board) = document.boards.get(&canvas) else {
            return false;
        };
        let items = board.items();
        match self {
            Self::Items(edit) => edit.fits(items.len(), Item::is_valid),
            Self::ReplaceItems(entries) => entries
                .iter()
                .all(|(index, item)| *index < items.len() && item.is_valid()),
            Self::SpliceItems(splices) => {
                let mut consumed = 0;
                splices.iter().all(|splice| {
                    let Some(end) = splice.index.checked_add(splice.remove) else {
                        return false;
                    };
                    let fits = splice.index >= consumed && end <= items.len();
                    consumed = end;
                    fits && splice.insert.iter().all(Item::is_valid)
                })
            }
            Self::ReorderItems { from, to } => {
                let valid = |indices: &[usize]| {
                    indices.last().is_some_and(|&index| index < items.len())
                        && indices.windows(2).all(|pair| pair[0] < pair[1])
                };
                from.len() == to.len() && valid(from) && valid(to)
            }
            Self::Move(origins) => origins.iter().all(|(index, position)| {
                items
                    .get(*index)
                    .is_some_and(|item| item.accepts_position(position))
            }),
            Self::MoveBy(offsets) => offsets.iter().all(|(index, _)| *index < items.len()),
            Self::Waypoint(edit) => edit.fits(board.waypoints.len(), |_| true),
            Self::ChildLink { link, child } => {
                link.fits(items.len(), Item::is_valid)
                    && match child {
                        ChildEdit::Remove(id) => {
                            document
                                .boards
                                .get(id)
                                .is_some_and(|board| board.parent == Some(canvas))
                                && !document
                                    .boards
                                    .values()
                                    .any(|board| board.parent == Some(*id))
                        }
                        ChildEdit::Restore(id, board) => {
                            !document.contains(*id)
                                && *id <= document.last_canvas_id
                                && board.parent == Some(canvas)
                                && !board.name.trim().is_empty()
                                && board.items.iter().all(Item::is_valid)
                        }
                    }
            }
        }
    }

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
            Self::ReorderItems { from, to } => {
                let board = document.active_mut();
                let ListEdit::Insert(removed) =
                    ListEdit::Delete(from.clone()).apply(&mut board.items)
                else {
                    unreachable!("une suppression s’inverse en insertion");
                };
                let entries = to
                    .iter()
                    .copied()
                    .zip(removed.into_iter().map(|(_, item)| item))
                    .collect();
                ListEdit::Insert(entries).apply(&mut board.items);
                board.invalidate_items();
                Self::ReorderItems { from: to, to: from }
            }
            Self::Move(mut positions) => {
                document.active_mut().swap_item_positions(&mut positions);
                Self::Move(positions)
            }
            Self::MoveBy(mut offsets) => {
                let board = document.active_mut();
                for (index, offset) in &mut offsets {
                    board.items[*index].move_by(offset);
                    board.item_changed(*index);
                    *offset = WorldPoint::ZERO.difference(offset);
                }
                Self::MoveBy(offsets)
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

fn trace_list_edit(
    edit: &ListEdit<Item>,
    pending: &mut Vec<(usize, usize)>,
    revision: RevisionId,
    timestamp_ms: Option<u64>,
    found: &mut HashMap<usize, (RevisionId, Option<u64>)>,
) {
    match edit {
        ListEdit::Delete(indices) => {
            let mut retained = Vec::with_capacity(pending.len());
            for (selected, position) in pending.drain(..) {
                if indices.binary_search(&position).is_ok() {
                    found.insert(selected, (revision, timestamp_ms));
                } else {
                    let removed_before = indices.partition_point(|&index| index < position);
                    retained.push((selected, position - removed_before));
                }
            }
            *pending = retained;
        }
        ListEdit::Insert(entries) => {
            for (_, position) in pending {
                let current = *position;
                let inserted_before = entries.partition_point(|(index, _)| *index <= current);
                *position = current + inserted_before;
            }
        }
        ListEdit::Replace(_, _) => {}
    }
}

impl EditHistory {
    pub fn new(canvas: CanvasId) -> Self {
        Self {
            revisions: vec![Revision {
                parent: INITIAL_REVISION,
                depth: 0,
                children: Vec::new(),
                preferred_child: None,
                canvas,
                title: "État de départ".into(),
                timestamp_ms: None,
                change: None,
            }],
            current: INITIAL_REVISION,
            canvas_names: HashMap::new(),
            revision_names: HashMap::new(),
        }
    }

    pub fn restore_tree(&mut self, document: &Document) -> io::Result<()> {
        let last_canvas_id = document
            .last_canvas_id
            .max(document.boards.last_key_value().map_or(ROOT, |(&id, _)| id));
        let canvases = document.boards.keys().copied().collect::<HashSet<_>>();
        self.restore_tree_with_canvases(last_canvas_id, &canvases)
    }

    pub fn restore_tree_with_canvases(
        &mut self,
        last_canvas_id: CanvasId,
        canvases: &HashSet<CanvasId>,
    ) -> io::Result<()> {
        let invalid = || io::Error::other("L’arbre de l’historique est invalide.");
        let len = self.revisions.len();
        if self.current >= len {
            return Err(invalid());
        }
        let root = &self.revisions[INITIAL_REVISION];
        if root.parent != INITIAL_REVISION || root.change.is_some() {
            return Err(invalid());
        }
        for id in 1..len {
            let parent = self.revisions[id].parent;
            if parent >= id || self.revisions[id].change.is_none() {
                return Err(invalid());
            }
            self.revisions[id].depth = self.revisions[parent].depth + 1;
            self.revisions[parent].children.push(id);
        }
        for revision in &self.revisions {
            if revision
                .preferred_child
                .is_some_and(|id| !revision.children.contains(&id))
                || revision.canvas > last_canvas_id
            {
                return Err(invalid());
            }
        }
        if !canvases.contains(&self.revisions[self.current].canvas)
            || self.revision_names.keys().any(|&id| id >= len)
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn current(&self) -> RevisionId {
        self.current
    }

    pub fn revision_count(&self) -> usize {
        self.revisions.len()
    }

    pub fn children_of(&self, revision: RevisionId) -> &[RevisionId] {
        &self.revisions[revision].children
    }

    pub fn has_parallel_branches(&self) -> bool {
        self.revisions
            .iter()
            .any(|revision| revision.children.len() > 1)
    }

    pub fn void_history(&mut self, canvas: CanvasId) {
        *self = Self::new(canvas);
    }

    fn preferred_tip(&self) -> RevisionId {
        let current = self.current;
        let mut tail = current;
        while let Some(next) = self.revisions[tail].preferred_child {
            tail = next;
        }
        tail
    }

    pub fn void_parallel_branches(&mut self) {
        let current = self.current;
        let mut tail = self.preferred_tip();
        let remaining = self.revisions[tail].depth + 1;
        let mut keep = vec![false; self.revisions.len()];
        loop {
            keep[tail] = true;
            if tail == INITIAL_REVISION {
                break;
            }
            tail = self.revisions[tail].parent;
        }

        let old_revisions = std::mem::replace(&mut self.revisions, Vec::with_capacity(remaining));
        let mut old_names = std::mem::take(&mut self.revision_names);
        let mut canvases = HashSet::new();
        for (old, mut revision) in old_revisions.into_iter().enumerate() {
            if !keep[old] {
                continue;
            }
            let id = self.revisions.len();
            if let Some(name) = old_names.remove(&old) {
                self.revision_names.insert(id, name);
            }
            if old == current {
                self.current = id;
            }
            let next = (id + 1 < remaining).then_some(id + 1);
            revision.parent = id.saturating_sub(1);
            revision.depth = id;
            revision.children.clear();
            revision.children.extend(next);
            revision.preferred_child = next;
            canvases.insert(revision.canvas);
            self.revisions.push(revision);
        }
        self.canvas_names
            .retain(|canvas, _| canvases.contains(canvas));
    }

    pub fn describe(&self, revision: RevisionId) -> (&str, Option<&str>) {
        let revision = &self.revisions[revision];
        let name = self.canvas_names.get(&revision.canvas).map(String::as_str);
        (&revision.title, name)
    }

    pub(super) fn timelapse_branch(&self) -> Vec<(RevisionId, CanvasId, Option<u64>)> {
        let mut id = self.preferred_tip();
        let mut branch = Vec::with_capacity(self.revisions[id].depth + 1);
        loop {
            let revision = &self.revisions[id];
            branch.push((id, revision.canvas, revision.timestamp_ms));
            if id == INITIAL_REVISION {
                break;
            }
            id = revision.parent;
        }
        branch.reverse();
        branch
    }

    /// Finds the revisions that first added the currently selected items.
    /// Item indices are traced backwards through list edits, so moves,
    /// reorders, grouping and note edits do not lose their creation revision.
    pub fn item_creation_revisions(
        &self,
        document: &Document,
        canvas: CanvasId,
        indices: impl IntoIterator<Item = usize>,
    ) -> HashMap<usize, (RevisionId, Option<u64>)> {
        let mut pending = indices
            .into_iter()
            .filter(|&index| {
                document
                    .boards
                    .get(&canvas)
                    .is_some_and(|board| index < board.items.len())
            })
            .map(|index| (index, index))
            .collect::<Vec<_>>();
        let mut found = HashMap::new();
        let mut revision_id = self.current;
        let mut board_len = document
            .boards
            .get(&canvas)
            .map_or(0, |board| board.items.len());

        while revision_id != INITIAL_REVISION && !pending.is_empty() {
            let revision = &self.revisions[revision_id];
            if revision.canvas == canvas
                && let Some(change) = &revision.change
            {
                match change {
                    Change::Items(edit) | Change::ChildLink { link: edit, .. } => {
                        trace_list_edit(
                            edit,
                            &mut pending,
                            revision_id,
                            revision.timestamp_ms,
                            &mut found,
                        );
                        match edit {
                            ListEdit::Delete(indices) => board_len -= indices.len(),
                            ListEdit::Insert(entries) => board_len += entries.len(),
                            ListEdit::Replace(_, _) => {}
                        }
                    }
                    Change::ReplaceItems(_) | Change::Move(_) | Change::MoveBy(_) => {}
                    Change::SpliceItems(splices) => {
                        let mut retained = Vec::with_capacity(pending.len());
                        for (selected, mut position) in pending {
                            let mut shift = 0isize;
                            let mut created = false;
                            for splice in splices {
                                let start = splice.index as isize;
                                let end = start + splice.remove as isize;
                                if (start..end).contains(&(position as isize)) {
                                    created = true;
                                    break;
                                }
                                if position as isize >= end {
                                    shift += splice.insert.len() as isize - splice.remove as isize;
                                }
                            }
                            if created {
                                found.insert(selected, (revision_id, revision.timestamp_ms));
                            } else {
                                position = if shift >= 0 {
                                    position.saturating_sub(shift as usize)
                                } else {
                                    position.saturating_add((-shift) as usize)
                                };
                                retained.push((selected, position));
                            }
                        }
                        pending = retained;
                        board_len = splices.iter().fold(board_len, |length, splice| {
                            length + splice.insert.len() - splice.remove
                        });
                    }
                    Change::ReorderItems { from, to } => {
                        let mut positions = (0..board_len).collect::<Vec<_>>();
                        let ListEdit::Insert(removed) =
                            ListEdit::Delete(from.clone()).apply(&mut positions)
                        else {
                            unreachable!("le réordonnancement inverse une suppression");
                        };
                        ListEdit::Insert(
                            to.iter()
                                .copied()
                                .zip(removed.into_iter().map(|(_, index)| index))
                                .collect(),
                        )
                        .apply(&mut positions);
                        let mut old_position = vec![0; positions.len()];
                        for (index, current_position) in positions.into_iter().enumerate() {
                            old_position[current_position] = index;
                        }
                        for (_, position) in &mut pending {
                            if let Some(&mapped) = old_position.get(*position) {
                                *position = mapped;
                            }
                        }
                    }
                    Change::Waypoint(_) => {}
                }
            }
            revision_id = revision.parent;
        }
        found
    }

    pub fn custom_name(&self, revision: RevisionId) -> Option<&str> {
        self.revision_names.get(&revision).map(String::as_str)
    }

    pub fn rename(&mut self, revision: RevisionId, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || name == self.revisions[revision].title {
            self.revision_names.remove(&revision).is_some()
        } else if self.custom_name(revision) == Some(name) {
            false
        } else {
            self.revision_names.insert(revision, name.to_owned());
            true
        }
    }

    pub fn can_undo(&self) -> bool {
        self.current != INITIAL_REVISION
    }

    pub fn can_redo(&self) -> bool {
        self.revisions[self.current].preferred_child.is_some()
    }

    pub fn put_item(&mut self, document: &mut Document, index: Option<usize>, item: Item) -> bool {
        let title = match (item.content(), index) {
            (Item::Drawing(drawing), None) if drawing.is_arrow() => "Tracé d’une flèche",
            (Item::Drawing(_), None) => "Trait de stylo",
            (Item::Note(note), None) if note.kind == NoteKind::Latex => "Ajout d’une formule",
            (Item::Note(_), None) => "Ajout d’une note",
            (Item::Note(_), Some(_)) => "Modification d’une note",
            (Item::Image(_), None) => "Ajout d’une image",
            (Item::Image(_), Some(_)) => "Modification d’une image",
            (Item::Fill(_), None) => "Remplissage",
            (_, None) => "Ajout d’un objet",
            (_, Some(_)) => "Modification d’un objet",
        };
        let item = if let Some(index) = index {
            item.with_placement_of(&document.active().items[index])
        } else {
            item
        };
        let Some(edit) = ListEdit::put(&document.active().items, index, item) else {
            return false;
        };
        self.apply(document, title, Change::Items(edit));
        true
    }

    pub fn delete_items(&mut self, document: &mut Document, indices: Vec<usize>) {
        if !indices.is_empty() {
            self.apply(
                document,
                "Suppression d’objets",
                Change::Items(ListEdit::Delete(indices)),
            );
        }
    }

    pub fn group_items(&mut self, document: &mut Document, entries: Vec<(usize, Item)>) -> bool {
        let Some((_, first)) = entries.first() else {
            return false;
        };
        let title = if first.group_id().is_some() {
            "Groupement"
        } else {
            "Dégrouper"
        };
        self.apply(document, title, Change::ReplaceItems(entries));
        true
    }

    pub fn set_image_sampling(
        &mut self,
        document: &mut Document,
        indices: impl Iterator<Item = usize>,
        pixelated: bool,
    ) -> bool {
        let items = document.active().items();
        let entries = indices
            .filter_map(|index| {
                let item = &items[index];
                let Item::Image(image) = item.content() else {
                    return None;
                };
                if image.is_pdf_page() || image.pixelated == pixelated {
                    return None;
                }
                let mut image = image.clone();
                image.pixelated = pixelated;
                Some((index, Item::Image(image).with_placement_of(item)))
            })
            .collect::<Vec<_>>();
        if entries.is_empty() {
            return false;
        }
        let title = if pixelated {
            "Pixels nets"
        } else {
            "Lissage des images"
        };
        self.apply(document, title, Change::ReplaceItems(entries));
        true
    }

    pub fn reorder_items(
        &mut self,
        document: &mut Document,
        indices: Vec<usize>,
        front: bool,
    ) -> Option<Range<usize>> {
        let count = document.active().items().len();
        let selected = indices.len();
        let range = if front {
            count - selected..count
        } else {
            0..selected
        };
        if indices.iter().copied().eq(range.clone()) {
            return None;
        }
        let title = if front {
            "Mettre au premier plan"
        } else {
            "Mettre à l’arrière-plan"
        };
        self.apply(
            document,
            title,
            Change::ReorderItems {
                from: indices,
                to: range.clone().collect(),
            },
        );
        Some(range)
    }

    pub fn replace_with_parts(
        &mut self,
        document: &mut Document,
        entries: Vec<(usize, Vec<Item>)>,
    ) -> bool {
        if entries.is_empty() {
            return false;
        }
        let change = if entries.iter().all(|(_, parts)| parts.len() == 1) {
            Change::ReplaceItems(
                entries
                    .into_iter()
                    .map(|(index, mut parts)| (index, parts.pop().unwrap()))
                    .collect(),
            )
        } else {
            Change::SpliceItems(
                entries
                    .into_iter()
                    .map(|(index, insert)| ItemSplice {
                        index,
                        remove: 1,
                        insert,
                    })
                    .collect(),
            )
        };
        self.apply(document, "Gomme par zone", change);
        true
    }

    pub fn append_items(&mut self, document: &mut Document, items: Vec<Item>) {
        self.append_items_with_title(document, items, "Ajout d’objets");
    }

    pub fn append_items_with_title(
        &mut self,
        document: &mut Document,
        items: Vec<Item>,
        title: &'static str,
    ) {
        if !items.is_empty() {
            let start = document.active().items.len();
            let entries = (start..).zip(items).collect();
            self.apply(document, title, Change::Items(ListEdit::Insert(entries)));
        }
    }

    pub fn moved(&mut self, document: &Document, origins: Vec<(usize, ItemPosition)>) {
        let offsets = origins
            .into_iter()
            .filter_map(|(index, origin)| {
                let origin = match origin {
                    ItemPosition::Point(point) | ItemPosition::Arrow(point, _) => point,
                    ItemPosition::Stroke(points) => points.into_iter().next()?,
                };
                let current = document.active().items().get(index)?.anchor();
                Some((index, origin.difference(current)))
            })
            .filter(|(_, offset)| *offset != WorldPoint::ZERO)
            .collect::<Vec<_>>();
        if !offsets.is_empty() {
            self.record(document, "Déplacement d’objets", Change::MoveBy(offsets));
        }
    }

    pub fn resized(&mut self, document: &Document, originals: Vec<(usize, Item)>) {
        let title = match originals[0].1.content() {
            Item::Note(_) => "Redimensionnement d’une note",
            Item::Image(_) => "Redimensionnement d’une image",
            _ => unreachable!("objet redimensionnable"),
        };
        self.record(document, title, Change::ReplaceItems(originals));
    }

    pub fn transformed(&mut self, document: &Document, originals: Vec<(usize, Item)>) {
        self.record(
            document,
            "Transformation d’objets",
            Change::ReplaceItems(originals),
        );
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
        let title = if index.is_some() {
            "Modification d’un repère"
        } else {
            "Ajout d’un repère"
        };
        self.apply(document, title, Change::Waypoint(edit));
        true
    }

    pub fn delete_waypoint(&mut self, document: &mut Document, index: usize) {
        self.apply(
            document,
            "Suppression d’un repère",
            Change::Waypoint(ListEdit::Delete(vec![index])),
        );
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
        let title = match (child, index) {
            (Some(_), _) => "Création d’un sous-tableau",
            (None, Some(_)) => "Modification d’un lien",
            (None, None) => "Ajout d’un lien",
        };
        self.record(document, title, change);
        Ok(true)
    }

    pub fn undo(&mut self, document: &mut Document) -> bool {
        if !self.can_undo() {
            return false;
        }
        let revision = self.current;
        let parent = self.revisions[revision].parent;
        if !self.cross_edge(document, revision) {
            return false;
        }
        self.revisions[parent].preferred_child = Some(revision);
        self.current = parent;
        true
    }

    pub fn redo(&mut self, document: &mut Document) -> bool {
        let Some(revision) = self.revisions[self.current].preferred_child else {
            return false;
        };
        if !self.cross_edge(document, revision) {
            return false;
        }
        self.current = revision;
        true
    }

    pub fn checkout(&mut self, document: &mut Document, target: RevisionId) -> bool {
        if target >= self.revisions.len() || target == self.current {
            return false;
        }
        // Align both paths by depth, then find their shared ancestor.
        let mut ancestor = self.current;
        let mut next = target;
        let mut forward = Vec::new();
        while self.revisions[ancestor].depth > self.revisions[next].depth {
            ancestor = self.revisions[ancestor].parent;
        }
        while self.revisions[next].depth > self.revisions[ancestor].depth {
            forward.push(next);
            next = self.revisions[next].parent;
        }
        while ancestor != next {
            forward.push(next);
            next = self.revisions[next].parent;
            ancestor = self.revisions[ancestor].parent;
        }
        let mut path = Vec::new();
        let mut revision = self.current;
        while revision != ancestor {
            path.push(revision);
            revision = self.revisions[revision].parent;
        }
        path.extend(forward.into_iter().rev());

        let original_canvas = document.active_id();
        let mut applied = 0;
        for &edge in &path {
            if !self.cross_edge(document, edge) {
                break;
            }
            applied += 1;
        }
        if applied != path.len() || document.activate(self.revisions[target].canvas).is_err() {
            for &edge in path[..applied].iter().rev() {
                let restored = self.cross_edge(document, edge);
                debug_assert!(restored, "inversion d’une révision déjà traversée");
            }
            let _ = document.activate(original_canvas);
            return false;
        }
        for edge in path {
            let parent = self.revisions[edge].parent;
            self.revisions[parent].preferred_child = Some(edge);
        }
        self.current = target;
        true
    }

    fn cross_edge(&mut self, document: &mut Document, revision: RevisionId) -> bool {
        let revision = &mut self.revisions[revision];
        let Some(change) = &revision.change else {
            return false;
        };
        if !change.fits(document, revision.canvas) || document.activate(revision.canvas).is_err() {
            return false;
        }
        let change = revision.change.take().expect("modification de la révision");
        revision.change = Some(change.apply(document).without_previews());
        true
    }

    fn apply(&mut self, document: &mut Document, title: &'static str, change: Change) {
        let inverse = change.apply(document);
        self.record(document, title, inverse);
    }

    fn record(&mut self, document: &Document, title: &'static str, inverse: Change) {
        let canvas = document.active_id();
        self.canvas_names
            .entry(canvas)
            .or_insert_with(|| document.active().name.clone());
        let id = self.revisions.len();
        let parent = &mut self.revisions[self.current];
        let depth = parent.depth + 1;
        parent.children.push(id);
        parent.preferred_child = Some(id);
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|duration| duration.as_millis().try_into().ok());
        self.revisions.push(Revision {
            parent: self.current,
            depth,
            children: Vec::new(),
            preferred_child: None,
            canvas,
            title: title.into(),
            timestamp_ms,
            change: Some(inverse.without_previews()),
        });
        self.current = id;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{
        camera::Camera,
        items::{Drawing, DrawingPath, NoteKind, TextNote},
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
    fn branches_preserve_alternative_edits_and_redo_follows_the_last_branch() {
        let mut document = Document::default();
        document.active_mut().items = vec![note("a"), note("b"), note("c"), note("d")];
        let mut history = EditHistory::default();

        history.delete_items(&mut document, vec![0, 2]);
        let deletion = history.current();
        assert_eq!(sources(&document), ["b", "d"]);
        assert!(history.undo(&mut document));
        assert_eq!(sources(&document), ["a", "b", "c", "d"]);

        assert!(!history.put_item(&mut document, Some(0), note("a")));
        assert!(history.redo(&mut document));
        assert_eq!(history.current(), deletion);
        assert!(history.undo(&mut document));
        assert!(history.put_item(&mut document, Some(0), note("édité")));
        let replacement = history.current();
        assert_eq!(
            history.children_of(INITIAL_REVISION),
            [deletion, replacement]
        );
        assert!(!history.can_redo());
        assert_eq!(sources(&document), ["édité", "b", "c", "d"]);

        assert!(history.checkout(&mut document, deletion));
        assert_eq!(sources(&document), ["b", "d"]);
        assert!(history.undo(&mut document));
        assert!(history.redo(&mut document));
        assert_eq!(history.current(), deletion);

        assert!(history.checkout(&mut document, replacement));
        assert_eq!(sources(&document), ["édité", "b", "c", "d"]);
        assert!(!history.checkout(&mut document, replacement));
        assert!(!history.checkout(&mut document, usize::MAX));
        assert_eq!(history.current(), replacement);
    }

    #[test]
    fn void_commands_preserve_the_document_and_survive_reopening() {
        let mut document = Document::default();
        let mut history = EditHistory::default();
        history.put_item(&mut document, None, note("Commun"));
        history.put_item(&mut document, None, note("Autre branche"));
        history.rename(history.current(), "À supprimer");
        assert!(history.undo(&mut document));
        history.put_item(&mut document, None, note("Branche active"));
        history.rename(history.current(), "À garder");
        history.put_item(&mut document, None, note("Suite"));
        history.rename(history.current(), "Rétablissement");
        assert!(history.undo(&mut document));

        assert!(history.has_parallel_branches());
        history.void_parallel_branches();
        assert!(!history.has_parallel_branches());
        let bytes = serde_json::to_vec(&document.with_history(Some(&history))).unwrap();
        let mut document = Document::read(bytes.as_slice()).unwrap();
        let mut history = document.take_history();
        assert_eq!(history.revision_count(), 4);
        assert_eq!(history.custom_name(history.current()), Some("À garder"));
        assert_eq!(sources(&document), ["Commun", "Branche active"]);
        assert!(history.redo(&mut document));
        assert_eq!(
            history.custom_name(history.current()),
            Some("Rétablissement")
        );
        assert_eq!(sources(&document), ["Commun", "Branche active", "Suite"]);
        assert!(history.undo(&mut document));
        assert!(history.undo(&mut document));
        assert_eq!(sources(&document), ["Commun"]);

        history.void_history(document.active_id());
        let bytes = serde_json::to_vec(&document.with_history(Some(&history))).unwrap();
        let mut document = Document::read(bytes.as_slice()).unwrap();
        let mut history = document.take_history();
        assert_eq!(history.revision_count(), 1);
        assert_eq!(sources(&document), ["Commun"]);
        assert!(!history.undo(&mut document));
        assert!(!history.redo(&mut document));
        history.put_item(&mut document, None, note("Nouveau"));
        assert!(history.undo(&mut document));
        assert_eq!(sources(&document), ["Commun"]);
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
    fn moving_a_long_stroke_stores_only_the_translation() {
        use crate::board::items::{Drawing, DrawingPath};

        let original = Item::Drawing(Drawing::new(
            DrawingPath::Freehand(
                (0..2_000)
                    .map(|index| WorldPoint::from_units(f64::from(index), f64::from(index * 2)))
                    .collect(),
            ),
            None,
        ));
        let mut document = Document::default();
        document.active_mut().items.push(original.clone());
        let origin = document.active().items()[0].position();
        let translation = WorldPoint::from_units(15.0, -8.0);
        document
            .active_mut()
            .move_items(&[(0, origin.clone())], &translation);

        let mut history = EditHistory::default();
        history.moved(&document, vec![(0, origin)]);
        let saved = serde_json::to_vec(&history).unwrap();
        let legacy = serde_json::to_vec(&Change::Move(vec![(
            0,
            document.active().items()[0].position(),
        )]))
        .unwrap();
        assert!(saved.len() * 100 < legacy.len());

        let bytes = serde_json::to_vec(&document.with_history(Some(&history))).unwrap();
        let mut document = Document::read(bytes.as_slice()).unwrap();
        let mut history = document.take_history();
        assert!(history.undo(&mut document));
        assert!(document.active().items()[0] == original);
        assert!(history.redo(&mut document));
        assert!(document.active().items()[0].anchor() == &original.anchor().offset(&translation));
    }

    #[test]
    fn groups_keep_paint_order_through_history_storage_and_clipboard() {
        let mut document = Document::default();
        let mut history = EditHistory::default();
        history.append_items(&mut document, vec![note("a"), note("b"), note("c")]);
        assert!(history.group_items(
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
        history.moved(&document, origins);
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
    fn checkout_restores_only_the_subtable_of_the_selected_branch() {
        let mut document = Document::default();
        let mut history = EditHistory::default();
        let add_chapter = |history: &mut EditHistory, document: &mut Document, name: &str| {
            assert!(
                history
                    .put_link(
                        document,
                        None,
                        WorldPoint::ZERO,
                        Zoom::default(),
                        name.to_owned(),
                        LinkDestination::New(name.to_owned()),
                    )
                    .unwrap()
            );
            let revision = history.current();
            let child = document.choices()[1].id;
            document.activate(child).unwrap();
            assert!(history.put_item(document, None, note(name)));
            (child, revision, history.current())
        };

        let (first_canvas, first_creation, first_note) =
            add_chapter(&mut history, &mut document, "Première branche");
        assert!(history.put_item(&mut document, None, note("Suite")));
        let first_end = history.current();
        assert!(history.checkout(&mut document, INITIAL_REVISION));
        assert_eq!(document.active_id(), ROOT);
        assert!(!document.contains(first_canvas));
        let (second_canvas, _, second_note) =
            add_chapter(&mut history, &mut document, "Deuxième branche");
        assert!(second_canvas > first_canvas);
        assert_eq!(history.describe(first_note).1, Some("Première branche"));

        assert!(history.checkout(&mut document, first_end));
        assert_eq!(document.active_id(), first_canvas);
        assert_eq!(sources(&document), ["Première branche", "Suite"]);
        assert!(!document.contains(second_canvas));
        document.check().unwrap();

        assert!(history.checkout(&mut document, first_creation));
        assert_eq!(document.active_id(), ROOT);
        assert!(document.contains(first_canvas));
        assert_eq!(document.active().items.len(), 1);
        assert!(history.redo(&mut document));
        assert_eq!(history.current(), first_note);
        assert_eq!(sources(&document), ["Première branche"]);

        assert!(history.checkout(&mut document, second_note));
        assert_eq!(document.active_id(), second_canvas);
        assert_eq!(sources(&document), ["Deuxième branche"]);
        assert!(!document.contains(first_canvas));
        document.check().unwrap();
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
