use std::{cell::OnceCell, sync::Arc};

use egui::{Color32, Painter, Pos2, Rect, pos2};
use resvg::tiny_skia::{FillRule, Path, PathBuilder, PathSegment};

use super::{ItemGeometry, geometry::add_polygon};
use crate::board::{
    camera::{Camera, Zoom},
    coordinates::{WorldBounds, WorldPoint},
    vector::{Placement, VectorArt},
    vector_clip,
};

#[derive(serde::Deserialize, serde::Serialize)]
pub struct FilledRegion {
    pub position: WorldPoint,
    scale: Zoom,
    rings: Arc<[Vec<Pos2>]>,
    color: Color32,
    #[serde(skip)]
    bounds: OnceCell<Rect>,
    #[serde(skip)]
    preview: Option<(Path, VectorArt)>,
}

impl PartialEq for FilledRegion {
    fn eq(&self, other: &Self) -> bool {
        self.position == other.position
            && self.scale == other.scale
            && self.rings == other.rings
            && self.color == other.color
    }
}

impl Clone for FilledRegion {
    fn clone(&self) -> Self {
        Self {
            position: self.position.clone(),
            scale: self.scale,
            rings: Arc::clone(&self.rings),
            color: self.color,
            bounds: OnceCell::new(),
            preview: None,
        }
    }
}

impl FilledRegion {
    pub fn new(position: WorldPoint, scale: Zoom, rings: Vec<Vec<Pos2>>, color: Color32) -> Self {
        Self {
            position,
            scale,
            rings: rings.into(),
            color,
            bounds: OnceCell::new(),
            preview: None,
        }
    }

    pub(super) fn clear_preview(&mut self) {
        self.preview = None;
    }

    pub(super) fn is_valid(&self) -> bool {
        !self.rings.is_empty()
            && self.rings.iter().all(|ring| {
                ring.len() >= 3
                    && ring
                        .iter()
                        .all(|point| point.x.is_finite() && point.y.is_finite())
            })
    }

    pub(super) fn world_bounds(&self) -> WorldBounds {
        let local = self.bounds.get_or_init(|| {
            self.rings.iter().fold(Rect::NOTHING, |bounds, ring| {
                bounds.union(Rect::from_points(ring))
            })
        });
        let world = |point: Pos2| {
            self.position
                .offset(&self.scale.world_delta(point.to_vec2()))
        };
        WorldBounds {
            min: world(local.min),
            max: world(local.max),
        }
    }

    pub(super) fn world_points(&self) -> impl Iterator<Item = WorldPoint> + '_ {
        self.rings.iter().flatten().map(|point| {
            self.position
                .offset(&self.scale.world_delta(point.to_vec2()))
        })
    }

    pub(super) fn paint(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
    ) -> ItemGeometry {
        let world = self.world_bounds();
        let bounds = Rect::from_min_max(
            camera.to_screen(&world.min, viewport),
            camera.to_screen(&world.max, viewport),
        );
        let placement = Placement {
            camera,
            viewport,
            origin: &self.position,
            scale: self.scale,
            unit: 1.0,
        };
        if !bounds.intersects(viewport) {
            return ItemGeometry::region(Rect::NOTHING, Vec::new());
        }
        if self.preview.is_none() {
            let mut path = PathBuilder::new();
            for ring in self.rings.iter() {
                add_polygon(&mut path, ring);
            }
            let Some(path) = path.finish() else {
                return ItemGeometry::region(Rect::NOTHING, Vec::new());
            };
            let art = VectorArt::filled(path.clone(), FillRule::EvenOdd, self.color);
            self.preview = Some((path, art));
        }
        let preview = self.preview.as_mut().expect("contours du remplissage");
        preview.1.paint(painter, &placement, self.color.a());
        let rings = if bounds.size().max_elem() > 65_536.0 {
            vector_clip::clip(&preview.0, &placement, viewport, 1.0).map_or_else(Vec::new, |path| {
                let mut rings = Vec::new();
                for segment in path.segments() {
                    match segment {
                        PathSegment::MoveTo(point) => {
                            rings.push(vec![viewport.min + pos2(point.x, point.y).to_vec2()])
                        }
                        PathSegment::LineTo(point) => {
                            if let Some(ring) = rings.last_mut() {
                                ring.push(viewport.min + pos2(point.x, point.y).to_vec2());
                            }
                        }
                        _ => {}
                    }
                }
                rings
            })
        } else {
            self.rings
                .iter()
                .map(|ring| ring.iter().map(|&point| placement.project(point)).collect())
                .collect()
        };
        ItemGeometry::region(bounds, rings)
    }
}
