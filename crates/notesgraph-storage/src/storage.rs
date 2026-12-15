use std::{
    collections::HashSet,
    ffi::OsString,
    fs::{self, File, Metadata, OpenOptions},
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant, SystemTime},
};

use egui::Context;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use fs2::FileExt;
use serde::Serialize;
use tempfile::NamedTempFile;

use super::{Document, asset_store, history::EditHistory};

pub const EXTENSION: &str = "notesgraph";
const LAST_FILE: &str = "dernier-tableau.json";
const SAVE_DELAY: Duration = Duration::from_millis(400);
const RETRY_DELAY: Duration = Duration::from_secs(5);

pub struct Storage {
    path: PathBuf,
    lock: File,
    import_dir: Option<tempfile::TempDir>,
    compress_saves: bool,
    save_state: SaveState,
    history_state: HistoryLoadState,
    revision: Option<FileRevision>,
    pub error: Option<String>,
}

enum SaveState {
    Idle,
    Scheduled(Instant),
    Retrying(Instant),
    Writing {
        result: Receiver<io::Result<Option<FileRevision>>>,
        queued: Option<Instant>,
    },
}

enum HistoryLoadState {
    Idle,
    Loading(Receiver<io::Result<EditHistory>>),
}

pub struct CachedDocument {
    pub path: PathBuf,
    revision: FileRevision,
    document: Document,
}

#[derive(Clone, PartialEq, Eq)]
struct FileRevision {
    bytes: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl FileRevision {
    fn from_metadata(metadata: &Metadata) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;

        Some(Self {
            bytes: metadata.len(),
            modified: metadata.modified().ok()?,
            #[cfg(unix)]
            identity: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
        })
    }
}

impl Storage {
    pub fn open() -> io::Result<(Self, Document)> {
        let _timing = notesgraph_profiling::time_scope!("open default document");
        Self::open_in(Self::data_directory()?)
    }

    pub fn open_import(source: &Path) -> io::Result<(Self, Document)> {
        let _timing = notesgraph_profiling::time_scope!("prepare PDF import storage");
        let directory = Self::data_directory()?.join("Imports");
        fs::create_dir_all(&directory)?;
        let import_dir = tempfile::Builder::new()
            .prefix("PDF-")
            .tempdir_in(directory)?;
        let name = source
            .file_stem()
            .unwrap_or_else(|| std::ffi::OsStr::new("PDF"));
        let mut filename = name.to_os_string();
        filename.push(".notesgraph");
        let mut storage = Self::lock(Self::canonical_path(&import_dir.path().join(filename))?)?;
        storage.import_dir = Some(import_dir);
        Ok((storage, Document::default()))
    }

    fn data_directory() -> io::Result<PathBuf> {
        Ok(dirs::data_local_dir()
            .ok_or_else(|| io::Error::other("Répertoire de données introuvable"))?
            .join("NotesGraph"))
    }

    fn open_in(directory: PathBuf) -> io::Result<(Self, Document)> {
        fs::create_dir_all(&directory)?;
        let path = Self::canonical_path(&directory.join("Tableau.notesgraph"))?;
        if let Ok(file) = File::open(directory.join(LAST_FILE))
            && let Ok(last) = serde_json::from_reader::<_, OsString>(BufReader::new(file))
            && Path::new(&last).is_absolute()
            && let Ok(last) = Path::new(&last).canonicalize()
            && last != path
            && let Ok(opened) = Self::open_file(last, None)
        {
            return Ok(opened);
        }
        let mut storage = Self::lock(path)?;
        let document = match storage.load(None) {
            Ok(document) => document,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Document::default(),
            Err(error) => return Err(error),
        };
        Ok((storage, document))
    }

    pub fn remember_last_file(&self) -> io::Result<()> {
        self.remember_last_file_in(&Self::data_directory()?)
    }

    fn remember_last_file_in(&self, directory: &Path) -> io::Result<()> {
        if self.import_dir.is_some() || !self.path.is_file() {
            return Ok(());
        }
        fs::create_dir_all(directory)?;
        let mut output = NamedTempFile::new_in(directory)?;
        serde_json::to_writer(output.as_file_mut(), self.path.as_os_str())?;
        output.as_file().sync_all()?;
        output.persist(directory.join(LAST_FILE))?;
        Ok(())
    }

    pub fn canonical_path(path: &Path) -> io::Result<PathBuf> {
        match path.canonicalize() {
            Ok(path) => Ok(path),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let name = path
                    .file_name()
                    .ok_or_else(|| io::Error::other("Nom de fichier manquant"))?;
                let parent = path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                Ok(parent.canonicalize()?.join(name))
            }
            Err(error) => Err(error),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn open_file(
        path: PathBuf,
        cached: Option<CachedDocument>,
    ) -> io::Result<(Self, Document)> {
        let _timing = notesgraph_profiling::time_scope!("open board file");
        if !path.is_file() {
            return Err(io::Error::other(format!(
                "Fichier de tableau inaccessible ({})",
                path.display()
            )));
        }
        let mut storage = Self::lock(path)?;
        let document = storage.load(cached)?;
        Ok((storage, document))
    }

    fn load(&mut self, cached: Option<CachedDocument>) -> io::Result<Document> {
        let _timing = notesgraph_profiling::time_scope!("read board document");
        let (file, metadata) = Self::open_board_file(&self.path)?;
        self.revision = FileRevision::from_metadata(&metadata);
        let mut document = if let Some(cached) = cached
            && cached.path == self.path
            && Some(&cached.revision) == self.revision.as_ref()
        {
            cached.document
        } else {
            Self::read_board(&self.path, file)?
        };
        if document.saved_history.is_none()
            && let Some(reference) = document.history_ref.take()
        {
            self.start_history_load(reference, &document)?;
        }
        if document.migration_required {
            // An older JSON save is upgraded in the background as soon as the
            // application is ready, so future launches use the asset sidecar.
            self.save_state = SaveState::Scheduled(Instant::now());
        }
        Ok(document)
    }

    fn start_history_load(&mut self, reference: String, document: &Document) -> io::Result<()> {
        let path = Self::history_path(&self.path, &reference)?;
        let last_canvas_id = document.last_canvas_id.max(
            document
                .boards
                .last_key_value()
                .map_or(super::ROOT, |(&id, _)| id),
        );
        let canvases = document.boards.keys().copied().collect::<HashSet<_>>();
        let assets = asset_store::directory_for_document(&self.path);
        let (send, receive) = mpsc::channel();
        thread::Builder::new()
            .name("notesgraph-history-open".into())
            .spawn(move || {
                let _assets = asset_store::reading(&assets);
                let result = {
                    let _timing = notesgraph_profiling::time_scope!("read history sidecar");
                    Self::read_history_file(&path)
                }
                .and_then(|mut history| {
                    let _timing = notesgraph_profiling::time_scope!("rebuild history tree");
                    history.restore_tree_with_canvases(last_canvas_id, &canvases)?;
                    Ok(history)
                });
                let _ = send.send(result);
            })?;
        self.history_state = HistoryLoadState::Loading(receive);
        Ok(())
    }

    pub fn history_is_loading(&self) -> bool {
        matches!(self.history_state, HistoryLoadState::Loading(_))
    }

    pub fn take_loaded_history(&mut self) -> Option<io::Result<EditHistory>> {
        let HistoryLoadState::Loading(receiver) = &self.history_state else {
            return None;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err(io::Error::other(
                "Le chargement de l’historique a été interrompu.",
            )),
            Err(TryRecvError::Empty) => return None,
        };
        self.history_state = HistoryLoadState::Idle;
        Some(result)
    }

    pub fn wait_for_history(&mut self) -> io::Result<Option<EditHistory>> {
        let HistoryLoadState::Loading(history) =
            std::mem::replace(&mut self.history_state, HistoryLoadState::Idle)
        else {
            return Ok(None);
        };
        match history.recv() {
            Ok(result) => result.map(Some),
            Err(_) => Err(io::Error::other(
                "Le chargement de l’historique a été interrompu.",
            )),
        }
    }

    pub fn cache_document(&self, document: Document) -> Option<CachedDocument> {
        let revision = self.revision.as_ref()?;
        Some(CachedDocument {
            path: self.path.clone(),
            revision: revision.clone(),
            document,
        })
    }

    pub fn save_as(path: PathBuf, document: &Document, replace: bool) -> io::Result<Self> {
        Self::save_as_with_history(path, document, None, replace, false)
    }

    pub fn save_as_with_history(
        path: PathBuf,
        document: &Document,
        history: Option<&EditHistory>,
        replace: bool,
        compress_saves: bool,
    ) -> io::Result<Self> {
        let mut storage = Self::lock(path)?;
        storage.set_save_compression(compress_saves);
        storage.revision = Self::write(storage.path(), document, history, replace, compress_saves)
            .map_err(|error| {
                io::Error::other(format!(
                    "Impossible d’enregistrer {}. {error}",
                    storage.path.display()
                ))
            })?;
        Ok(storage)
    }

    pub fn set_save_compression(&mut self, compress_saves: bool) {
        self.compress_saves = compress_saves;
    }

    fn lock(path: PathBuf) -> io::Result<Self> {
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::other("Nom de fichier manquant"))?;
        let mut lock_name = std::ffi::OsString::from(".");
        lock_name.push(name);
        lock_name.push(".lock");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_file_name(lock_name))?;
        FileExt::try_lock_exclusive(&lock).map_err(|error| {
            io::Error::other(format!(
                "Le tableau est verrouillé ou inaccessible ({}). {error}",
                path.display(),
            ))
        })?;

        Ok(Self {
            path,
            lock,
            import_dir: None,
            compress_saves: false,
            save_state: SaveState::Idle,
            history_state: HistoryLoadState::Idle,
            revision: None,
            error: None,
        })
    }

    pub fn read_file(path: &Path) -> io::Result<Document> {
        let (file, _) = Self::open_board_file(path)?;
        let mut document = Self::read_board(path, file)?;
        if let Some(reference) = document.history_ref.take() {
            let _assets = asset_store::reading(&asset_store::directory_for_document(path));
            let mut history = Self::read_history(path, &reference)?;
            history.restore_tree(&document)?;
            document.saved_history = Some(history);
        }
        Ok(document)
    }

    fn open_board_file(path: &Path) -> io::Result<(File, Metadata)> {
        let metadata = path.metadata().map_err(|error| read_error(path, error))?;
        if !metadata.is_file() {
            return Err(io::Error::other(format!(
                "Fichier de tableau inaccessible ({})",
                path.display()
            )));
        }
        let file = File::open(path).map_err(|error| read_error(path, error))?;
        let metadata = file.metadata().map_err(|error| read_error(path, error))?;
        Ok((file, metadata))
    }

    fn read_board(path: &Path, file: File) -> io::Result<Document> {
        let _assets = asset_store::reading(&asset_store::directory_for_document(path));
        Document::read(BufReader::new(file)).map_err(|error| {
            io::Error::other(format!("Impossible de lire {}. {error}", path.display()))
        })
    }

    fn history_path(document: &Path, reference: &str) -> io::Result<PathBuf> {
        use std::path::Component;

        let name = Path::new(reference);
        if name.components().count() != 1
            || !matches!(name.components().next(), Some(Component::Normal(_)))
        {
            return Err(io::Error::other("Référence d’historique invalide"));
        }
        Ok(asset_store::directory_for_document(document)
            .join("history")
            .join(name))
    }

    fn read_history(document: &Path, reference: &str) -> io::Result<EditHistory> {
        Self::read_history_file(&Self::history_path(document, reference)?)
    }

    fn read_history_file(path: &Path) -> io::Result<EditHistory> {
        let file = File::open(path)?;
        let mut decoder = GzDecoder::new(BufReader::new(file));
        let mut bytes = Vec::new();
        io::Read::read_to_end(&mut decoder, &mut bytes)?;
        serde_json::from_slice(&bytes).map_err(io::Error::other)
    }

    pub fn changed(&mut self) {
        if let Some(directory) = self.import_dir.take() {
            let _ = directory.keep();
        }
        let deadline = Instant::now() + SAVE_DELAY;
        self.save_state = match std::mem::replace(&mut self.save_state, SaveState::Idle) {
            SaveState::Writing { result, .. } => SaveState::Writing {
                result,
                queued: Some(deadline),
            },
            _ => SaveState::Scheduled(deadline),
        };
    }

    pub fn expedite_save(&mut self) {
        let now = Instant::now();
        self.save_state = match std::mem::replace(&mut self.save_state, SaveState::Idle) {
            SaveState::Scheduled(_) => SaveState::Scheduled(now),
            SaveState::Retrying(_) => SaveState::Scheduled(now),
            SaveState::Writing { result, queued } => SaveState::Writing {
                result,
                queued: queued.map(|_| now),
            },
            SaveState::Idle => SaveState::Idle,
        };
    }

    pub fn is_saving(&self) -> bool {
        matches!(self.save_state, SaveState::Writing { .. })
    }

    pub fn has_pending_save(&self) -> bool {
        !matches!(self.save_state, SaveState::Idle)
    }

    pub fn ready_to_switch(
        &mut self,
        ctx: &Context,
        document: &Document,
        history: &EditHistory,
    ) -> io::Result<bool> {
        self.autosave(ctx, document, Some(history));
        if self.is_saving() {
            return Ok(false);
        }
        if let Some(error) = &self.error {
            return Err(io::Error::other(error.clone()));
        }
        Ok(matches!(self.save_state, SaveState::Idle))
    }

    pub fn autosave(&mut self, ctx: &Context, document: &Document, history: Option<&EditHistory>) {
        let _timing = notesgraph_profiling::time_scope!("autosave poll");
        if self.history_is_loading() {
            ctx.request_repaint_after(Duration::from_millis(40));
            return;
        }
        let state = std::mem::replace(&mut self.save_state, SaveState::Idle);
        let queued = match state {
            SaveState::Writing {
                result: receiver,
                queued,
            } => {
                let result = match receiver.try_recv() {
                    Ok(result) => result,
                    Err(TryRecvError::Disconnected) => Err(interrupted_save()),
                    Err(TryRecvError::Empty) => {
                        self.save_state = SaveState::Writing {
                            result: receiver,
                            queued,
                        };
                        return;
                    }
                };
                self.finish_save(result, queued);
                ctx.request_repaint();
                match std::mem::replace(&mut self.save_state, SaveState::Idle) {
                    SaveState::Scheduled(deadline) => Some((deadline, false)),
                    SaveState::Retrying(deadline) => Some((deadline, true)),
                    state => {
                        self.save_state = state;
                        None
                    }
                }
            }
            SaveState::Scheduled(deadline) => Some((deadline, false)),
            SaveState::Retrying(deadline) => Some((deadline, true)),
            SaveState::Idle => return,
        };
        let Some((deadline, retrying)) = queued else {
            return;
        };
        let now = Instant::now();
        if deadline > now {
            self.save_state = if retrying {
                SaveState::Retrying(deadline)
            } else {
                SaveState::Scheduled(deadline)
            };
            ctx.request_repaint_after(deadline - now);
            return;
        }
        let mut snapshot = {
            let _timing = notesgraph_profiling::time_scope!("snapshot document for autosave");
            document.snapshot()
        };
        snapshot.saved_history = {
            let _timing = notesgraph_profiling::time_scope!("clone history for autosave");
            history.or(document.saved_history.as_ref()).cloned()
        };
        let path = self.path.clone();
        let compress_saves = self.compress_saves;
        let repaint = ctx.clone();
        let (send, receive) = mpsc::channel();
        match thread::Builder::new()
            .name("notesgraph-autosave".into())
            .spawn(move || {
                let result = Self::write(&path, &snapshot, None, true, compress_saves);
                let _ = send.send(result);
                repaint.request_repaint();
            }) {
            Ok(_) => {
                self.save_state = SaveState::Writing {
                    result: receive,
                    queued: None,
                };
                ctx.request_repaint();
            }
            Err(error) => {
                self.finish_save(Err(error), None);
                ctx.request_repaint_after(RETRY_DELAY);
            }
        }
    }

    pub fn flush(&mut self, document: &Document, history: Option<&EditHistory>) -> bool {
        if self.history_is_loading() {
            self.error = Some("L’historique est encore en cours de chargement.".into());
            return false;
        }
        match std::mem::replace(&mut self.save_state, SaveState::Idle) {
            SaveState::Writing { result, queued } => self.finish_save(
                result.recv().unwrap_or_else(|_| Err(interrupted_save())),
                queued,
            ),
            state @ (SaveState::Scheduled(_) | SaveState::Retrying(_)) => {
                self.save_state = state;
            }
            SaveState::Idle => {}
        }
        if matches!(
            self.save_state,
            SaveState::Scheduled(_) | SaveState::Retrying(_)
        ) {
            self.save_state = SaveState::Idle;
            let result = Self::write(self.path(), document, history, true, self.compress_saves);
            self.finish_save(result, None);
        }
        self.error.is_none()
    }

    fn finish_save(&mut self, result: io::Result<Option<FileRevision>>, queued: Option<Instant>) {
        match result {
            Ok(revision) => {
                self.revision = revision;
                self.error = None;
                self.save_state = queued.map_or(SaveState::Idle, SaveState::Scheduled);
            }
            Err(error) => {
                self.error = Some(format!(
                    "Impossible d’enregistrer {}. {error}",
                    self.path.display()
                ));
                self.save_state = queued
                    .map(SaveState::Scheduled)
                    .unwrap_or_else(|| SaveState::Retrying(Instant::now() + RETRY_DELAY));
            }
        }
    }

    fn write(
        path: &Path,
        document: &Document,
        history: Option<&EditHistory>,
        replace: bool,
        compress_saves: bool,
    ) -> io::Result<Option<FileRevision>> {
        let _timing = notesgraph_profiling::time_scope!("serialize and write document");
        {
            let _timing = notesgraph_profiling::time_scope!("validate document for save");
            document.check()?;
        }
        let assets = asset_store::directory_for_document(path);
        let _assets = asset_store::writing(&assets);
        let history = history.or(document.saved_history.as_ref());
        let history_ref = {
            let _timing = notesgraph_profiling::time_scope!("write history sidecar");
            history
                .map(|history| Self::write_history(path, history))
                .transpose()?
        };

        #[derive(Serialize)]
        struct Saved<'a> {
            #[serde(flatten)]
            document: &'a Document,
            #[serde(skip_serializing_if = "Option::is_none")]
            history_ref: Option<&'a str>,
        }

        let directory = path
            .parent()
            .ok_or_else(|| io::Error::other("Dossier parent introuvable"))?;
        let mut temporary = NamedTempFile::new_in(directory)?;
        let mut output = std::io::BufWriter::new(temporary.as_file_mut());
        let saved = Saved {
            document,
            history_ref: history_ref.as_deref(),
        };
        let bytes = {
            let _timing = notesgraph_profiling::time_scope!("serialize board JSON in memory");
            serde_json::to_vec(&saved)?
        };
        {
            let _timing = notesgraph_profiling::time_scope!("write board payload");
            if compress_saves {
                // Preserve the gzip file format without spending seconds
                // recompressing the same large JSON document on every save.
                let mut compressed = GzEncoder::new(output, Compression::none());
                compressed.write_all(&bytes)?;
                output = compressed.finish()?;
            } else {
                output.write_all(&bytes)?;
            }
        }
        let file = {
            let _timing = notesgraph_profiling::time_scope!("sync and persist board");
            output.into_inner()?;
            temporary.as_file().sync_all()?;
            if replace {
                temporary.persist(path)?
            } else {
                temporary.persist_noclobber(path)?
            }
        };
        {
            let _timing = notesgraph_profiling::time_scope!("clean old history sidecars");
            Self::remove_orphaned_histories(&assets.join("history"), history_ref.as_deref());
        }
        Ok(file
            .metadata()
            .ok()
            .as_ref()
            .and_then(FileRevision::from_metadata))
    }

    fn write_history(document: &Path, history: &EditHistory) -> io::Result<String> {
        let directory = asset_store::directory_for_document(document).join("history");
        fs::create_dir_all(&directory)?;
        let mut temporary = tempfile::Builder::new()
            .suffix(".json.gz")
            .tempfile_in(&directory)?;
        {
            let _timing = notesgraph_profiling::time_scope!("serialize history JSON in memory");
            let bytes = serde_json::to_vec(history)?;
            let output = std::io::BufWriter::new(temporary.as_file_mut());
            // History JSON can be large and is rewritten on every save. Keep
            // the gzip container for compatibility, but store DEFLATE blocks
            // without spending time recompressing the same history structure.
            let mut compressed = GzEncoder::new(output, Compression::none());
            compressed.write_all(&bytes)?;
            let output = compressed.finish()?;
            output.into_inner()?.sync_all()?;
        }
        let (_, path) = {
            let _timing = notesgraph_profiling::time_scope!("persist history sidecar");
            temporary.keep()?
        };
        path.file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
            .ok_or_else(|| io::Error::other("Nom de fichier d’historique invalide"))
    }

    fn remove_orphaned_histories(directory: &Path, keep: Option<&str>) {
        let Ok(entries) = fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            if keep.is_none_or(|keep| entry.file_name() != keep) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        // Keep the file lock until an in-flight history read has finished.
        if let HistoryLoadState::Loading(history) =
            std::mem::replace(&mut self.history_state, HistoryLoadState::Idle)
        {
            let _ = history.recv();
        }
        // Keep the file lock until an in-flight write has finished.
        if let SaveState::Writing { result, .. } =
            std::mem::replace(&mut self.save_state, SaveState::Idle)
        {
            let _ = result.recv();
        }
        // A subprocess may briefly inherit the handle before its exec closes it.
        let _ = FileExt::unlock(&self.lock);
    }
}

fn interrupted_save() -> io::Error {
    io::Error::other("La sauvegarde automatique a été interrompue.")
}

fn read_error(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("Impossible de lire {}. {error}", path.display()),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::coordinates::WorldPoint;
    use crate::{
        board::{
            camera::{Camera, Zoom},
            items::{Drawing, DrawingPath, Item, NoteKind, TextNote},
        },
        document::{ROOT, Waypoint, history::LinkDestination},
    };

    #[test]
    fn new_saves_follow_the_gzip_preference() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Compression.notesgraph");
        let mut document = Document::default();
        document.active_mut().name = "Cours".into();

        let mut storage = Storage::save_as(path.clone(), &document, false).unwrap();
        assert!(fs::read(&path).unwrap().starts_with(b"{"));

        storage.set_save_compression(true);
        storage.changed();
        storage.expedite_save();
        storage.autosave(&Context::default(), &document, None);
        storage.set_save_compression(false);
        assert!(storage.flush(&document, None));
        assert!(fs::read(&path).unwrap().starts_with(&[0x1f, 0x8b]));
        assert_eq!(Storage::read_file(&path).unwrap().active().name, "Cours");

        storage.changed();
        assert!(storage.flush(&document, None));
        assert!(fs::read(&path).unwrap().starts_with(b"{"));
        assert_eq!(Storage::read_file(&path).unwrap().active().name, "Cours");
    }

    #[test]
    fn startup_reopens_the_last_file_and_falls_back_if_it_is_unavailable() {
        let directory = tempfile::tempdir().unwrap();
        let data = directory.path().join("NotesGraph");
        let path = directory.path().join("Cours.notesgraph");
        let fallback = data.join("Tableau.notesgraph");
        let mut document = Document::default();
        document.active_mut().name = "Cours".into();
        let storage = Storage::save_as(path.clone(), &document, false).unwrap();
        storage.remember_last_file_in(&data).unwrap();
        assert_eq!(Storage::open_in(data.clone()).unwrap().0.path(), fallback);
        drop(storage);

        let (storage, reopened) = Storage::open_in(data.clone()).unwrap();
        assert_eq!(storage.path(), path);
        assert_eq!(reopened.active().name, "Cours");
        drop(storage);

        fs::write(&path, "tableau illisible").unwrap();
        assert_eq!(Storage::open_in(data.clone()).unwrap().0.path(), fallback);
        fs::remove_file(path).unwrap();
        assert_eq!(Storage::open_in(data).unwrap().0.path(), fallback);
    }

    #[test]
    fn reopening_reuses_the_document_until_the_file_is_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Cache.notesgraph");
        let mut document = Document::default();
        let mut storage = Storage::save_as(path.clone(), &document, false).unwrap();
        document.active_mut().name = "Tableau enregistré".into();
        storage.changed();
        assert!(storage.flush(&document, None));

        let original_name = document.active().name.as_ptr();
        let cached = storage.cache_document(document).unwrap();
        drop(storage);
        let (storage, mut document) = Storage::open_file(path.clone(), Some(cached)).unwrap();
        assert_eq!(document.active().name.as_ptr(), original_name);

        let cached = storage.cache_document(document.snapshot()).unwrap();
        drop(storage);
        document.active_mut().name = "Fichier remplacé".into();
        drop(Storage::save_as(path.clone(), &document, true).unwrap());
        let (_, document) = Storage::open_file(path, Some(cached)).unwrap();
        assert_eq!(document.active().name, "Fichier remplacé");
    }

    #[test]
    fn saves_restore_revision_names_branches_and_deleted_subboards() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Historique.notesgraph");
        let mut document = Document::default();
        let mut history = document.take_history();
        history
            .put_link(
                &mut document,
                None,
                WorldPoint::ZERO,
                Zoom::default(),
                "Cours".into(),
                LinkDestination::New("Cours".into()),
            )
            .unwrap();
        let child = document
            .choices()
            .into_iter()
            .find(|board| board.id != ROOT)
            .unwrap()
            .id;
        document.activate(child).unwrap();
        history.put_item(
            &mut document,
            None,
            Item::Note(TextNote::new(
                WorldPoint::ZERO,
                "Équation".into(),
                NoteKind::Text,
            )),
        );
        let branch = history.current();
        history.rename(branch, "Copie du cours");
        assert!(history.checkout(&mut document, 0));
        history.put_item(
            &mut document,
            None,
            Item::Note(TextNote::new(
                WorldPoint::ZERO,
                "Brouillon".into(),
                NoteKind::Text,
            )),
        );
        let current = history.current();
        let mut storage =
            Storage::save_as_with_history(path.clone(), &document, Some(&history), false, true)
                .unwrap();
        assert!(history.rename(current, "Version de travail"));
        storage.save_state = SaveState::Scheduled(Instant::now());
        storage.autosave(&Context::default(), &document, Some(&history));
        assert!(storage.flush(&document, Some(&history)));
        drop(storage);

        let (mut reopened_storage, mut reopened) = Storage::open_file(path, None).unwrap();
        reopened.saved_history = Some(reopened_storage.wait_for_history().unwrap().unwrap());
        let mut history = reopened.take_history();
        assert_eq!(history.current(), current);
        assert_eq!(history.custom_name(current), Some("Version de travail"));
        assert!(history.undo(&mut reopened));
        assert!(history.redo(&mut reopened));
        assert_eq!(history.current(), current);
        assert!(!reopened.contains(child));
        assert!(history.checkout(&mut reopened, branch));
        assert_eq!(history.custom_name(branch), Some("Copie du cours"));
        assert_eq!(reopened.active_id(), child);
        assert!(
            matches!(reopened.active().items(), [Item::Note(note)] if note.source == "Équation")
        );
        assert!(history.checkout(&mut reopened, current));
        assert!(!reopened.contains(child));
    }

    #[test]
    fn a_background_snapshot_keeps_its_data_and_flush_writes_new_edits() {
        let directory = tempfile::tempdir().unwrap();
        let (mut storage, mut document) = Storage::open_in(directory.path().to_path_buf()).unwrap();
        let path = storage.path().to_owned();
        document.active_mut().items.push(Item::Drawing(Drawing::new(
            DrawingPath::Freehand(vec![WorldPoint::ZERO]),
            None,
        )));
        storage.save_state = SaveState::Scheduled(Instant::now());
        let context = Context::default();
        storage.autosave(&context, &document, None);

        let next = WorldPoint::from_units(50.0, 40.0);
        let Item::Drawing(drawing) = &mut document.active_mut().items[0] else {
            panic!("trait attendu");
        };
        *drawing.path_mut() = DrawingPath::Freehand(vec![next.clone()]);
        storage.changed();

        let SaveState::Writing { result, queued } =
            std::mem::replace(&mut storage.save_state, SaveState::Idle)
        else {
            panic!("sauvegarde en arrière-plan attendue");
        };
        storage.finish_save(result.recv().unwrap(), queued);
        assert_eq!(
            Storage::read_file(&path).unwrap().active().items[0].anchor(),
            &WorldPoint::ZERO,
        );
        assert!(storage.flush(&document, None));
        assert_eq!(
            Storage::read_file(&path).unwrap().active().items[0].anchor(),
            &next,
        );
    }

    #[test]
    fn distant_objects_round_trip_in_a_small_file() {
        let directory = tempfile::tempdir().unwrap();
        let (mut storage, mut document) = Storage::open_in(directory.path().to_path_buf()).unwrap();
        let remote = WorldPoint::from_units(10000.0, 10000.0);
        document.active_mut().items = vec![
            Item::Drawing(Drawing::new(
                DrawingPath::Freehand(vec![WorldPoint::ZERO]),
                None,
            )),
            Item::Drawing(Drawing::new(
                DrawingPath::Freehand(vec![remote.clone()]),
                None,
            )),
        ];
        document.active_mut().waypoints.push(Waypoint {
            name: "Distant".into(),
            camera: Camera {
                center: remote.clone(),
                zoom: serde_json::from_str::<Zoom>("2").unwrap(),
            },
        });
        storage.changed();
        assert!(storage.flush(&document, None));
        assert!(storage.path.metadata().unwrap().len() < 1024);
        assert!(Storage::open_in(directory.path().to_path_buf()).is_err());
        drop(storage);

        let (_, document) = Storage::open_in(directory.path().to_path_buf()).unwrap();
        assert_eq!(document.active().items.len(), 2);
        let Item::Drawing(drawing) = &document.active().items[1] else {
            panic!("Le second objet n’est plus un trait");
        };
        let DrawingPath::Freehand(points) = drawing.path() else {
            panic!("Le second trait a changé de type");
        };
        assert_eq!(points, std::slice::from_ref(&remote));
        assert_eq!(document.active().waypoints[0].camera.center, remote);
        assert_eq!(document.active().waypoints[0].camera.zoom.label(), "200 %");
    }

    #[test]
    fn opening_another_board_preserves_both_files() {
        let directory = tempfile::tempdir().unwrap();
        let working = directory.path().join("Cours.notesgraph");
        let copy = directory.path().join("Copie.notesgraph");
        let mut document = Document::default();

        let original_storage = Storage::save_as(working.clone(), &document, false).unwrap();
        assert!(Storage::open_file(working.clone(), None).is_err());
        drop(original_storage);

        document.dark = false;
        assert!(Storage::save_as(working.clone(), &document, false).is_err());
        drop(Storage::save_as(copy.clone(), &document, false).unwrap());

        let (_, original) = Storage::open_file(working, None).unwrap();
        let (_, reopened_copy) = Storage::open_file(copy, None).unwrap();
        assert!(original.dark);
        assert!(!reopened_copy.dark);
    }

    #[test]
    fn invalid_file_stays_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Tableau.notesgraph");
        fs::write(&path, "tableau illisible").unwrap();
        assert!(Storage::open_in(directory.path().to_path_buf()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "tableau illisible");
    }
}
