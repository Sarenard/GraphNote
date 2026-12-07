use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::Duration,
};

use egui::{self, Context, Id, Modal, ScrollArea, TextEdit, Vec2, vec2};

use crate::board::items::RasterImage;

use super::{
    NotesGraph,
    pdf_layout::{self, PageRow},
    pdf_source::{self, PdfInfo, RenderProgress},
};

pub(super) enum PdfImport {
    Inspecting(PathBuf, Receiver<io::Result<PdfInfo>>),
    Choosing(ImportOptions),
    Rendering(Vec<PageRow>, RenderJob),
}

pub(super) struct RenderJob {
    pages: usize,
    progress: Arc<RenderProgress>,
    worker: Receiver<io::Result<Vec<RasterImage>>>,
}

impl Drop for RenderJob {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Vertical,
    Grid,
    Outline,
    Custom,
}

pub(super) struct ImportOptions {
    path: PathBuf,
    info: PdfInfo,
    layout: Layout,
    columns: usize,
    custom: Vec<String>,
    error: Option<String>,
}

impl PdfImport {
    pub(super) fn start(ctx: &Context, path: PathBuf) -> io::Result<Self> {
        let source = path.clone();
        let receiver = work(ctx, move || pdf_source::inspect(&source))?;
        Ok(Self::Inspecting(path, receiver))
    }
}

impl NotesGraph {
    pub(super) fn show_pdf_import(&mut self, ctx: &Context) {
        let Some(import) = self.pdf_import.take() else {
            return;
        };
        let result = match import {
            PdfImport::Inspecting(path, worker) => match poll(&worker) {
                Ok(Some(info)) => Ok(Some(PdfImport::Choosing(ImportOptions::new(path, info)))),
                Ok(None) => Ok(progress(ctx, "Lecture du PDF…", None)
                    .then_some(PdfImport::Inspecting(path, worker))),
                Err(error) => Err(error),
            },
            PdfImport::Choosing(mut options) => match options.show(ctx) {
                Choice::Pending => Ok(Some(PdfImport::Choosing(options))),
                Choice::Cancel => Ok(None),
                Choice::Import(rows) => {
                    let pages = options.info.pages;
                    let progress = Arc::new(RenderProgress::default());
                    let rendering = Arc::clone(&progress);
                    work(ctx, move || {
                        pdf_source::render(&options.path, pages, &rendering)
                    })
                    .map(|worker| {
                        Some(PdfImport::Rendering(
                            rows,
                            RenderJob {
                                pages,
                                progress,
                                worker,
                            },
                        ))
                    })
                }
            },
            PdfImport::Rendering(rows, job) => match poll(&job.worker) {
                Ok(Some(pages)) => {
                    self.insert_pdf(rows, pages);
                    Ok(None)
                }
                Ok(None) => Ok(progress(
                    ctx,
                    "Rendu des pages du PDF…",
                    Some((job.progress.completed(), job.pages)),
                )
                .then_some(PdfImport::Rendering(rows, job))),
                Err(error) => Err(error),
            },
        };
        match result {
            Ok(next) => self.pdf_import = next,
            Err(error) => self.file_error = Some(error.to_string()),
        }
    }

    fn insert_pdf(&mut self, rows: Vec<PageRow>, pages: Vec<RasterImage>) {
        let board = self.document.active_mut();
        let zoom = board.camera.zoom;
        let corner = vec2(30.0, 30.0) - self.viewport.size() * 0.5;
        let mut origin = board.camera.center.offset(&zoom.world_delta(corner));
        if let Some(right) = board
            .items()
            .iter()
            .filter_map(|item| item.visibility_bounds())
            .map(|bounds| bounds.max.x)
            .max()
        {
            origin.x = origin.x.max(&right + &zoom.world_length(36.0));
        }

        let items = pdf_layout::place(rows, pages, &origin, zoom);
        board.camera.center = origin.offset(&zoom.world_delta(-corner));
        self.edits.append_items(&mut self.document, items);
        self.selection.clear();
        self.storage.changed();
    }
}

enum Choice {
    Pending,
    Cancel,
    Import(Vec<PageRow>),
}

impl ImportOptions {
    fn new(path: PathBuf, info: PdfInfo) -> Self {
        Self {
            path,
            layout: Layout::Vertical,
            columns: 4,
            custom: pdf_layout::custom_fields(info.pages, 4),
            info,
            error: None,
        }
    }

    fn show(&mut self, ctx: &Context) -> Choice {
        let modal = Modal::new(Id::new("pdf_import")).show(ctx, |ui| {
            ui.set_width(470.0);
            ui.heading("Importer un PDF");
            ui.label(format!(
                "{} · {} page(s)",
                self.path.file_name().unwrap_or_default().to_string_lossy(),
                self.info.pages
            ));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                for (choice, label) in [
                    (Layout::Vertical, "Vertical"),
                    (Layout::Grid, "Grille"),
                    (Layout::Outline, "Sommaire"),
                    (Layout::Custom, "Personnalisé"),
                ] {
                    if ui.selectable_value(&mut self.layout, choice, label).changed() {
                        self.error = None;
                    }
                }
            });
            match self.layout {
                Layout::Vertical => {
                    ui.label("Une page par ligne, dans l’ordre du PDF.");
                }
                Layout::Grid => {
                    ui.add(egui::DragValue::new(&mut self.columns).range(1..=24).suffix(" colonnes"));
                }
                Layout::Outline => {
                    if self.info.outline.is_empty() {
                        ui.label("Aucun signet exploitable. Les pages seront placées verticalement.");
                    } else {
                        ui.label(format!("{} sections détectées. Chaque section commence sur une nouvelle ligne.", self.info.outline.len()));
                    }
                }
                Layout::Custom => self.show_custom(ui),
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Importer").clicked() {
                    let pages = self.info.pages;
                    let rows = match self.layout {
                        Layout::Vertical => pdf_layout::grid(pages, 1),
                        Layout::Grid => pdf_layout::grid(pages, self.columns),
                        Layout::Outline if self.info.outline.is_empty() => pdf_layout::grid(pages, 1),
                        Layout::Outline => pdf_layout::by_outline(pages, &self.info.outline),
                        Layout::Custom => match pdf_layout::custom(pages, &self.custom) {
                            Ok(rows) => rows,
                            Err(error) => {
                                self.error = Some(error);
                                return Choice::Pending;
                            }
                        },
                    };
                    Choice::Import(rows)
                } else if ui.button("Annuler").clicked() {
                    Choice::Cancel
                } else {
                    Choice::Pending
                }
            }).inner
        });
        if modal.should_close() {
            Choice::Cancel
        } else {
            modal.inner
        }
    }

    fn show_custom(&mut self, ui: &mut egui::Ui) {
        ui.label("Saisissez les pages de gauche à droite. Exemple : 4, 1-3.");
        ui.horizontal(|ui| {
            if ui.button("Ajouter une ligne").clicked() {
                self.custom.push(String::new());
            }
            if ui.button("Répartir en grille").clicked() {
                self.custom = pdf_layout::custom_fields(self.info.pages, self.columns);
                self.error = None;
            }
        });
        let mut remove = None;
        let row_height = ui.spacing().interact_size.y;
        ScrollArea::vertical().max_height(205.0).show_rows(
            ui,
            row_height,
            self.custom.len(),
            |ui, range| {
                for index in range {
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().interact_size.y = row_height;
                            ui.add_sized(
                                Vec2::new(72.0, row_height),
                                egui::Label::new(format!("Ligne {}", index + 1)),
                            );
                            if ui
                                .add(
                                    TextEdit::singleline(&mut self.custom[index])
                                        .desired_width(300.0)
                                        .hint_text("Numéros de pages"),
                                )
                                .changed()
                            {
                                self.error = None;
                            }
                            if ui.button("×").on_hover_text("Retirer la ligne").clicked() {
                                remove = Some(index);
                            }
                        });
                    });
                }
            },
        );
        if let Some(index) = remove {
            self.custom.remove(index);
            self.error = None;
        }
    }
}

fn progress(ctx: &Context, message: &str, pages: Option<(usize, usize)>) -> bool {
    let modal = Modal::new(Id::new("pdf_progress")).show(ctx, |ui| {
        if let Some((completed, total)) = pages {
            ui.label(message);
            ui.add(
                egui::ProgressBar::new(completed as f32 / total as f32)
                    .desired_width(280.0)
                    .text(format!("{completed} / {total} pages")),
            );
            ctx.request_repaint_after(Duration::from_millis(80));
        } else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(message);
            });
        }
        ui.button("Annuler").clicked()
    });
    !modal.inner && !modal.should_close()
}

fn work<T: Send + 'static>(
    ctx: &Context,
    action: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<Receiver<io::Result<T>>> {
    let (send, receive) = mpsc::channel();
    let ctx = ctx.clone();
    thread::Builder::new()
        .name("notesgraph-pdf".into())
        .spawn(move || {
            let _ = send.send(action());
            ctx.request_repaint();
        })?;
    Ok(receive)
}

fn poll<T>(worker: &Receiver<io::Result<T>>) -> io::Result<Option<T>> {
    match worker.try_recv() {
        Ok(result) => result.map(Some),
        Err(TryRecvError::Empty) => Ok(None),
        Err(TryRecvError::Disconnected) => Err(io::Error::other("Import PDF interrompu.")),
    }
}
