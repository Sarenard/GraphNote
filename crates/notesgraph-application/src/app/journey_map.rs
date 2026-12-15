use std::{
    io,
    path::PathBuf,
    sync::{Arc, mpsc::Receiver},
    time::Duration,
};

use egui::{self, Button, ComboBox, Context, Id, Modal, Pos2, Rect, TextEdit, Ui, Vec2, vec2};

use crate::{
    board::{
        camera::{Camera, Zoom},
        coordinates::WorldPoint,
        items::{ImageBlock, Item},
    },
    document::Board,
};

use super::{
    NotesGraph, background,
    background::TaskPoll,
    file_picker::{FilePicker, PickerMode},
    journey_map_source::{self, MapTile, REGION_SIDE, ReadProgress, TileSource, WorldSource},
};

pub(super) struct JourneyMapImport(Phase);

enum Phase {
    Choosing(MapPicker),
    Reading(ReadJob),
}

enum Search {
    Idle,
    Scanning(Receiver<io::Result<Vec<WorldSource>>>),
    Ready(Vec<WorldSource>),
    Failed(String),
}

struct MapPicker {
    instances: Vec<PathBuf>,
    path: PathBuf,
    search: Search,
    world: usize,
    map: usize,
}

enum Choice {
    Pending,
    Cancel,
    Browse,
    Import,
}

struct ReadJob {
    total: usize,
    progress: Arc<ReadProgress>,
    worker: Receiver<io::Result<Vec<MapTile>>>,
}

impl JourneyMapImport {
    pub(super) fn start(ctx: &Context) -> Self {
        let instances = journey_map_source::prism_instances();
        let path = instances.first().cloned().unwrap_or_default();
        let mut picker = MapPicker {
            instances,
            path,
            search: Search::Idle,
            world: 0,
            map: 0,
        };
        if !picker.path.as_os_str().is_empty() {
            picker.scan(ctx);
        }
        Self(Phase::Choosing(picker))
    }

    pub(super) fn use_folder(&mut self, ctx: &Context, path: PathBuf) {
        if let Phase::Choosing(picker) = &mut self.0 {
            picker.path = path;
            picker.scan(ctx);
        }
    }
}

impl MapPicker {
    fn scan(&mut self, ctx: &Context) {
        let path = self.path.clone();
        self.search = match background::start(ctx, "notesgraph-journeymap-scan", move || {
            journey_map_source::scan(&path)
        }) {
            Ok(worker) => Search::Scanning(worker),
            Err(error) => Search::Failed(error.to_string()),
        };
    }

    fn poll(&mut self) {
        let Search::Scanning(worker) = &self.search else {
            return;
        };
        match background::poll(worker, "Recherche des cartes JourneyMap interrompue.") {
            Ok(TaskPoll::Pending) => {}
            Ok(TaskPoll::Complete(worlds)) => {
                self.world = (0..worlds.len())
                    .max_by_key(|&index| worlds[index].maps[0].tiles.len())
                    .unwrap_or_default();
                self.map = 0;
                self.search = Search::Ready(worlds);
            }
            Err(error) => self.search = Search::Failed(error.to_string()),
        }
    }

    fn show(&mut self, ctx: &Context) -> Choice {
        self.poll();
        let dialog = Modal::new(Id::new("journeymap-picker")).show(ctx, |ui| {
            ui.set_width(510.0);
            ui.heading("Importer une carte Minecraft");
            if self.show_source(ui) {
                return Choice::Browse;
            }
            ui.separator();

            let mut can_import = false;
            match &self.search {
                Search::Idle => {}
                Search::Scanning(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Recherche des cartes JourneyMap…");
                    });
                }
                Search::Failed(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                Search::Ready(worlds) => {
                    let before = self.world;
                    ui.horizontal(|ui| {
                        ui.label("Monde");
                        ComboBox::from_id_salt("journeymap-world")
                            .width(410.0)
                            .selected_text(&worlds[self.world].title)
                            .show_ui(ui, |ui| {
                                for (index, world) in worlds.iter().enumerate() {
                                    ui.selectable_value(&mut self.world, index, &world.title);
                                }
                            });
                    });
                    if self.world != before {
                        self.map = 0;
                    }
                    let maps = &worlds[self.world].maps;
                    ui.horizontal(|ui| {
                        ui.label("Vue");
                        ComboBox::from_id_salt("journeymap-layer")
                            .width(290.0)
                            .selected_text(maps[self.map].title())
                            .show_ui(ui, |ui| {
                                for (index, map) in maps.iter().enumerate() {
                                    ui.selectable_value(&mut self.map, index, map.title());
                                }
                            });
                        ui.label(format!("{} tuiles", maps[self.map].tiles.len()));
                    });
                    can_import = true;
                }
            }

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(can_import, Button::new("Importer"))
                    .clicked()
                {
                    Choice::Import
                } else if ui.button("Annuler").clicked() {
                    Choice::Cancel
                } else {
                    Choice::Pending
                }
            })
            .inner
        });
        if dialog.should_close() {
            Choice::Cancel
        } else {
            dialog.inner
        }
    }

    fn show_source(&mut self, ui: &mut Ui) -> bool {
        if !self.instances.is_empty() {
            let selected = self
                .instances
                .iter()
                .find(|instance| **instance == self.path);
            let name = selected
                .and_then(|instance| instance.file_name())
                .map_or_else(
                    || "Choisir une instance PrismLauncher".into(),
                    |name| name.to_string_lossy(),
                );
            let mut chosen = None;
            ui.horizontal(|ui| {
                ui.label("Instance");
                ComboBox::from_id_salt("journeymap-instance")
                    .selected_text(name)
                    .width(385.0)
                    .show_ui(ui, |ui| {
                        for path in &self.instances {
                            let label = path.file_name().unwrap_or_default().to_string_lossy();
                            let current = selected == Some(path);
                            if ui.selectable_label(current, label).clicked() {
                                chosen = Some(path.clone());
                            }
                        }
                    });
            });
            if let Some(path) = chosen {
                self.path = path;
                self.scan(ui.ctx());
            }
        }

        ui.label("Dossier de l’instance ou de JourneyMap");
        let mut path = self.path.to_string_lossy().into_owned();
        let field = ui.add(TextEdit::singleline(&mut path).desired_width(f32::INFINITY));
        if field.changed() {
            self.path = PathBuf::from(path.trim());
            self.search = Search::Idle;
        }
        let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            let button = ui.add_enabled(
                !self.path.as_os_str().is_empty() && !matches!(self.search, Search::Scanning(_)),
                Button::new("Chercher les cartes"),
            );
            if button.clicked() || (button.enabled() && enter) {
                self.scan(ui.ctx());
            }
            ui.button("Parcourir…").clicked()
        })
        .inner
    }

    fn take_tiles(self) -> Vec<TileSource> {
        let Search::Ready(mut worlds) = self.search else {
            unreachable!("carte sélectionnée");
        };
        std::mem::take(&mut worlds[self.world].maps[self.map].tiles)
    }
}

impl ReadJob {
    fn start(ctx: &Context, sources: Vec<TileSource>) -> io::Result<Self> {
        let total = sources.len();
        let progress = Arc::new(ReadProgress::default());
        let reading = Arc::clone(&progress);
        let worker = background::start(ctx, "notesgraph-journeymap-import", move || {
            journey_map_source::read_tiles(sources, &reading)
        })?;
        ctx.request_repaint();
        Ok(Self {
            total,
            progress,
            worker,
        })
    }

    fn keep_open(&self, ctx: &Context) -> bool {
        let dialog = Modal::new(Id::new("journeymap-progress")).show(ctx, |ui| {
            let completed = self.progress.completed();
            ui.label("Lecture des tuiles JourneyMap…");
            ui.add(
                egui::ProgressBar::new(completed as f32 / self.total as f32)
                    .desired_width(280.0)
                    .text(format!("{completed} / {} tuiles", self.total)),
            );
            ui.button("Annuler").clicked()
        });
        ctx.request_repaint_after(Duration::from_millis(80));
        !dialog.inner && !dialog.should_close()
    }
}

impl Drop for ReadJob {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

impl NotesGraph {
    pub(super) fn show_journey_map_import(&mut self, ctx: &Context) {
        if self.file_picker.is_some() {
            return;
        }
        let Some(JourneyMapImport(phase)) = self.journey_map_import.take() else {
            return;
        };
        let next = match phase {
            Phase::Choosing(mut picker) => match picker.show(ctx) {
                Choice::Pending => Ok(Some(Phase::Choosing(picker))),
                Choice::Cancel => Ok(None),
                Choice::Browse => {
                    let directory = if picker.path.is_dir() {
                        picker.path.clone()
                    } else {
                        self.host.home_dir().unwrap_or_default()
                    };
                    match FilePicker::start(
                        ctx,
                        PickerMode::JourneyMap,
                        &directory,
                        self.host.as_ref(),
                    ) {
                        Ok(picker) => self.file_picker = Some(picker),
                        Err(error) => self.file_error = Some(error.to_string()),
                    }
                    Ok(Some(Phase::Choosing(picker)))
                }
                Choice::Import => {
                    ReadJob::start(ctx, picker.take_tiles()).map(|job| Some(Phase::Reading(job)))
                }
            },
            Phase::Reading(job) => {
                match background::poll(&job.worker, "Import JourneyMap interrompu.") {
                    Ok(TaskPoll::Complete(tiles)) => {
                        self.insert_journey_map(ctx, tiles).map(|()| None)
                    }
                    Ok(TaskPoll::Pending) => Ok(job.keep_open(ctx).then_some(Phase::Reading(job))),
                    Err(error) => Err(error),
                }
            }
        };
        match next {
            Ok(next) => self.journey_map_import = next.map(JourneyMapImport),
            Err(error) => self.file_error = Some(error.to_string()),
        }
    }

    fn insert_journey_map(&mut self, ctx: &Context, tiles: Vec<MapTile>) -> io::Result<()> {
        let (items, camera) = place(tiles, self.document.active(), self.viewport)?;
        self.edits.append_items_with_title(
            &mut self.document,
            items,
            "Import d’une carte Minecraft",
        );
        self.document.active_mut().camera = camera;
        self.selection.clear();
        self.pen_anchor = None;
        self.storage.changed();
        ctx.request_repaint();
        Ok(())
    }
}

fn place(tiles: Vec<MapTile>, board: &Board, viewport: Rect) -> io::Result<(Vec<Item>, Camera)> {
    let Some(first) = tiles.first() else {
        return Err(io::Error::other(
            "La carte JourneyMap ne contient aucune tuile.",
        ));
    };
    let mut min = first.position;
    let mut max = first.position;
    for tile in &tiles[1..] {
        min.x = min.x.min(tile.position.x);
        min.z = min.z.min(tile.position.z);
        max.x = max.x.max(tile.position.x);
        max.z = max.z.max(tile.position.z);
    }
    let side = f64::from(REGION_SIDE);
    let native_origin = WorldPoint::from_units(f64::from(min.x) * side, f64::from(min.z) * side);
    let half_size = WorldPoint::from_units(
        (f64::from(max.x) - f64::from(min.x) + 1.0) * side * 0.5,
        (f64::from(max.z) - f64::from(min.z) + 1.0) * side * 0.5,
    );
    let viewport_size = if viewport.is_positive() && viewport.is_finite() {
        viewport.size()
    } else {
        vec2(900.0, 600.0)
    };
    let available = (viewport_size - Vec2::splat(64.0)).max(Vec2::splat(1.0));
    let fit = (f64::from(available.x) / (half_size.x.scaled(0) * 2.0))
        .min(f64::from(available.y) / (half_size.y.scaled(0) * 2.0))
        .min(1.0) as f32;
    let mut camera = Camera::default();
    camera.zoom_at(fit, Pos2::ZERO, Rect::ZERO);
    let origin = if let Some(right) = board
        .items()
        .iter()
        .filter_map(Item::visibility_bounds)
        .map(|bounds| bounds.max.x)
        .max()
    {
        WorldPoint {
            x: &right + &camera.zoom.world_length(44.0),
            y: &board.camera.center.y - &half_size.y,
        }
    } else {
        native_origin.clone()
    };
    camera.center = origin.offset(&half_size);
    let shift = origin.difference(&native_origin);
    let group =
        if tiles.len() > 1 {
            Some(board.last_group_id().checked_add(1).ok_or_else(|| {
                io::Error::other("Impossible d’ajouter un identifiant de groupe.")
            })?)
        } else {
            None
        };
    let items = tiles
        .into_iter()
        .map(|tile| {
            let center = WorldPoint::from_units(
                (f64::from(tile.position.x) + 0.5) * side,
                (f64::from(tile.position.z) + 0.5) * side,
            );
            let mut image = ImageBlock::new(
                center.offset(&shift),
                Zoom::default(),
                Vec2::splat(REGION_SIDE as f32),
                tile.raster,
            );
            image.pixelated = true;
            Item::Image(image).with_group(group)
        })
        .collect();
    Ok((items, camera))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::journey_map_source::RegionPos,
        board::items::RasterImage,
        document::{Document, storage::Storage},
    };

    #[test]
    fn import_keeps_coordinates_gaps_and_tiles_through_history_and_storage() {
        let ctx = Context::default();
        let folder = tempfile::tempdir().unwrap();
        let document = Document::default();
        let storage =
            Storage::save_as(folder.path().join("Carte.notesgraph"), &document, false).unwrap();
        let mut app = NotesGraph::new(&ctx, storage, document);
        app.viewport = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 620.0));
        let raster = RasterImage::from_rgba(1, 1, &[10, 20, 30, 255]).unwrap();
        let tiles = || {
            [RegionPos { x: -2, z: 1 }, RegionPos { x: 1, z: 2 }]
                .into_iter()
                .map(|position| MapTile {
                    position,
                    raster: raster.clone(),
                })
                .collect()
        };
        app.insert_journey_map(&ctx, tiles()).unwrap();
        let items = app.document.active().items();
        let first = items[0].visibility_bounds().unwrap();
        let second = items[1].visibility_bounds().unwrap();
        assert_eq!(first.min, WorldPoint::from_units(-1024.0, 512.0));
        assert_eq!(second.min, WorldPoint::from_units(512.0, 1024.0));
        assert_eq!(items[0].group_id(), items[1].group_id());
        assert!(items[0].group_id().is_some());
        let pixels_are_sharp =
            |item: &Item| matches!(item.content(), Item::Image(image) if image.pixelated);
        assert!(items.iter().all(pixels_are_sharp));
        assert_eq!(
            app.document.active().camera.center,
            WorldPoint::from_units(0.0, 1024.0)
        );
        assert_eq!(
            app.edits.describe(app.edits.current()).0,
            "Import d’une carte Minecraft"
        );

        let saved = serde_json::to_vec(&app.document).unwrap();
        let reopened = Document::read(saved.as_slice()).unwrap();
        assert!(reopened.active().items() == items);
        assert!(app.edits.undo(&mut app.document));
        assert!(app.document.active().items().is_empty());
        assert!(app.edits.redo(&mut app.document));
        assert!(app.document.active().items() == reopened.active().items());

        assert!(app.edits.set_image_sampling(&mut app.document, 0..2, false));
        assert!(
            app.document
                .active()
                .items()
                .iter()
                .all(|item| !pixels_are_sharp(item))
        );
        assert!(app.edits.undo(&mut app.document));
        assert!(app.document.active().items().iter().all(pixels_are_sharp));

        app.insert_journey_map(&ctx, tiles()).unwrap();
        let items = app.document.active().items();
        assert!(items[2].visibility_bounds().unwrap().min.x > second.max.x);
        assert_ne!(items[0].group_id(), items[2].group_id());
    }
}
