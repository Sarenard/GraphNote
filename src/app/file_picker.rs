use std::{
    fs, io,
    path::{Path, PathBuf},
};

use egui::{Button, Context, Id, Modal, ScrollArea, TextEdit};

use crate::document::storage::EXTENSION;

#[cfg(target_os = "linux")]
use super::native_file_picker::NativeOpen;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PickerMode {
    New,
    Open,
    SaveAs,
    Link,
    Video,
}

impl PickerMode {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::New => "Nouveau tableau",
            Self::Open => "Ouvrir un tableau ou importer un PDF",
            Self::SaveAs => "Enregistrer sous",
            Self::Link => "Choisir un fichier de tableau",
            Self::Video => "Exporter le timelapse",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::New => "Créer",
            Self::Open => "Ouvrir",
            Self::SaveAs => "Enregistrer",
            Self::Link => "Choisir",
            Self::Video => "Exporter",
        }
    }

    fn creates_file(self) -> bool {
        matches!(self, Self::New | Self::SaveAs | Self::Video)
    }

    fn accepts(self, path: &Path) -> bool {
        path.extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case(self.extension()))
            || (self == Self::Open && super::is_pdf(path))
    }

    fn extension(self) -> &'static str {
        if self == Self::Video {
            "mp4"
        } else {
            EXTENSION
        }
    }

    pub(super) fn check_extension(self, path: &Path) -> io::Result<()> {
        if self.accepts(path) {
            Ok(())
        } else {
            Err(io::Error::other(match self {
                Self::Open => "Utilisez l’extension .notesgraph ou .pdf.",
                Self::Video => "Utilisez l’extension .mp4.",
                _ => "Utilisez l’extension .notesgraph.",
            }))
        }
    }
}

struct Entry {
    path: PathBuf,
    directory: bool,
}

pub enum Pick {
    Pending,
    Cancel,
    Ready { path: PathBuf, replace: bool },
}

pub struct FilePicker {
    pub mode: PickerMode,
    directory: PathBuf,
    entries: Vec<Entry>,
    selected: Option<PathBuf>,
    name: String,
    error: Option<String>,
    replace: Option<PathBuf>,
    #[cfg(target_os = "linux")]
    native: Option<NativeOpen>,
}

impl FilePicker {
    pub fn open(_ctx: &Context, path: &Path) -> Self {
        #[cfg(target_os = "linux")]
        {
            let directory = containing_directory(path);
            if let Ok(native) = NativeOpen::start(_ctx, directory) {
                let mut picker = Self::empty(PickerMode::Open);
                picker.directory = directory.to_path_buf();
                picker.native = Some(native);
                return picker;
            }
        }
        Self::new(PickerMode::Open, path)
    }

    pub fn new(mode: PickerMode, path: &Path) -> Self {
        let mut picker = Self::empty(mode);
        picker.open_directory(containing_directory(path).to_path_buf());
        picker
    }

    fn empty(mode: PickerMode) -> Self {
        let name = match mode {
            PickerMode::New => format!("Nouveau tableau.{EXTENSION}"),
            PickerMode::SaveAs => format!("Copie.{EXTENSION}"),
            PickerMode::Video => "Timelapse.mp4".into(),
            _ => String::new(),
        };
        Self {
            mode,
            directory: PathBuf::new(),
            entries: Vec::new(),
            selected: None,
            name,
            error: None,
            replace: None,
            #[cfg(target_os = "linux")]
            native: None,
        }
    }

    fn open_directory(&mut self, directory: PathBuf) {
        let entries = fs::read_dir(&directory).map(|entries| {
            let mut entries: Vec<_> = entries
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let path = entry.path();
                    let kind = entry.file_type().ok()?;
                    let directory = if kind.is_symlink() {
                        path.is_dir()
                    } else {
                        kind.is_dir()
                    };
                    (directory || self.mode.accepts(&path)).then_some(Entry { path, directory })
                })
                .collect();
            entries.sort_by(|first, second| {
                second
                    .directory
                    .cmp(&first.directory)
                    .then_with(|| first.path.cmp(&second.path))
            });
            entries
        });
        match entries {
            Ok(entries) => {
                if self.selected.take().is_some() {
                    self.name.clear();
                }
                self.directory = directory;
                self.entries = entries;
                self.error = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn choose(&mut self) -> io::Result<Pick> {
        let mut path = self
            .selected
            .clone()
            .unwrap_or_else(|| self.directory.join(self.name.trim()));
        if path.is_dir() {
            self.open_directory(path);
            if self.error.is_none() {
                self.name.clear();
            }
            return Ok(Pick::Pending);
        }
        if self.mode.creates_file() && path.extension().is_none() {
            path.set_extension(self.mode.extension());
        }
        self.mode.check_extension(&path)?;
        if self.mode.creates_file() {
            if path.try_exists()? {
                if self.mode == PickerMode::New {
                    return Err(io::Error::other(
                        "Ce fichier existe déjà. Choisissez un autre nom.",
                    ));
                }
                self.replace = Some(path);
                return Ok(Pick::Pending);
            }
        } else if !path.is_file() {
            return Err(io::Error::other("Fichier introuvable."));
        }
        Ok(Pick::Ready {
            path,
            replace: false,
        })
    }

    pub fn show(&mut self, ctx: &Context) -> Pick {
        #[cfg(target_os = "linux")]
        if let Some(native) = &self.native {
            if let Some(pick) = native.poll() {
                return pick;
            }
            self.native = None;
            self.open_directory(self.directory.clone());
        }

        let dialog = Modal::new(Id::new("notesgraph-file-picker")).show(ctx, |ui| {
            ui.set_width(490.0);
            if let Some(path) = self.replace.clone() {
                ui.heading("Remplacer le fichier ?");
                ui.label(path.display().to_string());
                return ui
                    .horizontal(|ui| {
                        if ui.button("Remplacer").clicked() {
                            Pick::Ready {
                                path,
                                replace: true,
                            }
                        } else {
                            if ui.button("Revenir").clicked() {
                                self.replace = None;
                            }
                            Pick::Pending
                        }
                    })
                    .inner;
            }

            ui.heading(self.mode.title());
            ui.horizontal(|ui| {
                let parent = self.directory.parent().map(Path::to_path_buf);
                if ui
                    .add_enabled(parent.is_some(), Button::new("Parent"))
                    .clicked()
                    && let Some(parent) = parent
                {
                    self.open_directory(parent);
                }
                if ui.button("Dossier personnel").clicked()
                    && let Some(home) = dirs::home_dir()
                {
                    self.open_directory(home);
                }
                if ui.button("Actualiser").clicked() {
                    self.open_directory(self.directory.clone());
                }
            });
            ui.add(egui::Label::new(self.directory.display().to_string()).truncate())
                .on_hover_text(self.directory.display().to_string());
            ui.separator();
            let open = ScrollArea::vertical()
                .id_salt(&self.directory)
                .max_height(280.0)
                .show(ui, |ui| {
                    let mut open = None;
                    for entry in &self.entries {
                        let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
                        let label = if entry.directory {
                            format!("{name}/")
                        } else {
                            name.to_string()
                        };
                        let selected = self.selected.as_ref() == Some(&entry.path);
                        let row = ui.selectable_label(selected, label);
                        if row.clicked() {
                            self.name = if entry.directory {
                                format!("{name}/")
                            } else {
                                name.into_owned()
                            };
                            self.selected = Some(entry.path.clone());
                        }
                        if row.double_clicked() {
                            open = Some(entry.path.clone());
                        }
                    }
                    open
                })
                .inner;
            ui.separator();

            let field = ui.add(
                TextEdit::singleline(&mut self.name)
                    .desired_width(f32::INFINITY)
                    .hint_text("Nom ou chemin du fichier"),
            );
            if field.changed() {
                self.selected = None;
                self.error = None;
            }
            let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let mut pick = Pick::Pending;
            ui.horizontal(|ui| {
                let choose = ui.add_enabled(
                    !self.name.trim().is_empty() || self.selected.is_some(),
                    Button::new(self.mode.label()),
                );
                if let Some(path) = open {
                    self.selected = Some(path);
                } else if ui.button("Annuler").clicked() {
                    pick = Pick::Cancel;
                    return;
                } else if !choose.clicked() && !(choose.enabled() && enter) {
                    return;
                }
                match self.choose() {
                    Ok(result) => pick = result,
                    Err(error) => self.error = Some(error.to_string()),
                }
            });
            pick
        });
        if dialog.should_close() {
            if self.replace.take().is_some() {
                Pick::Pending
            } else {
                Pick::Cancel
            }
        } else {
            dialog.inner
        }
    }
}

fn containing_directory(path: &Path) -> &Path {
    path.parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}
