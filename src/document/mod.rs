use std::{
    collections::BTreeMap,
    io::{self, BufRead, Read},
};

use flate2::bufread::GzDecoder;
use serde::{Deserialize, Serialize};

pub mod clipboard;
pub mod history;
pub mod storage;
mod visibility;

use egui::{Painter, Rect};

use crate::{
    app::theme::Palette,
    board::{
        camera::{Background, Camera},
        coordinates::{WorldBounds, WorldPoint},
        items::{Item, ItemGeometry, ItemPosition},
    },
};
use visibility::VisibilityIndex;

const FORMAT: &str = "notesgraph";
const VERSION: u32 = 3;

pub type CanvasId = u64;
pub const ROOT: CanvasId = 0;

#[derive(PartialEq, serde::Deserialize, serde::Serialize)]
pub struct Waypoint {
    pub name: String,
    pub camera: Camera,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Board {
    pub name: String,
    parent: Option<CanvasId>,
    pub camera: Camera,
    #[serde(default, skip_serializing_if = "Background::is_grid")]
    pub background: Background,
    items: Vec<Item>,
    pub waypoints: Vec<Waypoint>,
    #[serde(skip)]
    visibility: VisibilityIndex,
}

impl Board {
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn move_items(&mut self, origins: &[(usize, ItemPosition)], delta: &WorldPoint) {
        for (index, position) in origins {
            self.items[*index].move_from(position, delta);
            self.visibility.item_changed(*index);
        }
    }

    pub fn swap_item_positions(&mut self, positions: &mut [(usize, ItemPosition)]) {
        for (index, position) in positions {
            self.items[*index].swap_position(position);
            self.visibility.item_changed(*index);
        }
    }

    pub fn paint_items(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
    ) -> Vec<(usize, ItemGeometry)> {
        let pixel = painter.pixels_per_point().recip();
        let margin = viewport.expand(pixel);
        let area = WorldBounds {
            min: camera.to_world(margin.min, viewport),
            max: camera.to_world(margin.max, viewport),
        };
        let pixel = camera.zoom.world_length(pixel);
        self.visibility
            .visible(&self.items, &area, &pixel)
            .into_iter()
            .map(|index| {
                (
                    index,
                    self.items[index].paint(painter, camera, viewport, palette),
                )
            })
            .filter(|(_, geometry)| !geometry.bounds.is_negative())
            .collect()
    }
}

#[derive(Deserialize, Serialize)]
pub struct Document {
    format: String,
    version: u32,
    pub dark: bool,
    active: CanvasId,
    boards: BTreeMap<CanvasId, Board>,
    #[serde(default)]
    last_canvas_id: CanvasId,
}

#[derive(Deserialize)]
struct LegacyBoard {
    dark: bool,
    camera: Camera,
    items: Vec<Item>,
    waypoints: Vec<Waypoint>,
}

pub struct CanvasChoice {
    pub id: CanvasId,
    pub name: String,
    pub path: String,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            dark: true,
            active: ROOT,
            last_canvas_id: ROOT,
            boards: BTreeMap::from([(
                ROOT,
                Board {
                    name: "Tableau principal".into(),
                    ..Board::default()
                },
            )]),
        }
    }
}

impl Document {
    pub fn read(mut reader: impl BufRead) -> io::Result<Self> {
        if reader.fill_buf()?.starts_with(&[0x1f, 0x8b]) {
            Self::read_json(GzDecoder::new(reader))
        } else {
            Self::read_json(reader)
        }
    }

    fn read_json(reader: impl Read) -> io::Result<Self> {
        let json: serde_json::Value = serde_json::from_reader(reader)?;
        if json.get("format").and_then(|field| field.as_str()) != Some(FORMAT) {
            return Err(io::Error::other("Format de tableau inconnu"));
        }
        let mut document = match json.get("version").and_then(|field| field.as_u64()) {
            Some(1) => {
                let legacy: LegacyBoard = serde_json::from_value(json)?;
                let mut document = Self {
                    dark: legacy.dark,
                    ..Self::default()
                };
                let board = document.active_mut();
                board.camera = legacy.camera;
                board.items = legacy.items;
                board.waypoints = legacy.waypoints;
                document
            }
            Some(2 | 3) => serde_json::from_value(json)?,
            Some(version) => {
                return Err(io::Error::other(format!(
                    "Version non prise en charge ({version})"
                )));
            }
            None => return Err(io::Error::other("Version de tableau manquante ou invalide")),
        };
        document.version = VERSION;
        document.check()?;
        Ok(document)
    }

    pub fn active_id(&self) -> CanvasId {
        self.active
    }

    pub fn active(&self) -> &Board {
        &self.boards[&self.active]
    }

    pub fn active_mut(&mut self) -> &mut Board {
        self.boards
            .get_mut(&self.active)
            .expect("tableau actif valide")
    }

    pub fn activate(&mut self, id: CanvasId) -> io::Result<()> {
        if !self.boards.contains_key(&id) {
            return Err(io::Error::other(
                "Le tableau de destination est introuvable dans ce fichier.",
            ));
        }
        self.active = id;
        Ok(())
    }

    pub fn add_child(&mut self, name: String) -> io::Result<CanvasId> {
        let id = self
            .boards
            .last_key_value()
            .and_then(|(&last, _)| last.max(self.last_canvas_id).checked_add(1))
            .ok_or_else(|| io::Error::other("Impossible d’ajouter un identifiant de tableau."))?;
        self.boards.insert(
            id,
            Board {
                name,
                parent: Some(self.active),
                ..Board::default()
            },
        );
        self.last_canvas_id = id;
        Ok(id)
    }

    pub fn contains(&self, id: CanvasId) -> bool {
        self.boards.contains_key(&id)
    }

    pub fn take_child(&mut self, id: CanvasId) -> Board {
        debug_assert!(id != ROOT && id != self.active);
        self.boards
            .remove(&id)
            .expect("sous-tableau de la révision")
    }

    pub fn restore_child(&mut self, id: CanvasId, board: Board) {
        assert!(self.boards.insert(id, board).is_none());
    }

    pub fn ancestry(&self) -> Vec<(CanvasId, &str)> {
        let mut path = Vec::new();
        let mut cursor = Some(self.active);
        while let Some(id) = cursor {
            let board = &self.boards[&id];
            path.push((id, board.name.as_str()));
            cursor = board.parent;
        }
        path.reverse();
        path
    }

    pub fn choices(&self) -> Vec<CanvasChoice> {
        let children = self.children();
        let mut choices = Vec::new();
        let mut pending = vec![(ROOT, String::new())];
        while let Some((id, prefix)) = pending.pop() {
            let name = &self.boards[&id].name;
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix} / {name}")
            };
            if let Some(children) = children.get(&id) {
                pending.extend(children.iter().rev().map(|&id| (id, path.clone())));
            }
            choices.push(CanvasChoice {
                id,
                name: name.clone(),
                path,
            });
        }
        choices
    }

    fn children(&self) -> BTreeMap<CanvasId, Vec<CanvasId>> {
        let mut children = BTreeMap::<_, Vec<_>>::new();
        for (&id, board) in &self.boards {
            if let Some(parent) = board.parent {
                children.entry(parent).or_default().push(id);
            }
        }
        children
    }

    pub fn check(&self) -> io::Result<()> {
        if !self
            .boards
            .get(&ROOT)
            .is_some_and(|board| board.parent.is_none())
            || !self.boards.contains_key(&self.active)
        {
            return Err(io::Error::other("Tableau principal ou actif manquant"));
        }

        let children = self.children();
        let mut pending = vec![ROOT];
        let mut count = 0;
        while let Some(id) = pending.pop() {
            count += 1;
            if let Some(children) = children.get(&id) {
                pending.extend(children);
            }
        }
        if count != self.boards.len() {
            return Err(io::Error::other("Hiérarchie des tableaux invalide"));
        }

        for board in self.boards.values() {
            if board.name.trim().is_empty() || board.items.iter().any(|item| !item.is_valid()) {
                return Err(io::Error::other(
                    "Le fichier contient des coordonnées ou des objets invalides",
                ));
            }
            if board.items.iter().any(|item| {
                matches!(item, Item::Link(link)
                    if link.target.file.is_none() && !self.boards.contains_key(&link.target.id))
            }) {
                return Err(io::Error::other(
                    "Un lien interne pointe vers un tableau introuvable",
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::coordinates::WorldPoint;
    use crate::board::{
        items::DrawingPath,
        link::{CanvasTarget, LinkBlock},
    };

    #[test]
    fn version_one_becomes_the_root_board() {
        let legacy = br#"{
            "format":"notesgraph","version":1,"dark":false,
            "camera":{"center":{"x":14,"y":38},"zoom":2},
            "items":[{"Drawing":{"Freehand":[{"x":0,"y":0}]}}],
            "waypoints":[{"name":"Chapitre","camera":{"center":{"x":1,"y":2},"zoom":1}}]
        }"#;
        let document = Document::read(legacy.as_slice()).unwrap();
        assert_eq!(document.active_id(), ROOT);
        assert!(!document.dark);
        assert_eq!(
            document.active().camera.center,
            WorldPoint::from_units(14.0, 38.0)
        );
        assert_eq!(document.active().waypoints[0].name, "Chapitre");
        assert!(matches!(&document.active().items[0],
            Item::Drawing(drawing) if matches!(drawing.path(), DrawingPath::Freehand(points) if points == &[WorldPoint::ZERO])));
        let saved = serde_json::to_value(&document).unwrap();
        assert_eq!(saved["version"], VERSION);
    }

    #[test]
    fn canvases_keep_identity_and_content_after_reloading() {
        let mut document = Document::default();
        let chapter = document.add_child("Chapitre".into()).unwrap();
        document.activate(chapter).unwrap();
        let exercise = document.add_child("Exercice".into()).unwrap();
        document.activate(exercise).unwrap();
        document.active_mut().camera.center = WorldPoint::from_units(120.0, -490.0);
        document.active_mut().items.push(Item::Link(LinkBlock {
            position: WorldPoint::ZERO,
            scale: Default::default(),
            label: "Retour au début".into(),
            target: CanvasTarget::local(ROOT),
        }));
        document.activate(ROOT).unwrap();
        document.active_mut().items.push(Item::Link(LinkBlock {
            position: WorldPoint::ZERO,
            scale: Default::default(),
            label: "Accès direct à l’exercice".into(),
            target: CanvasTarget::local(exercise),
        }));

        let bytes = serde_json::to_vec(&document).unwrap();
        let mut reloaded = Document::read(bytes.as_slice()).unwrap();
        let Item::Link(link) = &reloaded.active().items[0] else {
            panic!("Lien interne manquant");
        };
        reloaded.activate(link.target.id).unwrap();
        assert_eq!(
            reloaded.active().camera.center,
            WorldPoint::from_units(120.0, -490.0)
        );
        assert_eq!(
            reloaded.ancestry(),
            vec![
                (ROOT, "Tableau principal"),
                (chapter, "Chapitre"),
                (exercise, "Exercice")
            ]
        );
        assert_eq!(
            reloaded.choices()[2].path,
            "Tableau principal / Chapitre / Exercice"
        );
    }

    #[test]
    fn disconnected_parent_cycles_are_rejected() {
        let mut document = Document::default();
        let parent = document.add_child("Chapitre".into()).unwrap();
        document.activate(parent).unwrap();
        let child = document.add_child("Exercice".into()).unwrap();
        document.boards.get_mut(&parent).unwrap().parent = Some(child);
        assert!(document.check().is_err());
    }
}
