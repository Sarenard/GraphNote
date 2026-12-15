use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader},
    path::{Path, PathBuf},
};

use egui::{self, Color32, Ui, Vec2};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use super::{NotesGraph, Tool, size_control::POSITIVE_SIZE};

pub(super) const DEFAULT_WIDTH: f32 = 2.6;

const BUILT_INS: [(&str, PenStyle); 2] = [
    (
        "Surligneur",
        PenStyle {
            rgba: Some([255, 255, 0, 131]),
            width: 18.0,
        },
    ),
    (
        "Stylo rouge",
        PenStyle {
            rgba: Some([255, 0, 0, 255]),
            width: DEFAULT_WIDTH,
        },
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
struct PenStyle {
    rgba: Option<[u8; 4]>,
    width: f32,
}

impl PenStyle {
    fn color(self, fallback: Color32) -> Color32 {
        self.rgba.map_or(fallback, |[r, g, b, a]| {
            Color32::from_rgba_unmultiplied(r, g, b, a)
        })
    }
}

#[derive(Deserialize, Serialize)]
struct NamedPreset {
    name: String,
    style: PenStyle,
}

struct SavedPresets {
    path: PathBuf,
    presets: Vec<NamedPreset>,
}

impl SavedPresets {
    fn load(config_dir: Option<PathBuf>) -> io::Result<Self> {
        let path = config_dir
            .ok_or_else(|| io::Error::other("Dossier de configuration introuvable."))?
            .join("NotesGraph")
            .join("stylos.json");
        let presets = read_presets(&path)?;
        Ok(Self { path, presets })
    }

    fn save(&mut self, name: &str, style: PenStyle, replace: bool) -> io::Result<()> {
        if name.is_empty()
            || BUILT_INS
                .iter()
                .any(|(built_in, _)| same_name(built_in, name))
            || !POSITIVE_SIZE.contains(&style.width)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Réglages de stylo invalides.",
            ));
        }
        let folder = self.path.parent().expect("dossier des préréglages");
        fs::create_dir_all(folder)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.with_extension("lock"))?;
        FileExt::lock_exclusive(&lock)?;

        let mut presets = read_presets(&self.path)?;
        if let Some(preset) = presets
            .iter_mut()
            .find(|preset| same_name(&preset.name, name))
        {
            if !replace {
                self.presets = presets;
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "Ce nom existe déjà.",
                ));
            }
            preset.style = style;
        } else {
            presets.push(NamedPreset {
                name: name.to_owned(),
                style,
            });
        }
        let mut output = NamedTempFile::new_in(folder)?;
        serde_json::to_writer(output.as_file_mut(), &presets)?;
        output.as_file().sync_all()?;
        output.persist(&self.path)?;
        self.presets = presets;
        Ok(())
    }
}

fn read_presets(path: &Path) -> io::Result<Vec<NamedPreset>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let presets: Vec<NamedPreset> = serde_json::from_reader(BufReader::new(file))?;
    if presets
        .iter()
        .any(|preset| preset.name.trim().is_empty() || !POSITIVE_SIZE.contains(&preset.style.width))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Préréglages de stylo invalides.",
        ));
    }
    Ok(presets)
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

struct PresetDraft {
    name: String,
    style: PenStyle,
    autofocus: bool,
    error: Option<String>,
}

#[derive(Default)]
pub(super) struct PenPresets {
    saved: Option<io::Result<SavedPresets>>,
    draft: Option<PresetDraft>,
}

impl NotesGraph {
    pub(super) fn show_pen_presets(&mut self, ui: &mut Ui, available: bool) {
        let config_dir = self.host.config_dir();
        let current = PenStyle {
            rgba: self.ink,
            width: self.brush_width,
        };
        let chosen = ui
            .add_enabled_ui(available, |ui| {
                self.pen_presets.show_menu(ui, current, config_dir)
            })
            .inner;
        if let Some(style) = chosen {
            self.ink = style.rgba;
            self.brush_width = style.width;
            self.choose_tool(Tool::Pen);
        }
    }
}

impl PenPresets {
    pub(super) fn is_editing(&self) -> bool {
        self.draft.is_some()
    }

    fn show_menu(
        &mut self,
        ui: &mut Ui,
        current: PenStyle,
        config_dir: Option<PathBuf>,
    ) -> Option<PenStyle> {
        let mut choice = None;
        ui.menu_button("Stylos", |ui| {
            let saved = self
                .saved
                .get_or_insert_with(|| SavedPresets::load(config_dir));
            let custom = saved
                .as_ref()
                .map_or(&[][..], |saved| saved.presets.as_slice());
            for (name, style) in BUILT_INS.into_iter().chain(
                custom
                    .iter()
                    .map(|preset| (preset.name.as_str(), preset.style)),
            ) {
                ui.horizontal(|ui| {
                    swatch(ui, style);
                    if ui.selectable_label(current == style, name).clicked() {
                        choice = Some(style);
                        ui.close();
                    }
                });
            }

            ui.separator();
            match saved {
                Ok(_) => {
                    if ui.button("Enregistrer le stylo actuel…").clicked() {
                        self.draft = Some(PresetDraft {
                            name: String::new(),
                            style: current,
                            autofocus: true,
                            error: None,
                        });
                        ui.close();
                    }
                }
                Err(error) => {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("Impossible de lire les stylos enregistrés. {error}"),
                    );
                }
            }
        });
        choice
    }

    pub(super) fn show_editor(&mut self, ctx: &egui::Context) {
        let (Some(draft), Some(Ok(saved))) = (&mut self.draft, &mut self.saved) else {
            return;
        };
        let dialog = egui::Modal::new(egui::Id::new("pen_preset_editor")).show(ctx, |ui| {
            ui.heading("Enregistrer le stylo");
            ui.horizontal(|ui| {
                swatch(ui, draft.style);
                ui.label(format!("{:.1} px", draft.style.width));
            });
            let input =
                ui.add(egui::TextEdit::singleline(&mut draft.name).hint_text("Nom du stylo"));
            if std::mem::take(&mut draft.autofocus) {
                input.request_focus();
            }
            if input.changed() {
                draft.error = None;
            }

            let name = draft.name.trim();
            let reserved = BUILT_INS
                .iter()
                .any(|(built_in, _)| same_name(built_in, name));
            let replace = saved
                .presets
                .iter()
                .any(|preset| same_name(&preset.name, name));
            if let Some(error) = &draft.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            } else if reserved {
                ui.label("Ce nom est réservé à un stylo fourni.");
            }

            let label = if replace {
                "Mettre à jour"
            } else {
                "Enregistrer"
            };
            let (save, cancel) = ui
                .horizontal(|ui| {
                    let save =
                        ui.add_enabled(!name.is_empty() && !reserved, egui::Button::new(label));
                    let enter = input.lost_focus()
                        && ctx.input(|input| input.key_pressed(egui::Key::Enter));
                    (
                        save.clicked() || (save.enabled() && enter),
                        ui.button("Annuler").clicked(),
                    )
                })
                .inner;
            if save {
                match saved.save(name, draft.style, replace) {
                    Ok(()) => return true,
                    Err(error) => {
                        draft.error = Some(format!("Impossible d’enregistrer le stylo. {error}"))
                    }
                }
            }
            cancel
        });
        if dialog.inner || dialog.should_close() {
            self.draft = None;
        }
    }
}

fn swatch(ui: &mut Ui, style: PenStyle) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(11.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 3.0, style.color(ui.visuals().text_color()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_colors_and_saved_settings_keep_their_rgba_and_width() {
        assert_eq!(BUILT_INS[0].1.rgba, Some([255, 255, 0, 131]));
        assert_eq!(BUILT_INS[1].1.rgba, Some([255, 0, 0, 255]));

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("stylos.json");
        let mut first = SavedPresets {
            path: path.clone(),
            presets: Vec::new(),
        };
        let mut second = SavedPresets {
            path: path.clone(),
            presets: Vec::new(),
        };
        let style = PenStyle {
            rgba: Some([13, 29, 243, 131]),
            width: 7.5,
        };
        first.save("Annoter", style, false).unwrap();
        second.save("Tracer", BUILT_INS[1].1, false).unwrap();
        assert_eq!(read_presets(&path).unwrap()[0].style, style);
        assert!(first.save("annoter", BUILT_INS[0].1, false).is_err());
        first.save("annoter", BUILT_INS[0].1, true).unwrap();
        let reloaded = read_presets(&path).unwrap();
        assert_eq!(reloaded.len(), 2);
        assert_eq!(reloaded[0].style, BUILT_INS[0].1);
        assert_eq!(reloaded[1].style, BUILT_INS[1].1);
    }
}
