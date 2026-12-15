use std::{
    fs,
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use egui::{Context, Id, Modal};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::board::items::NoteKind;

use super::NotesGraph;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Preferences {
    pub writing: NoteKind,
    pub compress_saves: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            writing: NoteKind::Latex,
            compress_saves: true,
        }
    }
}

impl Preferences {
    fn path(config_dir: Option<PathBuf>) -> io::Result<PathBuf> {
        Ok(config_dir
            .ok_or_else(|| io::Error::other("Dossier de configuration introuvable."))?
            .join("NotesGraph")
            .join("parametres.json"))
    }

    pub(super) fn load(config_dir: Option<PathBuf>) -> Self {
        Self::path(config_dir)
            .and_then(|path| Self::read(&path))
            .unwrap_or_default()
    }

    fn read(path: &Path) -> io::Result<Self> {
        match fs::File::open(path) {
            Ok(file) => Ok(serde_json::from_reader(BufReader::new(file))?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    fn write(self, path: &Path) -> io::Result<()> {
        let folder = path.parent().expect("dossier des paramètres");
        fs::create_dir_all(folder)?;
        let mut output = NamedTempFile::new_in(folder)?;
        serde_json::to_writer(output.as_file_mut(), &self)?;
        output.as_file().sync_all()?;
        output.persist(path)?;
        Ok(())
    }
}

pub(super) struct SettingsEditor {
    draft: Preferences,
    error: Option<String>,
}

impl SettingsEditor {
    pub(super) fn new(preferences: Preferences) -> Self {
        Self {
            draft: preferences,
            error: None,
        }
    }
}

impl NotesGraph {
    pub(super) fn show_settings(&mut self, ctx: &Context) {
        let config_dir = self.host.config_dir();
        let Some(editor) = &mut self.settings else {
            return;
        };
        let dialog = Modal::new(Id::new("notesgraph-settings")).show(ctx, |ui| {
            ui.set_width(350.0);
            ui.heading("Paramètres");
            ui.label("Écriture par défaut");
            ui.horizontal(|ui| {
                ui.radio_value(&mut editor.draft.writing, NoteKind::Latex, "Texte et LaTeX");
                ui.radio_value(&mut editor.draft.writing, NoteKind::Text, "Texte");
            });
            if editor.draft.writing == NoteKind::Latex {
                ui.label(r"Écrivez du texte avec $…$ pour une formule, ou saisissez \sqrt{x} directement.");
            }
            ui.separator();
            ui.checkbox(
                &mut editor.draft.compress_saves,
                "Enregistrer dans le conteneur gzip (rapide, sans compression)",
            );
            if let Some(error) = &editor.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.separator();
            ui.horizontal(|ui| {
                (ui.button("Enregistrer").clicked(), ui.button("Annuler").clicked())
            }).inner
        });
        if dialog.inner.1 || dialog.should_close() {
            self.settings = None;
        } else if dialog.inner.0 {
            match Preferences::path(config_dir).and_then(|path| editor.draft.write(&path)) {
                Ok(()) => {
                    self.preferences = editor.draft;
                    self.storage
                        .set_save_compression(self.preferences.compress_saves);
                    self.settings = None;
                }
                Err(error) => {
                    editor.error =
                        Some(format!("Enregistrement des paramètres impossible. {error}"))
                }
            }
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latex_is_the_default_and_the_selected_preference_survives_reload() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("NotesGraph/parametres.json");
        assert!(Preferences::read(&path).unwrap().writing == NoteKind::Latex);
        Preferences {
            writing: NoteKind::Text,
            ..Preferences::default()
        }
        .write(&path)
        .unwrap();
        assert!(Preferences::read(&path).unwrap().writing == NoteKind::Text);
        Preferences::default().write(&path).unwrap();
        assert!(Preferences::read(&path).unwrap().writing == NoteKind::Latex);
    }

    #[test]
    fn compression_defaults_to_on_and_survives_reload_when_enabled() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("parametres.json");
        fs::write(&path, r#"{"writing":"Text"}"#).unwrap();
        let mut preferences = Preferences::read(&path).unwrap();
        assert!(preferences.compress_saves);
        assert!(preferences.writing == NoteKind::Text);
        preferences.compress_saves = true;
        preferences.write(&path).unwrap();
        assert!(Preferences::read(&path).unwrap().compress_saves);
    }
}
