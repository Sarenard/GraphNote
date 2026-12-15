use std::{
    io,
    path::{Path, PathBuf},
};

use eframe::egui::{self, Key, Modifiers};

use crate::document::{Document, ROOT, storage::Storage};

use super::{
    NotesGraph,
    application::CloseState,
    file_loading::Destination,
    file_picker::{FilePicker, Pick, PickerMode},
    journey_map::JourneyMapImport,
    pdf::PdfImport,
    theme::Palette,
};

#[derive(Clone, Copy)]
pub(super) enum FileAction {
    New,
    Open,
    Save,
    SaveAs,
    ImportJourneyMap,
    Timelapse,
}

impl FileAction {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::New => "Nouveau…",
            Self::Open => "Ouvrir…",
            Self::Save => "Enregistrer",
            Self::SaveAs => "Enregistrer sous…",
            Self::ImportJourneyMap => "Importer une carte Minecraft…",
            Self::Timelapse => "Timelapse…",
        }
    }

    pub(super) fn shortcut(self) -> Option<egui::KeyboardShortcut> {
        let command = Modifiers::COMMAND;
        Some(match self {
            Self::New => egui::KeyboardShortcut::new(command, Key::N),
            Self::Open => egui::KeyboardShortcut::new(command, Key::O),
            Self::Save => egui::KeyboardShortcut::new(command, Key::S),
            Self::SaveAs => egui::KeyboardShortcut::new(command | Modifiers::SHIFT, Key::S),
            Self::ImportJourneyMap | Self::Timelapse => return None,
        })
    }
}

impl NotesGraph {
    pub fn import_pdf(&mut self, ctx: &egui::Context, path: PathBuf) -> io::Result<()> {
        self.pdf_import = Some(PdfImport::start(ctx, path.canonicalize()?)?);
        Ok(())
    }

    pub(super) fn update_title(&self, ctx: &egui::Context) {
        let name = self
            .storage
            .path()
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let title = if self.document.active_id() == ROOT {
            format!("{name} — NotesGraph")
        } else {
            format!("{} · {name} — NotesGraph", self.document.active().name)
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
    }

    pub(super) fn handle_file_action(
        &mut self,
        ctx: &egui::Context,
        action: FileAction,
    ) -> io::Result<()> {
        let mode = match action {
            FileAction::Save => {
                self.storage.changed();
                self.storage.expedite_save();
                return Ok(());
            }
            FileAction::New => PickerMode::New,
            FileAction::Open => PickerMode::Open,
            FileAction::SaveAs => PickerMode::SaveAs,
            FileAction::ImportJourneyMap => {
                self.journey_map_import = Some(JourneyMapImport::start(ctx));
                ctx.request_repaint();
                return Ok(());
            }
            FileAction::Timelapse => {
                self.open_timelapse(ctx);
                return Ok(());
            }
        };
        self.choose_file(ctx, mode)
    }

    pub(super) fn choose_file(&mut self, ctx: &egui::Context, mode: PickerMode) -> io::Result<()> {
        let directory = self
            .storage
            .path()
            .parent()
            .unwrap_or_else(|| Path::new("."));
        self.file_picker = Some(FilePicker::start(ctx, mode, directory, self.host.as_ref())?);
        Ok(())
    }

    pub(super) fn show_file_picker(&mut self, ctx: &egui::Context) {
        let Some(picker) = &self.file_picker else {
            return;
        };
        let mode = picker.mode;
        let result = picker.poll();
        if matches!(result, Ok(Pick::Pending)) {
            return;
        }
        self.file_picker = None;
        let result = result.and_then(|pick| {
            if let Pick::Ready { path, replace } = pick {
                self.use_file(ctx, mode, path, replace)
            } else {
                Ok(())
            }
        });
        if let Err(error) = result {
            if mode == PickerMode::Link
                && let Some(editor) = &mut self.link_editor
            {
                editor.error = Some(error.to_string());
            } else {
                self.file_error = Some(error.to_string());
            }
        }
        ctx.request_repaint();
    }

    fn use_file(
        &mut self,
        ctx: &egui::Context,
        mode: PickerMode,
        path: PathBuf,
        replace: bool,
    ) -> io::Result<()> {
        if mode == PickerMode::Open && super::is_pdf(&path) {
            return self.import_pdf(ctx, path);
        }
        let path = if mode == PickerMode::Video {
            path
        } else {
            Storage::canonical_path(&path)?
        };
        match mode {
            PickerMode::Open => {
                if path != self.storage.path() {
                    self.start_file_open(ctx, path, Destination::File)?;
                }
            }
            PickerMode::New => {
                if path == self.storage.path() {
                    return Err(io::Error::other("Choisissez un nouveau nom de fichier."));
                }
                self.flush_current()?;
                let document = Document::default();
                let storage = Storage::save_as_with_history(
                    path,
                    &document,
                    None,
                    false,
                    self.preferences.compress_saves,
                )?;
                if self.storage.path().is_file() {
                    self.history.push(self.current_location());
                }
                self.replace_file(ctx, storage, document);
            }
            PickerMode::SaveAs => {
                if path == self.storage.path() {
                    self.storage.changed();
                    self.flush_current()?;
                } else {
                    let storage = Storage::save_as_with_history(
                        path,
                        &self.document,
                        Some(&self.edits),
                        replace,
                        self.preferences.compress_saves,
                    )?;
                    for location in &mut self.history {
                        if location.file.as_deref() == Some(self.storage.path()) {
                            location.file = Some(storage.path().to_path_buf());
                        }
                    }
                    self.storage = storage;
                    self.update_title(ctx);
                }
            }
            PickerMode::Link => {
                if let Some(editor) = &mut self.link_editor {
                    if path == self.storage.path() {
                        editor.use_local(None);
                    } else {
                        let document = Storage::read_file(&path)?;
                        editor.use_external(path, &document, None);
                    }
                }
            }
            PickerMode::Video => self.start_timelapse_export(ctx, path, replace)?,
            PickerMode::JourneyMap => {
                if let Some(import) = &mut self.journey_map_import {
                    import.use_folder(ctx, path);
                }
            }
        }
        Ok(())
    }

    pub(super) fn flush_current(&mut self) -> io::Result<()> {
        if self.storage.flush(&self.document, Some(&self.edits)) {
            Ok(())
        } else {
            Err(io::Error::other(
                self.storage.error.clone().unwrap_or_default(),
            ))
        }
    }

    pub(super) fn replace_file(
        &mut self,
        ctx: &egui::Context,
        mut storage: Storage,
        mut document: Document,
    ) {
        document.preload_images();
        let edits = document.take_history();
        let mut previous = std::mem::replace(&mut self.document, document);
        previous.saved_history = Some(std::mem::replace(&mut self.edits, edits));
        if let Some(cached) = self.storage.cache_document(previous) {
            self.recent_files.retain(|entry| entry.path != cached.path);
            self.recent_files.push_front(cached);
            self.recent_files.truncate(2);
        }
        storage.set_save_compression(self.preferences.compress_saves);
        self.storage = storage;
        self.history_panel.reset();
        self.history_graph = None;
        self.refresh_canvas(ctx);
    }

    pub(super) fn show_file_error(&mut self, ctx: &egui::Context) {
        let Some(error) = &self.file_error else {
            return;
        };
        let dialog = egui::Modal::new(egui::Id::new("file_error")).show(ctx, |ui| {
            ui.set_width(410.0);
            ui.heading("NotesGraph");
            ui.label(error);
            ui.add_space(8.0);
            ui.button("Fermer").clicked()
        });
        if dialog.inner || dialog.should_close() {
            self.file_error = None;
        }
    }

    pub(super) fn handle_close(&mut self, ctx: &egui::Context) {
        if self.close_state == CloseState::Ready
            && ctx.input(|input| input.viewport().close_requested())
        {
            return;
        }
        if !matches!(self.close_state, CloseState::Discarding | CloseState::Ready)
            && ctx.input(|input| input.viewport().close_requested())
        {
            if !self.finish_inline_note(Palette::new(self.document.dark).ink) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.request_repaint();
                return;
            }
            self.selection.cancel_move(self.document.active_mut());
            self.storage.changed();
            self.storage.expedite_save();
            self.close_state = CloseState::Saving;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.request_repaint();
        }
        if self.close_state == CloseState::Saving {
            if self.storage.error.is_some() || self.history_load_error.is_some() {
                self.close_state = CloseState::SaveFailed;
            } else if !self.storage.history_is_loading() && !self.storage.has_pending_save() {
                self.close_state = CloseState::Ready;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
        }
        if self.close_state != CloseState::SaveFailed {
            return;
        }

        let Some(error) = self.storage.error.as_deref() else {
            self.close_state = CloseState::Ready;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        let dialog = egui::Modal::new(egui::Id::new("save_error")).show(ctx, |ui| {
            ui.set_width(410.0);
            ui.heading("Sauvegarde en échec");
            ui.label(error);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let keep_open = ui.button("Continuer le travail").clicked();
                let discard = ui.button("Quitter sans enregistrer").clicked();
                (keep_open, discard)
            })
            .inner
        });
        if dialog.inner.1 {
            self.close_state = CloseState::Discarding;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if dialog.inner.0 || dialog.should_close() {
            self.close_state = CloseState::Open;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn manual_save_queues_the_latest_edits_for_the_background_writer() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Cours.notesgraph");
        let mut document = Document::default();
        document.active_mut().name = "Version initiale".into();
        let storage = Storage::save_as(path.clone(), &document, false).unwrap();
        let ctx = egui::Context::default();
        let mut app = NotesGraph::new(&ctx, storage, document);

        app.document.active_mut().name = "Première modification".into();
        app.handle_file_action(&ctx, FileAction::Save).unwrap();
        assert_eq!(
            Storage::read_file(&path).unwrap().active().name,
            "Version initiale"
        );
        app.storage.autosave(&ctx, &app.document, Some(&app.edits));
        assert!(app.storage.is_saving());

        app.document.active_mut().name = "Dernière modification".into();
        app.handle_file_action(&ctx, FileAction::Save).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !app
            .storage
            .ready_to_switch(&ctx, &app.document, &app.edits)
            .unwrap()
        {
            assert!(Instant::now() < deadline, "sauvegarde en arrière-plan");
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            Storage::read_file(&path).unwrap().active().name,
            "Dernière modification"
        );
    }
}
