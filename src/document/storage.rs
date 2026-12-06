use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use egui::Context;
use fs2::FileExt;
use tempfile::NamedTempFile;

use super::Document;

pub const EXTENSION: &str = "notesgraph";
const SAVE_DELAY: Duration = Duration::from_millis(400);
const RETRY_DELAY: Duration = Duration::from_secs(5);

pub struct Storage {
    path: PathBuf,
    _lock: File,
    next_save: Option<Instant>,
    pub error: Option<String>,
}

impl Storage {
    pub fn open() -> io::Result<(Self, Document)> {
        let directory = dirs::data_local_dir()
            .ok_or_else(|| io::Error::other("Répertoire de données introuvable"))?
            .join("NotesGraph");
        Self::open_in(directory)
    }

    fn open_in(directory: PathBuf) -> io::Result<(Self, Document)> {
        fs::create_dir_all(&directory)?;
        let path = Self::canonical_path(&directory.join("Tableau.notesgraph"))?;
        let storage = Self::lock(path)?;
        let document = match Self::read_file(&storage.path) {
            Ok(document) => document,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Document::default(),
            Err(error) => return Err(error),
        };
        Ok((storage, document))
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

    pub fn open_file(path: PathBuf) -> io::Result<(Self, Document)> {
        if !path.is_file() {
            return Err(io::Error::other(format!(
                "Fichier de tableau inaccessible ({})",
                path.display()
            )));
        }
        let storage = Self::lock(path)?;
        let document = Self::read_file(&storage.path)?;
        Ok((storage, document))
    }

    pub fn save_as(path: PathBuf, document: &Document, replace: bool) -> io::Result<Self> {
        let storage = Self::lock(path)?;
        storage.write(document, replace).map_err(|error| {
            io::Error::other(format!(
                "Impossible d’enregistrer {}. {error}",
                storage.path.display()
            ))
        })?;
        Ok(storage)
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
            _lock: lock,
            next_save: None,
            error: None,
        })
    }

    pub fn read_file(path: &Path) -> io::Result<Document> {
        let open_error = |error: io::Error| {
            io::Error::new(
                error.kind(),
                format!("Impossible de lire {}. {error}", path.display()),
            )
        };
        if !path.metadata().map_err(open_error)?.is_file() {
            return Err(io::Error::other(format!(
                "Fichier de tableau inaccessible ({})",
                path.display()
            )));
        }
        let file = File::open(path).map_err(open_error)?;
        Document::read(BufReader::new(file)).map_err(|error| {
            io::Error::other(format!("Impossible de lire {}. {error}", path.display()))
        })
    }

    pub fn changed(&mut self) {
        self.next_save = Some(Instant::now() + SAVE_DELAY);
    }

    pub fn autosave(&mut self, ctx: &Context, document: &Document) {
        let Some(deadline) = self.next_save else {
            return;
        };
        let now = Instant::now();
        if deadline > now {
            ctx.request_repaint_after(deadline - now);
        } else {
            if !self.flush(document) {
                ctx.request_repaint_after(RETRY_DELAY);
            }
            ctx.request_repaint();
        }
    }

    pub fn flush(&mut self, document: &Document) -> bool {
        if self.next_save.is_none() {
            return true;
        }

        match self.write(document, true) {
            Ok(()) => {
                self.error = None;
                self.next_save = None;
                true
            }
            Err(error) => {
                self.error = Some(format!(
                    "Impossible d’enregistrer {}. {error}",
                    self.path.display()
                ));
                self.next_save = Some(Instant::now() + RETRY_DELAY);
                false
            }
        }
    }

    fn write(&self, document: &Document, replace: bool) -> io::Result<()> {
        document.check()?;
        let directory = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("Dossier parent introuvable"))?;
        let mut temporary = NamedTempFile::new_in(directory)?;
        let output = std::io::BufWriter::new(temporary.as_file_mut());
        let mut compressed = flate2::write::GzEncoder::new(output, flate2::Compression::fast());
        serde_json::to_writer(&mut compressed, document)?;
        compressed.finish()?.into_inner()?;
        temporary.as_file().sync_all()?;
        if replace {
            temporary.persist(&self.path)?;
        } else {
            temporary.persist_noclobber(&self.path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::coordinates::WorldPoint;
    use crate::{
        board::{
            camera::{Camera, Zoom},
            items::{Drawing, DrawingPath, Item},
        },
        document::Waypoint,
    };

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
        assert!(storage.flush(&document));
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
        assert!(Storage::open_file(working.clone()).is_err());
        drop(original_storage);

        document.dark = false;
        assert!(Storage::save_as(working.clone(), &document, false).is_err());
        drop(Storage::save_as(copy.clone(), &document, false).unwrap());

        let (_, original) = Storage::open_file(working).unwrap();
        let (_, reopened_copy) = Storage::open_file(copy).unwrap();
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
