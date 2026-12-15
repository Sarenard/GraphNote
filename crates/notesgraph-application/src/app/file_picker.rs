use std::{
    io,
    path::{Path, PathBuf},
};

use egui::Context;

use notesgraph_storage::EXTENSION;

use super::host::{ApplicationHost, PickerJob, PickerPoll};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PickerMode {
    New,
    Open,
    SaveAs,
    Link,
    Video,
    JourneyMap,
}

impl PickerMode {
    pub fn title(self) -> &'static str {
        match self {
            Self::New => "Nouveau tableau",
            Self::Open => "Ouvrir un tableau ou importer un PDF",
            Self::SaveAs => "Enregistrer sous",
            Self::Link => "Choisir un fichier de tableau",
            Self::Video => "Exporter le timelapse",
            Self::JourneyMap => "Choisir le dossier JourneyMap ou de l’instance",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::New => "Créer",
            Self::Open => "Ouvrir",
            Self::SaveAs => "Enregistrer",
            Self::Video => "Exporter",
            Self::Link | Self::JourneyMap => "Choisir",
        }
    }

    pub fn save_name(self) -> Option<&'static str> {
        match self {
            Self::New => Some("Nouveau tableau.notesgraph"),
            Self::SaveAs => Some("Copie.notesgraph"),
            Self::Video => Some("Timelapse.mp4"),
            _ => None,
        }
    }

    pub fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Open => ("Tableaux NotesGraph et PDF", &[EXTENSION, "pdf"]),
            Self::Video => ("Vidéos MP4", &["mp4"]),
            _ => ("Tableaux NotesGraph", &[EXTENSION]),
        }
    }

    #[cfg(test)]
    fn destination(self, path: PathBuf) -> io::Result<Pick> {
        self.destination_with_replace(path, None)
    }

    fn destination_with_replace(
        self,
        mut path: PathBuf,
        native_replace: Option<bool>,
    ) -> io::Result<Pick> {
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
        let replace = native_replace.unwrap_or(
            matches!(self, Self::SaveAs | Self::Video) && !appended && path.try_exists()?,
        );
        Ok(Pick::Ready { path, replace })
    }
}

pub enum Pick {
    Pending,
    Cancel,
    Ready { path: PathBuf, replace: bool },
}

pub struct FilePicker {
    pub mode: PickerMode,
    worker: Box<dyn PickerJob>,
}

impl FilePicker {
    pub fn start(
        ctx: &Context,
        mode: PickerMode,
        directory: &Path,
        host: &dyn ApplicationHost,
    ) -> io::Result<Self> {
        let worker = host.start_file_picker(ctx, mode, directory)?;
        Ok(Self { mode, worker })
    }

    pub fn poll(&self) -> io::Result<Pick> {
        match self.worker.poll()? {
            PickerPoll::Pending => Ok(Pick::Pending),
            PickerPoll::Cancel => Ok(Pick::Cancel),
            PickerPoll::Selected { path, replace } => {
                self.mode.destination_with_replace(path, Some(replace))
            }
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
