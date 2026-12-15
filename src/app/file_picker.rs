use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
};

use egui::Context;

use crate::document::storage::EXTENSION;

use super::{background, background::TaskPoll, native_file_picker};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PickerMode {
    New,
    Open,
    SaveAs,
    Link,
    Video,
    JourneyMap,
}

impl PickerMode {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::New => "Nouveau tableau",
            Self::Open => "Ouvrir un tableau ou importer un PDF",
            Self::SaveAs => "Enregistrer sous",
            Self::Link => "Choisir un fichier de tableau",
            Self::Video => "Exporter le timelapse",
            Self::JourneyMap => "Choisir le dossier JourneyMap ou de l’instance",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::New => "Créer",
            Self::Open => "Ouvrir",
            Self::SaveAs => "Enregistrer",
            Self::Video => "Exporter",
            Self::Link | Self::JourneyMap => "Choisir",
        }
    }

    pub(super) fn save_name(self) -> Option<&'static str> {
        match self {
            Self::New => Some("Nouveau tableau.notesgraph"),
            Self::SaveAs => Some("Copie.notesgraph"),
            Self::Video => Some("Timelapse.mp4"),
            _ => None,
        }
    }

    pub(super) fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Open => ("Tableaux NotesGraph et PDF", &[EXTENSION, "pdf"]),
            Self::Video => ("Vidéos MP4", &["mp4"]),
            _ => ("Tableaux NotesGraph", &[EXTENSION]),
        }
    }

    fn destination(self, mut path: PathBuf) -> io::Result<Pick> {
        if self == Self::JourneyMap {
            if !path.is_dir() {
                return Err(io::Error::other("Dossier introuvable."));
            }
            return Ok(Pick::Ready {
                path,
                replace: false,
            });
        }
        let (_, extensions) = self.filter();
        let appended = self.save_name().is_some() && path.extension().is_none();
        if appended {
            path.set_extension(extensions[0]);
        }
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                extensions
                    .iter()
                    .any(|allowed| ext.eq_ignore_ascii_case(allowed))
            })
        {
            return Err(io::Error::other(match self {
                Self::Open => "Utilisez l’extension .notesgraph ou .pdf.",
                Self::Video => "Utilisez l’extension .mp4.",
                _ => "Utilisez l’extension .notesgraph.",
            }));
        }
        if self.save_name().is_none() && !path.is_file() {
            return Err(io::Error::other("Fichier introuvable."));
        }

        // The native save dialog confirms replacement of the path it returned.
        // Appending an extension can change that path, so keep that save exclusive.
        let replace =
            matches!(self, Self::SaveAs | Self::Video) && !appended && path.try_exists()?;
        Ok(Pick::Ready { path, replace })
    }
}

pub(super) enum Pick {
    Pending,
    Cancel,
    Ready { path: PathBuf, replace: bool },
}

pub(super) struct FilePicker {
    pub mode: PickerMode,
    worker: Receiver<io::Result<Option<PathBuf>>>,
}

impl FilePicker {
    pub fn start(ctx: &Context, mode: PickerMode, directory: &Path) -> io::Result<Self> {
        let directory = directory.to_owned();
        let worker = background::start(ctx, "notesgraph-file-picker", move || {
            native_file_picker::choose(mode, &directory)
        })?;
        Ok(Self { mode, worker })
    }

    pub fn poll(&self) -> io::Result<Pick> {
        match background::poll(&self.worker, "Le sélecteur de fichiers a été interrompu.")? {
            TaskPoll::Pending => Ok(Pick::Pending),
            TaskPoll::Complete(None) => Ok(Pick::Cancel),
            TaskPoll::Complete(Some(path)) => self.mode.destination(path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_with_an_appended_extension_cannot_replace_another_file() {
        let directory = tempfile::tempdir().unwrap();
        let basename = directory.path().join("Cours");
        let board = basename.with_extension(EXTENSION);
        std::fs::write(&board, "tableau existant").unwrap();
        assert!(matches!(
            PickerMode::SaveAs.destination(basename).unwrap(),
            Pick::Ready { path, replace: false } if path == board
        ));
        assert!(matches!(
            PickerMode::SaveAs.destination(board.clone()).unwrap(),
            Pick::Ready { path, replace: true } if path == board
        ));
        assert!(matches!(
            PickerMode::New.destination(board.clone()).unwrap(),
            Pick::Ready { path, replace: false } if path == board
        ));
        assert!(PickerMode::Video.destination(board).is_err());
    }
}
