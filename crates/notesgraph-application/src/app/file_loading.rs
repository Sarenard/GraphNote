use std::{
    cell::Cell,
    io,
    path::PathBuf,
    sync::Arc,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

use eframe::{App, egui};

use crate::document::{CanvasId, Document, storage::Storage};

use super::{NotesGraph, background::TaskPoll, host::ApplicationHost};

type LoadedFile = (Storage, Document);

struct BoardLoad(Receiver<io::Result<LoadedFile>>);

impl BoardLoad {
    fn start(
        ctx: &egui::Context,
        load: impl FnOnce() -> io::Result<LoadedFile> + Send + 'static,
    ) -> io::Result<Self> {
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        thread::Builder::new()
            .name("notesgraph-open".into())
            .spawn(move || {
                if send.send(load()).is_ok() {
                    ctx.request_repaint();
                }
            })?;
        Ok(Self(receive))
    }

    fn poll(&self) -> TaskPoll<io::Result<LoadedFile>> {
        match self.0.try_recv() {
            Ok(result) => TaskPoll::Complete(result),
            Err(TryRecvError::Empty) => TaskPoll::Pending,
            Err(TryRecvError::Disconnected) => TaskPoll::Complete(Err(io::Error::other(
                "L’ouverture du tableau a été interrompue.",
            ))),
        }
    }
}

pub struct Startup<'a> {
    state: StartupState,
    failed: &'a Cell<bool>,
    host: Arc<dyn ApplicationHost>,
}

enum StartupState {
    Loading(BoardLoad),
    Ready(Box<NotesGraph>),
    Failed(String),
}

impl<'a> Startup<'a> {
    pub fn new(
        ctx: &egui::Context,
        failed: &'a Cell<bool>,
        host: Arc<dyn ApplicationHost>,
    ) -> io::Result<Self> {
        Ok(Self {
            state: StartupState::Loading(BoardLoad::start(ctx, Storage::open)?),
            failed,
            host,
        })
    }
}

impl App for Startup<'_> {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if let StartupState::Ready(app) = &mut self.state {
            app.raw_input_hook(ctx, input);
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let StartupState::Loading(load) = &self.state
            && let TaskPoll::Complete(result) = load.poll()
        {
            self.state = match result {
                Ok((storage, document)) => {
                    let app = Box::new(NotesGraph::new_with_host(
                        ctx,
                        storage,
                        document,
                        Arc::clone(&self.host),
                    ));
                    StartupState::Ready(app)
                }
                Err(error) => {
                    self.failed.set(true);
                    eprintln!("NotesGraph : impossible d’ouvrir le tableau. {error}");
                    StartupState::Failed(error.to_string())
                }
            };
        }
        match &mut self.state {
            StartupState::Ready(app) => app.update(ctx, frame),
            StartupState::Loading(_) => {
                egui::CentralPanel::default().show(ctx, |_| {});
                opening_message(ctx, "Ouverture du tableau…");
            }
            StartupState::Failed(error) => {
                let dialog = egui::Modal::new(egui::Id::new("startup_error")).show(ctx, |ui| {
                    ui.label(error.as_str());
                    ui.button("Fermer").clicked()
                });
                if dialog.inner || dialog.should_close() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let StartupState::Ready(app) = &mut self.state {
            app.on_exit(gl);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Destination {
    File,
    Link { id: CanvasId, back: bool },
}

pub(super) struct OpeningFile {
    state: OpeningState,
    destination: Destination,
}

enum OpeningState {
    Loading(BoardLoad),
    WaitingForCurrentSave(LoadedFile),
    Finished,
}

impl NotesGraph {
    pub(super) fn start_file_open(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        destination: Destination,
    ) -> io::Result<()> {
        let cached = self
            .recent_files
            .iter()
            .position(|entry| entry.path == path)
            .and_then(|index| self.recent_files.remove(index));
        let load = BoardLoad::start(ctx, move || {
            let (storage, mut document) = Storage::open_file(path, cached)?;
            if let Destination::Link { id, .. } = destination {
                document.activate(id)?;
            }
            Ok((storage, document))
        })?;
        self.opening_file = Some(OpeningFile {
            state: OpeningState::Loading(load),
            destination,
        });
        self.storage.expedite_save();
        ctx.request_repaint();
        Ok(())
    }

    pub(super) fn poll_file_open(&mut self, ctx: &egui::Context) {
        let Some(mut opening) = self.opening_file.take() else {
            return;
        };
        match opening.advance(ctx, self) {
            Ok(true) => {}
            Ok(false) => self.opening_file = Some(opening),
            Err(error) => self.file_error = Some(error.to_string()),
        }
    }

    pub(super) fn show_file_open(&self, ctx: &egui::Context) {
        if let Some(opening) = &self.opening_file {
            let message = match &opening.state {
                OpeningState::Loading(_) => "Ouverture du tableau…",
                OpeningState::WaitingForCurrentSave(_) => "Enregistrement du tableau actuel…",
                OpeningState::Finished => "Finalisation de l’ouverture…",
            };
            opening_message(ctx, message);
        }
    }
}

impl OpeningFile {
    fn advance(&mut self, ctx: &egui::Context, app: &mut NotesGraph) -> io::Result<bool> {
        if let OpeningState::Loading(load) = &self.state
            && let TaskPoll::Complete(result) = load.poll()
        {
            self.state = OpeningState::WaitingForCurrentSave(result?);
        }
        if matches!(self.state, OpeningState::Loading(_)) {
            return Ok(false);
        }
        if !app
            .storage
            .ready_to_switch(ctx, &app.document, &app.edits)?
        {
            return Ok(false);
        }

        let OpeningState::WaitingForCurrentSave((storage, document)) =
            std::mem::replace(&mut self.state, OpeningState::Finished)
        else {
            return Ok(true);
        };
        match self.destination {
            Destination::File if app.storage.path().is_file() => {
                app.history.push(app.current_location());
            }
            Destination::Link { back: true, .. } => {
                app.history.pop();
            }
            Destination::Link { back: false, .. } => {
                app.history.push(app.current_location());
            }
            Destination::File => {}
        }
        app.replace_file(ctx, storage, document);
        if matches!(self.destination, Destination::Link { .. }) {
            app.storage.changed();
        }
        Ok(true)
    }
}

fn opening_message(ctx: &egui::Context, message: &str) {
    egui::Modal::new(egui::Id::new("opening_file")).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(message);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn opening_waits_for_the_current_board_to_save_before_switching() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("Premier.notesgraph");
        let second = directory.path().join("Second.notesgraph");
        let document = Document::default();
        let storage = Storage::save_as(first.clone(), &document, false).unwrap();
        drop(Storage::save_as(second.clone(), &document, false).unwrap());

        let ctx = egui::Context::default();
        let mut app = NotesGraph::new(&ctx, storage, document);
        app.document.active_mut().name = "Modification en cours".into();
        app.storage.changed();
        app.start_file_open(&ctx, second.clone(), Destination::File)
            .unwrap();
        assert_eq!(app.storage.path(), first);

        let deadline = Instant::now() + Duration::from_secs(5);
        while app.opening_file.is_some() {
            app.poll_file_open(&ctx);
            assert!(Instant::now() < deadline, "ouverture en arrière-plan");
            thread::sleep(Duration::from_millis(2));
        }
        assert!(app.file_error.is_none());
        assert_eq!(app.storage.path(), second);
        assert_eq!(app.recent_files.front().unwrap().path, first);
        assert_eq!(
            Storage::read_file(&first).unwrap().active().name,
            "Modification en cours"
        );
    }
}
