use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use egui::Context;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{canvas::Camera, items::Item, waypoints::Waypoint};

const FORMAT_VERSION: u32 = 1;
pub const EXTENSION: &str = "notesgraph";
const FORMAT_NAME: &str = "notesgraph";
const SAVE_DELAY: Duration = Duration::from_millis(400);
const RETRY_DELAY: Duration = Duration::from_secs(5);

#[derive(Deserialize, Serialize)]
pub struct Board {
    format: String,
    version: u32,
    pub camera: Camera,
    pub dark: bool,
    pub items: Vec<Item>,
    pub waypoints: Vec<Waypoint>,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            format: FORMAT_NAME.into(),
            version: FORMAT_VERSION,
            camera: Camera::default(),
            dark: true,
            items: Vec::new(),
            waypoints: Vec::new(),
        }
    }
}

impl Board {
    fn check(&self) -> io::Result<()> {
        if self.format != FORMAT_NAME {
            return Err(io::Error::other("Format de tableau inconnu"));
        }
        if self.version != FORMAT_VERSION {
            return Err(io::Error::other(format!(
                "Version de tableau non prise en charge ({})",
                self.version
            )));
        }
        if !self.camera.is_valid()
            || self
                .waypoints
                .iter()
                .any(|waypoint| !waypoint.camera.is_valid())
            || self.items.iter().any(|item| !item.is_valid())
        {
            return Err(io::Error::other(
                "Le tableau contient des coordonnées ou des objets invalides",
            ));
        }
        Ok(())
    }
}

pub struct Storage {
    path: PathBuf,
    _lock: File,
    next_save: Option<Instant>,
    pub error: Option<String>,
}

impl Storage {
    pub fn open() -> io::Result<(Self, Board)> {
        let directory = dirs::data_local_dir()
            .ok_or_else(|| io::Error::other("Répertoire de données introuvable"))?
            .join("NotesGraph");
        Self::open_in(directory)
    }

    fn open_in(directory: PathBuf) -> io::Result<(Self, Board)> {
        fs::create_dir_all(&directory)?;
        let path = Self::canonical_path(&directory.join("Tableau.notesgraph"))?;
        let storage = Self::lock(path)?;
        let board = match storage.read() {
            Ok(board) => board,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Board::default(),
            Err(error) => return Err(error),
        };
        Ok((storage, board))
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

    pub fn open_file(path: PathBuf) -> io::Result<(Self, Board)> {
        if !path.is_file() {
            return Err(io::Error::other(format!(
                "Fichier de tableau inaccessible ({})",
                path.display()
            )));
        }
        let storage = Self::lock(path)?;
        let board = storage.read()?;
        Ok((storage, board))
    }

    pub fn save_as(path: PathBuf, board: &Board, replace: bool) -> io::Result<Self> {
        let storage = Self::lock(path)?;
        storage.write(board, replace).map_err(|error| {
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

    fn read(&self) -> io::Result<Board> {
        let file = File::open(&self.path)?;
        let board: Board = serde_json::from_reader(BufReader::new(file)).map_err(|error| {
            io::Error::other(format!(
                "Impossible de lire {}. {error}",
                self.path.display()
            ))
        })?;
        board.check()?;
        Ok(board)
    }

    pub fn changed(&mut self) {
        self.next_save = Some(Instant::now() + SAVE_DELAY);
    }

    pub fn autosave(&mut self, ctx: &Context, board: &Board) {
        let Some(deadline) = self.next_save else {
            return;
        };
        let now = Instant::now();
        if deadline > now {
            ctx.request_repaint_after(deadline - now);
        } else {
            if !self.flush(board) {
                ctx.request_repaint_after(RETRY_DELAY);
            }
            ctx.request_repaint();
        }
    }

    pub fn flush(&mut self, board: &Board) -> bool {
        if self.next_save.is_none() {
            return true;
        }

        match self.write(board, true) {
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

    fn write(&self, board: &Board, replace: bool) -> io::Result<()> {
        board.check()?;
        let directory = self
            .path
            .parent()
            .ok_or_else(|| io::Error::other("Dossier parent introuvable"))?;
        let mut temporary = NamedTempFile::new_in(directory)?;
        serde_json::to_writer(temporary.as_file_mut(), board)?;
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
    use egui::{Pos2, pos2};

    use super::*;
    use crate::items::Drawing;

    #[test]
    fn distant_objects_round_trip_in_a_small_file() {
        let directory = tempfile::tempdir().unwrap();
        let (mut storage, mut board) = Storage::open_in(directory.path().to_path_buf()).unwrap();
        let remote = pos2(10000.0, 10000.0);
        board.items = vec![
            Item::Drawing(Drawing::Freehand(vec![Pos2::ZERO])),
            Item::Drawing(Drawing::Freehand(vec![remote])),
        ];
        board.waypoints.push(Waypoint {
            name: "Distant".into(),
            camera: Camera {
                center: remote,
                zoom: 2.0,
            },
        });
        storage.changed();
        assert!(storage.flush(&board));
        assert!(storage.path.metadata().unwrap().len() < 1024);
        assert!(Storage::open_in(directory.path().to_path_buf()).is_err());
        drop(storage);

        let (_, board) = Storage::open_in(directory.path().to_path_buf()).unwrap();
        assert_eq!(board.items.len(), 2);
        let Item::Drawing(Drawing::Freehand(points)) = &board.items[1] else {
            panic!("Le second trait a changé de type");
        };
        assert_eq!(points, &[remote]);
        assert_eq!(board.waypoints[0].camera.center, remote);
        assert_eq!(board.waypoints[0].camera.zoom, 2.0);
    }

    #[test]
    fn opening_another_board_preserves_both_files() {
        let directory = tempfile::tempdir().unwrap();
        let working = directory.path().join("Cours.notesgraph");
        let copy = directory.path().join("Copie.notesgraph");
        let mut board = Board::default();

        let original_storage = Storage::save_as(working.clone(), &board, false).unwrap();
        assert!(Storage::open_file(working.clone()).is_err());
        drop(original_storage);

        board.dark = false;
        assert!(Storage::save_as(working.clone(), &board, false).is_err());
        drop(Storage::save_as(copy.clone(), &board, false).unwrap());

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
