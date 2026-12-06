use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader},
    path::PathBuf,
    time::{Duration, Instant},
};

use egui::Context;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{canvas::Camera, items::Item, waypoints::Waypoint};

const FORMAT_VERSION: u32 = 1;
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
    directory: PathBuf,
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
        let path = directory.join("Tableau.notesgraph");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("board.lock"))?;
        FileExt::try_lock_exclusive(&lock).map_err(|error| {
            io::Error::other(format!(
                "Le tableau est verrouillé ou inaccessible ({}). {error}",
                path.display(),
            ))
        })?;

        let board = match File::open(&path) {
            Ok(file) => {
                let board: Board =
                    serde_json::from_reader(BufReader::new(file)).map_err(|error| {
                        io::Error::other(format!("Impossible de lire {}. {error}", path.display()))
                    })?;
                board.check()?;
                board
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Board::default(),
            Err(error) => return Err(error),
        };

        Ok((
            Self {
                directory,
                path,
                _lock: lock,
                next_save: None,
                error: None,
            },
            board,
        ))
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

        match self.write(board) {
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

    fn write(&self, board: &Board) -> io::Result<()> {
        let mut temporary = NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer_pretty(temporary.as_file_mut(), board)?;
        temporary.as_file().sync_all()?;
        temporary.persist(&self.path)?;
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
    fn invalid_file_stays_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Tableau.notesgraph");
        fs::write(&path, "tableau illisible").unwrap();
        assert!(Storage::open_in(directory.path().to_path_buf()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "tableau illisible");
    }
}
