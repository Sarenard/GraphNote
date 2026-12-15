use std::{
    io,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use eframe::{
    egui::{
        self, Context, Id, Key, Modal, Pos2, ProgressBar, Rect, Sense, TextureHandle,
        TextureOptions, Ui, Vec2, emath::RectTransform,
    },
    glow,
};

use crate::document::timelapse::Timelapse;
use notesgraph_ui_components::timelapse_render::{Renderer, View, preview_image};

use super::{
    NotesGraph,
    file_picker::PickerMode,
    theme::{ACCENT, Palette},
    timelapse_crop::{CropEditor, UNIT_RECT},
    timelapse_video::Video,
};

const REPLAY_BUDGET: Duration = Duration::from_millis(6);
const ASSET_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_DELAY: Duration = Duration::from_millis(16);

pub(super) struct TimelapseStudio {
    timeline: Timelapse,
    view: View,
    selection_area: Option<Rect>,
    crop: Option<(Rect, View)>,
    crop_editor: CropEditorState,
    renderer: Option<Renderer>,
    render_wait: RenderWaitState,
    cursor: usize,
    start: usize,
    end: usize,
    fps: u32,
    preview: Option<(usize, TextureHandle)>,
    export: ExportState,
    outcome: StudioOutcome,
}

struct Export {
    video: Video,
    next: usize,
    frame: FrameSubmission,
}

enum ExportState {
    Idle,
    Encoding(Export),
}

enum FrameSubmission {
    NeedsPixels,
    Backpressured(Vec<u8>),
}

enum RenderWaitState {
    Ready,
    Waiting { step: usize, since: Instant },
}

enum CropEditorState {
    Closed,
    Editing(CropEditor),
}

enum StudioOutcome {
    Ready,
    Failed(String),
    Saved(PathBuf),
}

impl CropEditorState {
    fn is_editing(&self) -> bool {
        matches!(self, Self::Editing(_))
    }

    fn close(&mut self) -> Option<CropEditor> {
        match std::mem::replace(self, Self::Closed) {
            Self::Editing(editor) => Some(editor),
            Self::Closed => None,
        }
    }
}

impl NotesGraph {
    pub(super) fn open_timelapse(&mut self, ctx: &Context) {
        self.open_timelapse_with_items(ctx, None);
    }

    pub(super) fn open_timelapse_for_items(&mut self, ctx: &Context, indices: Vec<usize>) {
        self.open_timelapse_with_items(ctx, Some(indices));
    }

    fn open_timelapse_with_items(&mut self, ctx: &Context, selected: Option<Vec<usize>>) {
        let viewport = self.viewport;
        if !viewport.is_positive() {
            return;
        }
        let board = self.document.active();
        let indices = selected
            .as_deref()
            .map(<[usize]>::to_vec)
            .unwrap_or_else(|| self.selection.indices().collect());
        let palette = Palette::new(self.document.dark);
        let projector = board.camera.projector(viewport);
        let area = indices
            .iter()
            .copied()
            .filter_map(|index| board.items().get(index)?.visibility_bounds())
            .fold(Rect::NOTHING, |area, bounds| {
                area.union(Rect::from_min_max(
                    projector.project(&bounds.min),
                    projector.project(&bounds.max),
                ))
            })
            .expand(20.0)
            .intersect(viewport);
        let selection_area = area
            .is_positive()
            .then(|| RectTransform::from_to(viewport, UNIT_RECT).transform_rect(area));
        let view = View::new(board, palette, viewport);
        let timeline = Timelapse::new(&self.document, &self.edits);
        let current_cursor = timeline.current_step();
        let last = timeline.last_step();
        let (start, end) = selected
            .as_ref()
            .and_then(|_| timeline.item_creation_range(indices))
            .unwrap_or((0, last));
        let cursor = if selected.is_some() {
            start
        } else {
            current_cursor
        };
        self.timelapse = Some(TimelapseStudio {
            timeline,
            crop: selection_area.map(|area| (area, view.cropped(area))),
            view,
            selection_area,
            crop_editor: CropEditorState::Closed,
            renderer: None,
            render_wait: RenderWaitState::Ready,
            cursor,
            start,
            end,
            fps: 12,
            preview: None,
            export: ExportState::Idle,
            outcome: StudioOutcome::Ready,
        });
        ctx.request_repaint();
    }

    pub(super) fn start_timelapse_export(
        &mut self,
        ctx: &Context,
        path: PathBuf,
        replace: bool,
    ) -> io::Result<()> {
        let studio = self
            .timelapse
            .as_mut()
            .expect("fenêtre de timelapse ouverte");
        let video = Video::start(ctx, path, replace, studio.active_view().size, studio.fps)?;
        studio.export = ExportState::Encoding(Export {
            video,
            next: studio.start,
            frame: FrameSubmission::NeedsPixels,
        });
        studio.render_wait = RenderWaitState::Ready;
        studio.outcome = StudioOutcome::Ready;
        ctx.request_repaint();
        Ok(())
    }

    pub(super) fn show_timelapse(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if self.file_picker.is_some() {
            return;
        }
        let Some(studio) = &mut self.timelapse else {
            return;
        };
        let result = if let Some(gl) = frame.gl() {
            studio.update(ctx, gl)
        } else {
            Err(io::Error::other("Le rendu du timelapse nécessite OpenGL."))
        };
        if let Err(error) = result {
            studio.outcome = StudioOutcome::Failed(error.to_string());
        }
        let dialog = Modal::new(Id::new("notesgraph-timelapse")).show(ctx, |ui| studio.show(ui));
        match dialog.inner {
            Action::Export => {
                if let Err(error) = self.choose_file(ctx, PickerMode::Video) {
                    self.file_error = Some(error.to_string());
                }
            }
            Action::CancelExport => {
                studio.export = ExportState::Idle;
                studio.render_wait = RenderWaitState::Ready;
                ctx.request_repaint();
            }
            Action::Close => self.timelapse = None,
            Action::None if dialog.should_close() && matches!(studio.export, ExportState::Idle) => {
                if studio.crop_editor.close().is_some() {
                    studio.invalidate_preview(ctx);
                } else {
                    self.timelapse = None;
                }
            }
            Action::None => {}
        }
    }
}

enum Action {
    None,
    Close,
    Export,
    CancelExport,
}

impl TimelapseStudio {
    fn active_view(&self) -> &View {
        if !self.crop_editor.is_editing()
            && let Some((_, view)) = &self.crop
        {
            view
        } else {
            &self.view
        }
    }

    fn invalidate_preview(&mut self, ctx: &Context) {
        self.preview = None;
        self.render_wait = RenderWaitState::Ready;
        if matches!(self.outcome, StudioOutcome::Failed(_)) {
            self.outcome = StudioOutcome::Ready;
        }
        ctx.request_repaint();
    }

    fn update(&mut self, ctx: &Context, gl: &Arc<glow::Context>) -> io::Result<()> {
        if let ExportState::Encoding(mut export) =
            std::mem::replace(&mut self.export, ExportState::Idle)
        {
            match export.video.poll()? {
                super::background::TaskPoll::Complete(path) => {
                    self.outcome = StudioOutcome::Saved(path);
                    self.render_wait = RenderWaitState::Ready;
                }
                super::background::TaskPoll::Pending => {
                    self.render_export(ctx, gl, &mut export)?;
                    self.export = ExportState::Encoding(export);
                }
            }
            return Ok(());
        }
        if matches!(self.outcome, StudioOutcome::Failed(_))
            || self
                .preview
                .as_ref()
                .is_some_and(|(step, _)| *step == self.cursor)
        {
            return Ok(());
        }
        if let Some(pixels) = self.render(ctx, gl, self.cursor)? {
            let image = preview_image(pixels, self.active_view().size);
            if let Some((step, texture)) = &mut self.preview {
                texture.set(image, TextureOptions::LINEAR);
                *step = self.cursor;
            } else {
                let texture =
                    ctx.load_texture("Aperçu du timelapse", image, TextureOptions::LINEAR);
                self.preview = Some((self.cursor, texture));
            }
        }
        Ok(())
    }

    fn render_export(
        &mut self,
        ctx: &Context,
        gl: &Arc<glow::Context>,
        export: &mut Export,
    ) -> io::Result<()> {
        if export.next > self.end {
            return Ok(());
        }
        let pixels = match std::mem::replace(&mut export.frame, FrameSubmission::NeedsPixels) {
            FrameSubmission::Backpressured(pixels) => Some(pixels),
            FrameSubmission::NeedsPixels => self.render(ctx, gl, export.next)?,
        };
        if let Some(pixels) = pixels {
            match export.video.send(pixels)? {
                Some(pixels) => {
                    export.frame = FrameSubmission::Backpressured(pixels);
                    ctx.request_repaint_after(RETRY_DELAY);
                }
                None => {
                    export.next += 1;
                    if export.next > self.end {
                        export.video.finish_frames();
                    }
                    ctx.request_repaint();
                }
            }
        }
        Ok(())
    }

    fn render(
        &mut self,
        ctx: &Context,
        gl: &Arc<glow::Context>,
        step: usize,
    ) -> io::Result<Option<Vec<u8>>> {
        if !self.timeline.seek(step, REPLAY_BUDGET)? {
            ctx.request_repaint();
            return Ok(None);
        }
        let view = if !self.crop_editor.is_editing()
            && let Some((_, view)) = &self.crop
        {
            view
        } else {
            &self.view
        };
        if self.renderer.is_none() {
            self.renderer = Some(Renderer::new(gl, view.size)?);
        }
        let renderer = self.renderer.as_mut().expect("moteur de rendu initialisé");
        if let Some(pixels) = renderer.render(view, self.timeline.board())? {
            self.render_wait = RenderWaitState::Ready;
            return Ok(Some(pixels));
        }
        let now = Instant::now();
        if !matches!(self.render_wait, RenderWaitState::Waiting { step: waiting, .. } if waiting == step)
        {
            self.render_wait = RenderWaitState::Waiting { step, since: now };
        }
        if matches!(self.render_wait, RenderWaitState::Waiting { since, .. } if now - since >= ASSET_TIMEOUT)
        {
            return Err(io::Error::other(
                "Le rendu des images ou des notes a dépassé le délai d’attente.",
            ));
        }
        ctx.request_repaint_after(RETRY_DELAY);
        Ok(None)
    }

    fn show(&mut self, ui: &mut Ui) -> Action {
        let size = self.active_view().size;
        let screen = ui.ctx().content_rect().size();
        let image_size = Vec2::new(size[0] as f32, size[1] as f32);
        let area = Vec2::new(
            (screen.x - 64.0).clamp(360.0, 900.0),
            (screen.y - 245.0).max(120.0),
        );
        let preview_size = image_size * (area / image_size).min_elem();
        ui.set_width(area.x);
        ui.horizontal_wrapped(|ui| {
            ui.heading("Timelapse");
            if self.crop_editor.is_editing() {
                ui.label("Glissez sur l’aperçu pour tracer le cadre.");
            }
        });
        ui.vertical_centered(|ui| {
            if let Some((_, texture)) = &self.preview {
                let mut image = egui::Image::new((texture.id(), preview_size));
                if self.crop_editor.is_editing() {
                    image = image.sense(Sense::drag());
                }
                let response = ui.add(image);
                if let CropEditorState::Editing(editor) = &mut self.crop_editor {
                    editor.show(ui, &response);
                }
            } else {
                let (rect, _) = ui.allocate_exact_size(preview_size, egui::Sense::hover());
                if !matches!(self.outcome, StudioOutcome::Failed(_)) {
                    egui::Spinner::new().paint_at(ui, rect);
                }
            }
        });
        if let ExportState::Encoding(export) = &self.export {
            let done = export.next - self.start;
            let total = self.end - self.start + 1;
            let label = if done == total {
                "Finalisation du MP4…".into()
            } else {
                format!("Export vidéo · {done} / {total} images")
            };
            ui.add(ProgressBar::new(done as f32 / total as f32).text(label));
            return if ui.button("Annuler l’export").clicked() {
                Action::CancelExport
            } else {
                Action::None
            };
        }

        let last = self.timeline.last_step();
        let previous = self.cursor;
        timeline_bar(ui, &mut self.cursor, self.start, self.end, last);
        ui.horizontal(|ui| {
            ui.add_enabled(
                last > 0,
                egui::DragValue::new(&mut self.cursor).range(0..=last),
            );
            let (title, timestamp) = self.timeline.description(self.cursor);
            ui.label(format!("/ {last} · {title}"));
            if let Some(date) = timestamp
                .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms.try_into().ok()?))
            {
                ui.label(date.format("%d/%m/%Y · %H:%M:%S UTC").to_string());
            }
            if !matches!(self.outcome, StudioOutcome::Failed(_))
                && self
                    .preview
                    .as_ref()
                    .is_some_and(|(step, _)| *step != self.cursor)
            {
                ui.spinner();
                ui.label("Mise à jour de l’aperçu…");
            }
        });
        if self.cursor != previous {
            if matches!(self.outcome, StudioOutcome::Failed(_)) {
                self.outcome = StudioOutcome::Ready;
            }
            self.render_wait = RenderWaitState::Ready;
            ui.ctx().request_repaint();
        }
        if let CropEditorState::Editing(editor) = &self.crop_editor {
            let (apply, cancel) = ui
                .horizontal(|ui| {
                    let apply = ui
                        .add_enabled(
                            editor.area.is_some(),
                            egui::Button::new("Appliquer le cadre"),
                        )
                        .clicked();
                    (apply, ui.button("Annuler").clicked())
                })
                .inner;
            if apply && let Some(area) = editor.area {
                self.crop = Some((area, self.view.cropped(area)));
            }
            if apply || cancel {
                self.crop_editor = CropEditorState::Closed;
                self.invalidate_preview(ui.ctx());
            }
            return Action::None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(format!("Début · {}", self.start))
                .on_hover_text("Utiliser la position actuelle comme début")
                .clicked()
            {
                self.start = self.cursor;
                self.end = self.end.max(self.start);
            }
            if ui
                .button(format!("Fin · {}", self.end))
                .on_hover_text("Utiliser la position actuelle comme fin")
                .clicked()
            {
                self.end = self.cursor;
                self.start = self.start.min(self.end);
            }
            ui.add(
                egui::DragValue::new(&mut self.fps)
                    .range(1..=60)
                    .suffix(" images/s"),
            );
            let duration = (self.end - self.start + 1) as f32 / self.fps as f32;
            ui.label(format!("{duration:.2} s · {} × {}", size[0], size[1]));
        });
        match &self.outcome {
            StudioOutcome::Ready => {}
            StudioOutcome::Failed(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            StudioOutcome::Saved(path) => {
                ui.label(format!("Vidéo enregistrée dans {}", path.display()));
            }
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(last > 0, egui::Button::new("Exporter en MP4…"))
                .clicked()
            {
                Action::Export
            } else {
                if ui.button("Recadrer…").clicked() {
                    self.crop_editor = CropEditorState::Editing(CropEditor::new(
                        self.crop.as_ref().map(|(area, _)| *area),
                    ));
                    self.invalidate_preview(ui.ctx());
                }
                if let Some(area) = self.selection_area
                    && self
                        .crop
                        .as_ref()
                        .is_none_or(|(current, _)| *current != area)
                    && ui.button("Zone de la sélection").clicked()
                {
                    self.crop = Some((area, self.view.cropped(area)));
                    self.invalidate_preview(ui.ctx());
                }
                if self.crop.is_some() && ui.button("Vue entière").clicked() {
                    self.crop = None;
                    self.invalidate_preview(ui.ctx());
                }
                if ui.button("Fermer").clicked() {
                    Action::Close
                } else {
                    Action::None
                }
            }
        })
        .inner
    }
}

fn timeline_bar(ui: &mut Ui, cursor: &mut usize, start: usize, end: usize, last: usize) {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 22.0),
        Sense::click_and_drag(),
    );
    let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 12.0, 6.0));
    if last > 0 {
        if let Some(pointer) = response.interact_pointer_pos() {
            let position = (pointer.x - track.left()) / track.width();
            *cursor =
                ((f64::from(position.clamp(0.0, 1.0)) * last as f64).round() as usize).min(last);
        }
        if response.has_focus() {
            ui.input(|input| {
                if input.key_pressed(Key::ArrowLeft) {
                    *cursor = cursor.saturating_sub(1);
                }
                if input.key_pressed(Key::ArrowRight) {
                    *cursor = (*cursor + 1).min(last);
                }
            });
        }
        response.on_hover_text("Cliquer ou glisser pour parcourir les modifications");
    }

    let x = |step: usize| track.left() + track.width() * (step as f32 / last.max(1) as f32);
    let painter = ui.painter();
    painter.rect_filled(track, 3.0, ui.visuals().widgets.inactive.bg_fill);
    painter.rect_filled(
        Rect::from_min_max(
            Pos2::new(x(start) - 2.0, track.top()),
            Pos2::new(x(end) + 2.0, track.bottom()),
        ),
        3.0,
        ACCENT,
    );
    painter.circle_filled(
        Pos2::new(x(*cursor), track.center().y),
        5.5,
        ui.visuals().strong_text_color(),
    );
}
