use std::path::PathBuf;

use egui::{
    Button, Context, FontId, Id, Key, Layout, Modal, Modifiers, Painter, Rect, ScrollArea, Stroke,
    StrokeKind, TextEdit, Ui, Vec2,
};
use serde::{Deserialize, Serialize};

use crate::{
    app::Palette,
    canvas::{Camera, Zoom, paint_galley},
    document::{CanvasChoice, CanvasId, Document},
    items::ACCENT,
    world::WorldPoint,
};

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub struct CanvasTarget {
    pub id: CanvasId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
}

impl CanvasTarget {
    pub fn local(id: CanvasId) -> Self {
        Self { id, file: None }
    }
}

#[derive(PartialEq, Deserialize, Serialize)]
pub struct LinkBlock {
    pub position: WorldPoint,
    #[serde(default, skip_serializing_if = "Zoom::is_default")]
    pub scale: Zoom,
    pub label: String,
    pub target: CanvasTarget,
}

impl LinkBlock {
    pub fn paint(
        &self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
    ) -> Rect {
        let width = 266.0;
        let padding = 14.0;
        let text = painter.layout(
            self.label.clone(),
            FontId::proportional(17.0),
            palette.ink,
            width - 2.0 * padding - 22.0,
        );
        let detail = self
            .target
            .file
            .as_deref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy())
            .unwrap_or_else(|| "Dans ce fichier".into());
        let detail = painter.layout(
            detail.into_owned(),
            FontId::proportional(12.0),
            palette.muted,
            width - 2.0 * padding,
        );
        let gap = 4.0;
        let height = text.size().y + gap + detail.size().y + 2.0 * padding;
        let bounds = camera.card_bounds(
            &self.position,
            Vec2::new(width, height),
            self.scale,
            viewport,
        );
        if viewport.intersects(bounds) {
            painter.rect(
                bounds,
                7.0,
                palette.chrome,
                Stroke::new(1.0_f32, ACCENT),
                StrokeKind::Inside,
            );
            if let Some(scale) = camera.zoom.text_scale(self.scale) {
                let text_start = camera.to_screen(
                    &self
                        .position
                        .offset(&self.scale.world_delta(Vec2::splat(padding))),
                    viewport,
                );
                let detail_start = text_start + Vec2::new(0.0, text.size().y + gap) * scale;
                paint_galley(painter, text_start, text, palette.ink, scale);
                paint_galley(painter, detail_start, detail, palette.muted, scale);
                let tip = bounds.right_top() + Vec2::new(-14.0, 15.0) * scale;
                let arrow = Stroke::new((1.2 * scale).max(0.7), ACCENT);
                for offset in [
                    Vec2::new(-8.0, 8.0),
                    Vec2::new(-7.0, 0.0),
                    Vec2::new(0.0, 7.0),
                ] {
                    painter.line_segment([tip + offset * scale, tip], arrow);
                }
            }
        }
        bounds
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum TargetMode {
    New,
    Local,
    External,
}

pub enum LinkDestination {
    New(String),
    Existing(CanvasTarget),
}

pub enum LinkAction {
    Pending,
    Cancel,
    Browse,
    Save(LinkDestination, String),
}

pub struct LinkEditor {
    pub index: Option<usize>,
    pub position: WorldPoint,
    pub scale: Zoom,
    pub error: Option<String>,
    mode: TargetMode,
    label: String,
    name: String,
    query: String,
    local_id: Option<CanvasId>,
    external: Option<ExternalBoards>,
    focus_name: bool,
    focus_search: bool,
}

struct ExternalBoards {
    path: PathBuf,
    choices: Vec<CanvasChoice>,
    selected: Option<CanvasId>,
}

impl LinkEditor {
    pub fn new(position: WorldPoint, scale: Zoom) -> Self {
        Self {
            index: None,
            position,
            scale,
            error: None,
            mode: TargetMode::New,
            label: String::new(),
            name: String::new(),
            query: String::new(),
            local_id: None,
            external: None,
            focus_name: true,
            focus_search: false,
        }
    }

    pub fn edit(index: usize, link: &LinkBlock) -> Self {
        let mut editor = Self::new(link.position.clone(), link.scale);
        editor.index = Some(index);
        editor.label = link.label.clone();
        editor.focus_name = false;
        match &link.target.file {
            Some(path) => {
                editor.mode = TargetMode::External;
                editor.external = Some(ExternalBoards {
                    path: path.clone(),
                    choices: Vec::new(),
                    selected: Some(link.target.id),
                });
            }
            None => editor.use_local(Some(link.target.id)),
        }
        editor
    }

    pub fn use_local(&mut self, selected: Option<CanvasId>) {
        self.mode = TargetMode::Local;
        self.local_id = selected;
        self.query.clear();
        self.error = None;
        self.focus_search = true;
    }

    pub fn use_external(&mut self, path: PathBuf, document: &Document, selected: Option<CanvasId>) {
        let choices = document.choices();
        let selected = selected.filter(|id| choices.iter().any(|entry| entry.id == *id));
        self.external = Some(ExternalBoards {
            path,
            choices,
            selected,
        });
        self.mode = TargetMode::External;
        self.query.clear();
        self.error = None;
        self.focus_search = true;
    }

    pub fn show(&mut self, ctx: &Context, document: &Document) -> LinkAction {
        let confirm = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let dialog = Modal::new(Id::new("canvas_link")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(if self.index.is_some() {
                "Modifier le lien"
            } else {
                "Créer un lien"
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (mode, label) in [
                    (TargetMode::New, "Nouveau sous-tableau"),
                    (TargetMode::Local, "Dans ce fichier"),
                    (TargetMode::External, "Autre fichier"),
                ] {
                    if ui.selectable_label(self.mode == mode, label).clicked() && self.mode != mode
                    {
                        self.mode = mode;
                        self.query.clear();
                        self.error = None;
                        self.focus_name = mode == TargetMode::New;
                        self.focus_search = mode != TargetMode::New;
                    }
                }
            });
            ui.add_space(8.0);

            let destination = match self.mode {
                TargetMode::New => {
                    let response = ui.add(
                        TextEdit::singleline(&mut self.name)
                            .desired_width(f32::INFINITY)
                            .char_limit(90)
                            .hint_text("Nom du sous-tableau"),
                    );
                    if std::mem::take(&mut self.focus_name) {
                        response.request_focus();
                    }
                    let name = self.name.trim();
                    (!name.is_empty())
                        .then(|| (LinkDestination::New(name.to_owned()), name.to_owned()))
                }
                TargetMode::Local => {
                    let choices = document.choices();
                    let result = show_choices(
                        ui,
                        &mut self.query,
                        &choices,
                        self.local_id,
                        std::mem::take(&mut self.focus_search),
                    );
                    if let Some(id) = result.selected {
                        self.local_id = Some(id);
                    }
                    choices
                        .iter()
                        .find(|entry| Some(entry.id) == result.selected.or(result.only_match))
                        .map(|entry| {
                            (
                                LinkDestination::Existing(CanvasTarget::local(entry.id)),
                                entry.name.clone(),
                            )
                        })
                }
                TargetMode::External => {
                    if ui.button("Choisir un fichier…").clicked() {
                        return LinkAction::Browse;
                    }
                    if let Some(external) = &mut self.external {
                        let path = external.path.to_string_lossy();
                        ui.add(egui::Label::new(path.as_ref()).truncate())
                            .on_hover_text(path.as_ref());
                        let result = show_choices(
                            ui,
                            &mut self.query,
                            &external.choices,
                            external.selected,
                            std::mem::take(&mut self.focus_search),
                        );
                        if let Some(id) = result.selected {
                            external.selected = Some(id);
                        }
                        external
                            .choices
                            .iter()
                            .find(|entry| Some(entry.id) == result.selected.or(result.only_match))
                            .map(|entry| {
                                (
                                    LinkDestination::Existing(CanvasTarget {
                                        id: entry.id,
                                        file: Some(external.path.clone()),
                                    }),
                                    entry.name.clone(),
                                )
                            })
                    } else {
                        None
                    }
                }
            };

            ui.add_space(8.0);
            ui.add(
                TextEdit::singleline(&mut self.label)
                    .desired_width(f32::INFINITY)
                    .char_limit(120)
                    .hint_text("Libellé du lien (facultatif)"),
            );
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                let save = ui.add_enabled(destination.is_some(), Button::new("Valider"));
                if (save.clicked() || confirm)
                    && let Some((destination, name)) = destination
                {
                    let label = self.label.trim();
                    LinkAction::Save(
                        destination,
                        if label.is_empty() {
                            name
                        } else {
                            label.to_owned()
                        },
                    )
                } else if ui.button("Annuler").clicked() {
                    LinkAction::Cancel
                } else {
                    LinkAction::Pending
                }
            })
            .inner
        });
        if dialog.should_close() {
            LinkAction::Cancel
        } else {
            dialog.inner
        }
    }
}

pub struct ChoiceResponse {
    pub selected: Option<CanvasId>,
    pub opened: Option<CanvasId>,
    pub only_match: Option<CanvasId>,
}

pub fn show_choices(
    ui: &mut Ui,
    query: &mut String,
    choices: &[CanvasChoice],
    selected: Option<CanvasId>,
    autofocus: bool,
) -> ChoiceResponse {
    let search = ui.add(
        TextEdit::singleline(query)
            .desired_width(f32::INFINITY)
            .hint_text("Rechercher un tableau…"),
    );
    if autofocus {
        search.request_focus();
    }
    let query = query.trim().to_lowercase();
    let mut result = ChoiceResponse {
        selected: None,
        opened: None,
        only_match: None,
    };
    ScrollArea::vertical().max_height(190.0).show(ui, |ui| {
        let mut count = 0;
        for choice in choices {
            if choice.path.to_lowercase().contains(&query) {
                count += 1;
                result.only_match = (count == 1).then_some(choice.id);
                let row = ui.selectable_label(selected == Some(choice.id), &choice.path);
                if selected == Some(choice.id) && result.selected.is_none() {
                    result.selected = Some(choice.id);
                }
                if row.double_clicked() {
                    result.opened = Some(choice.id);
                }
                if row.clicked() {
                    result.selected = Some(choice.id);
                }
            }
        }
        if count == 0 {
            ui.label("Aucun tableau trouvé.");
        }
    });
    result
}
