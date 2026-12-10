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
    preview: Option<FillPreview>,
}

struct FillPreview {
    path: Path,
    art: VectorArt,
    geometry: Option<ProjectedRegion>,
}

struct ProjectedRegion {
    camera: Camera,
    viewport: Rect,
    rings: Arc<[Vec<Pos2>]>,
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

    pub(super) fn world_rings(&self) -> impl Iterator<Item = Vec<WorldPoint>> + '_ {
        self.rings.iter().map(|ring| {
            ring.iter()
                .map(|point| {
                    self.position
                        .offset(&self.scale.world_delta(point.to_vec2()))
                })
                .collect()
        })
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
            return ItemGeometry::region(Rect::NOTHING, Arc::default());
        }
        if self.preview.is_none() {
            let mut path = PathBuilder::new();
            for ring in self.rings.iter() {
                add_polygon(&mut path, ring);
            }
            let Some(path) = path.finish() else {
                return ItemGeometry::region(Rect::NOTHING, Arc::default());
            };
            let art = VectorArt::filled(path.clone(), FillRule::EvenOdd, self.color);
            self.preview = Some(FillPreview {
                path,
                art,
                geometry: None,
            });
        }
        let preview = self.preview.as_mut().expect("contours du remplissage");
        preview.art.paint(painter, &placement, self.color.a());
        let relative = Camera {
            center: camera.center.difference(&self.position),
            zoom: camera.zoom,
        };
        if preview
            .geometry
            .as_ref()
            .is_none_or(|current| current.camera != relative || current.viewport != viewport)
        {
            let rings = project_rings(
                &self.rings,
                &preview.path,
                &placement,
                &relative,
                bounds,
                *self.bounds.get().expect("bornes du remplissage"),
            );
            preview.geometry = Some(ProjectedRegion {
                camera: relative,
                viewport,
                rings,
            });
        }
        let geometry = preview.geometry.as_ref().expect("contours projetés");
        ItemGeometry::region(bounds, Arc::clone(&geometry.rings))
    }
}

fn project_rings(
    rings: &[Vec<Pos2>],
    path: &Path,
    placement: &Placement<'_>,
    relative: &Camera,
    bounds: Rect,
    local: Rect,
) -> Arc<[Vec<Pos2>]> {
    let viewport = placement.viewport;
    if bounds.size().max_elem() > 65_536.0 {
        return vector_clip::clip(path, placement, viewport, 1.0).map_or_else(
            Arc::default,
            |path| {
                let mut rings = Vec::new();
                for segment in path.segments() {
                    match segment {
                        PathSegment::MoveTo(point) => {
                            rings.push(vec![viewport.min + pos2(point.x, point.y).to_vec2()]);
                        }
                        PathSegment::LineTo(point) => {
                            if let Some(ring) = rings.last_mut() {
                                ring.push(viewport.min + pos2(point.x, point.y).to_vec2());
                            }
                        }
                        _ => {}
                    }
                }
                rings.into()
            },
        );
    }
    let projector = relative.projector(viewport);
    let origin = projector.project(&WorldPoint::ZERO);
    let scale = relative.zoom.units_on_screen(placement.scale, 1.0);
    let local_extent = local
        .min
        .to_vec2()
        .abs()
        .max(local.max.to_vec2().abs())
        .max_elem();
    let fast = (origin - viewport.center()).abs().max_elem() < 65_536.0
        && f64::from(local_extent) * scale < 65_536.0;
    let project = |point: Pos2| {
        if fast {
            pos2(
                (f64::from(origin.x) + f64::from(point.x) * scale) as f32,
                (f64::from(origin.y) + f64::from(point.y) * scale) as f32,
            )
        } else {
            projector.project(&placement.scale.world_delta(point.to_vec2()))
        }
    };
    rings
        .iter()
        .map(|ring| ring.iter().copied().map(project).collect())
        .collect()
}
