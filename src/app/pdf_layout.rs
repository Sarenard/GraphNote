use std::collections::BTreeMap;

use egui::{Vec2, vec2};

use crate::board::{
    camera::Zoom,
    coordinates::WorldPoint,
    items::{ImageBlock, Item, NoteKind, RasterImage, TextNote},
};

const COLUMN_GAP: f32 = 24.0;
const ROW_GAP: f32 = 36.0;
const PAGE_LONG_SIDE: f32 = 600.0;

#[derive(Debug)]
pub(super) struct PageRow {
    pub title: Option<String>,
    pages: Vec<usize>,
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

pub(super) fn custom(pages: usize, inputs: &[String]) -> Result<Vec<PageRow>, String> {
    let mut seen = vec![false; pages];
    let mut rows = Vec::new();
    for input in inputs {
        let mut row = Vec::new();
        for part in input.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace()) {
            if part.is_empty() {
                continue;
            }
            let parse = |value: &str| {
                value
                    .parse::<usize>()
                    .ok()
                    .filter(|page| (1..=pages).contains(page))
                    .ok_or_else(|| {
                        format!("Page « {value} » invalide. Utilisez des numéros de 1 à {pages}.")
                    })
            };
            let (first, last) = match part.split_once(['-', '–']) {
                Some((first, last)) => (parse(first)?, parse(last)?),
                None => {
                    let page = parse(part)?;
                    (page, page)
                }
            };
            for offset in 0..=first.abs_diff(last) {
                let page = if first <= last {
                    first + offset
                } else {
                    first - offset
                };
                if std::mem::replace(&mut seen[page - 1], true) {
                    return Err(format!("La page {page} apparaît plusieurs fois."));
                }
                row.push(page);
            }
        }
        if !row.is_empty() {
            rows.push(PageRow {
                title: None,
                pages: row,
            });
        }
    }
    if let Some(missing) = seen.iter().position(|&present| !present) {
        return Err(format!(
            "La page {} manque dans la disposition.",
            missing + 1
        ));
    }
    Ok(rows)
}

pub(super) fn custom_fields(pages: usize, columns: usize) -> Vec<String> {
    grid(pages, columns)
        .into_iter()
        .map(|row| match row.pages.as_slice() {
            [page] => page.to_string(),
            [first, .., last] => format!("{first}-{last}"),
            [] => unreachable!("une ligne contient au moins une page"),
        })
        .collect()
}

pub(super) fn place(
    rows: Vec<PageRow>,
    pages: Vec<RasterImage>,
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
            let raster = &pages[page - 1];
            let size = raster.pixel_size() * (PAGE_LONG_SIDE / raster.pixel_size().max_elem());
            let center = at(vec2(x, y) + size * 0.5);
            items.push(Item::Image(ImageBlock::new(
                center,
                zoom,
                size,
                raster.clone(),
            )));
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
    fn custom_layout_checks_missing_and_duplicate_pages_and_allows_reordering() {
        let rows = custom(5, &["5, 2-1".into(), "3 4".into()]).unwrap();
        assert_eq!(rows[0].pages, [5, 2, 1]);
        assert_eq!(rows[1].pages, [3, 4]);
        assert!(custom(5, &["1-4".into()]).unwrap_err().contains("5 manque"));
        assert!(
            custom(5, &["1-5, 3".into()])
                .unwrap_err()
                .contains("3 apparaît")
        );
    }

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
