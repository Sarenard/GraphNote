use std::collections::BTreeMap;

use egui::{Vec2, vec2};

use crate::board::{
    camera::Zoom,
    coordinates::WorldPoint,
    items::{ImageBlock, Item, NoteKind, TextNote},
};

use super::pdf_source::PdfPage;

const COLUMN_GAP: f32 = 24.0;
const ROW_GAP: f32 = 36.0;
const PAGE_LONG_SIDE: f32 = 600.0;

#[derive(Debug)]
pub(super) struct PageRow {
    pub title: Option<String>,
    pub pages: Vec<usize>,
}

pub(super) fn grid(pages: usize, columns: usize) -> Vec<PageRow> {
    rows(1..=pages, columns)
}

pub(super) fn by_outline(pages: usize, outline: &BTreeMap<usize, String>) -> Vec<PageRow> {
    let mut result = Vec::new();
    let mut first = 1;
    let mut title = None;
    for (&page, name) in outline {
        if page > first {
            let mut section = rows(first..=page - 1, 4);
            section[0].title = title.take();
            result.append(&mut section);
        }
        first = page;
        title = Some(name.clone());
    }
    let mut section = rows(first..=pages, 4);
    section[0].title = title;
    result.append(&mut section);
    result
}

fn rows(range: std::ops::RangeInclusive<usize>, columns: usize) -> Vec<PageRow> {
    let last = *range.end();
    range
        .step_by(columns)
        .map(|first| PageRow {
            title: None,
            pages: (first..=first.saturating_add(columns - 1).min(last)).collect(),
        })
        .collect()
}

pub(super) fn place(
    rows: Vec<PageRow>,
    pages: Vec<PdfPage>,
    origin: &WorldPoint,
    zoom: Zoom,
) -> Vec<Item> {
    let at = |offset: Vec2| origin.offset(&zoom.world_delta(offset));
    let mut y = 0.0;
    let mut items = Vec::with_capacity(pages.len());
    for row in rows {
        if let Some(title) = row.title {
            let mut note = TextNote::new(
                at(vec2(0.0, y)),
                title.chars().take(100).collect(),
                NoteKind::Text,
            );
            note.scale = zoom;
            note.style.font_size = 22.0;
            note.style.min_width = 400.0;
            items.push(Item::Note(note));
            y += 132.0;
        }
        let mut x = 0.0;
        let mut height = 0.0_f32;
        for page in row.pages {
            let page = &pages[page - 1];
            let pixels = page.svg.size().unwrap_or_else(|| page.preview.pixel_size());
            let size = pixels * (PAGE_LONG_SIDE / pixels.max_elem());
            let center = at(vec2(x, y) + size * 0.5);
            items.push(Item::Image(
                ImageBlock::new(center, zoom, size, page.preview.clone())
                    .with_svg(page.svg.clone()),
            ));
            x += size.x + COLUMN_GAP;
            height = height.max(size.y);
        }
        y += height + ROW_GAP;
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_layout_starts_a_row_at_each_destination_and_keeps_unmarked_pages() {
        let outline = BTreeMap::from([(2, "Introduction".to_owned()), (7, "Suite".to_owned())]);
        let rows = by_outline(8, &outline);
        assert_eq!(rows[0].pages, [1]);
        assert_eq!(rows[1].pages, [2, 3, 4, 5]);
        assert_eq!(rows[1].title.as_deref(), Some("Introduction"));
        assert_eq!(rows[2].pages, [6]);
        assert_eq!(rows[3].pages, [7, 8]);
    }
}
