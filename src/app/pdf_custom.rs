use std::{
    io,
    path::Path,
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError},
    },
};

use egui::{Align2, FontId, Frame, ScrollArea, Sense, Stroke, Ui, Vec2, vec2};

use crate::board::items::RasterImage;

use super::{
    background,
    pdf_layout::{self, PageRow},
    pdf_source::{self, RenderProgress},
};

pub(super) struct CustomLayout {
    rows: Vec<PageRow>,
    thumbnails: Thumbnails,
}

enum Thumbnails {
    NotStarted,
    Loading(ThumbnailJob),
    Ready(Vec<RasterImage>),
    Failed,
}

struct ThumbnailJob {
    worker: Receiver<io::Result<Vec<RasterImage>>>,
    progress: Arc<RenderProgress>,
}

impl Drop for ThumbnailJob {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

struct DraggedPage(usize);

impl CustomLayout {
    pub(super) fn new(pages: usize) -> Self {
        Self {
            rows: pdf_layout::grid(pages, 4),
            thumbnails: Thumbnails::NotStarted,
        }
    }

    pub(super) fn rows(&self) -> Vec<PageRow> {
        self.rows
            .iter()
            .filter(|row| !row.pages.is_empty())
            .map(|row| PageRow {
                title: None,
                pages: row.pages.clone(),
            })
            .collect()
    }

    pub(super) fn show(&mut self, ui: &mut Ui, path: &Path, pages: usize, columns: usize) {
        self.update_thumbnails(ui, path, pages);
        ui.label("Glissez une page avant une autre ou déposez-la en bout de ligne.");
        ui.horizontal(|ui| {
            if ui.button("Ajouter une ligne").clicked() {
                self.rows.push(PageRow {
                    title: None,
                    pages: Vec::new(),
                });
                ui.ctx().request_repaint();
            }
            if ui.button("Répartir en grille").clicked() {
                self.rows = pdf_layout::grid(pages, columns);
            }
            match &self.thumbnails {
                Thumbnails::Loading(_) => {
                    ui.spinner();
                }
                Thumbnails::Failed => {
                    ui.label("Aperçu indisponible");
                }
                _ => {}
            }
        });
        let mut moved = None;
        let mut remove = None;
        ScrollArea::both().max_height(280.0).show(ui, |ui| {
            for (row_index, row) in self.rows.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(format!("Ligne {}", row_index + 1));
                    for &page in &row.pages {
                        let thumbnail = match &self.thumbnails {
                            Thumbnails::Ready(images) => images.get(page - 1),
                            _ => None,
                        };
                        let tile = ui.dnd_drag_source(
                            ui.id().with(("pdf_page", page)),
                            DraggedPage(page),
                            |ui| page_tile(ui, page, thumbnail),
                        );
                        if tile.response.dnd_hover_payload::<DraggedPage>().is_some() {
                            ui.painter().vline(
                                tile.response.rect.left(),
                                tile.response.rect.y_range(),
                                Stroke::new(2.0_f32, ui.visuals().selection.stroke.color),
                            );
                        }
                        if let Some(payload) = tile.response.dnd_release_payload::<DraggedPage>() {
                            moved = Some((payload.0, row_index, Some(page)));
                        }
                    }
                    let (_, dropped) =
                        ui.dnd_drop_zone::<DraggedPage, _>(Frame::new().inner_margin(6), |ui| {
                            ui.label("Déposer ici");
                        });
                    if let Some(payload) = dropped {
                        moved = Some((payload.0, row_index, None));
                    }
                    if row.pages.is_empty() && ui.button("Retirer la ligne").clicked() {
                        remove = Some(row_index);
                    }
                });
            }
        });
        if let Some((page, row, before)) = moved {
            move_page(&mut self.rows, page, row, before);
        }
        if let Some(row) = remove {
            self.rows.remove(row);
        }
    }

    fn update_thumbnails(&mut self, ui: &Ui, path: &Path, pages: usize) {
        if matches!(self.thumbnails, Thumbnails::NotStarted) {
            let path = path.to_path_buf();
            let progress = Arc::new(RenderProgress::default());
            let rendering = Arc::clone(&progress);
            self.thumbnails =
                match background::start(ui.ctx(), "notesgraph-pdf-thumbnails", move || {
                    pdf_source::thumbnails(&path, pages, &rendering)
                }) {
                    Ok(worker) => Thumbnails::Loading(ThumbnailJob { worker, progress }),
                    Err(_) => Thumbnails::Failed,
                };
        }
        if let Thumbnails::Loading(job) = &self.thumbnails {
            match job.worker.try_recv() {
                Ok(Ok(images)) => {
                    RasterImage::preload(&images);
                    self.thumbnails = Thumbnails::Ready(images);
                }
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    self.thumbnails = Thumbnails::Failed
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }
}

fn page_tile(ui: &mut Ui, page: usize, image: Option<&RasterImage>) {
    let (rect, _) = ui.allocate_exact_size(vec2(66.0, 100.0), Sense::hover());
    let paper = rect.shrink(2.0);
    ui.painter()
        .rect_filled(paper, 4.0, ui.visuals().extreme_bg_color);
    let mut thumbnail = paper.shrink(5.0);
    thumbnail.max.y -= 16.0;
    if let Some(image) = image {
        image.paint_thumbnail(ui.painter(), thumbnail);
    }
    ui.painter().text(
        paper.center_bottom() - Vec2::new(0.0, 3.0),
        Align2::CENTER_BOTTOM,
        page,
        FontId::proportional(13.0),
        ui.visuals().text_color(),
    );
}

fn move_page(rows: &mut [PageRow], page: usize, target: usize, before: Option<usize>) {
    if before == Some(page) {
        return;
    }
    let Some((source, position)) = rows.iter_mut().find_map(|row| {
        let position = row.pages.iter().position(|&entry| entry == page)?;
        Some((row, position))
    }) else {
        return;
    };
    source.pages.remove(position);
    let row = &mut rows[target].pages;
    let position = before
        .and_then(|before| row.iter().position(|&page| page == before))
        .unwrap_or(row.len());
    row.insert(position, page);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_pages_reorders_them_within_and_between_rows() {
        let mut layout = CustomLayout::new(6);
        layout.rows.push(PageRow {
            title: None,
            pages: Vec::new(),
        });
        move_page(&mut layout.rows, 3, 0, Some(1));
        move_page(&mut layout.rows, 1, 1, None);
        move_page(&mut layout.rows, 6, 2, None);
        move_page(&mut layout.rows, 5, 2, Some(6));
        let rows = layout.rows();
        assert_eq!(rows[0].pages, [3, 2, 4]);
        assert_eq!(rows[1].pages, [1]);
        assert_eq!(rows[2].pages, [5, 6]);
    }
}
