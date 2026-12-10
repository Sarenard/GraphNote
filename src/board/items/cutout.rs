use std::{
    ops::RangeInclusive,
    sync::{Arc, OnceLock},
};

use eframe::{
    egui_glow::CallbackFn,
    glow::{self, HasContext},
};
use egui::{Color32, Mesh, PaintCallback, Painter, Pos2, Rect, Shape, Vec2};
use serde::{Deserialize, Serialize};

use crate::{
    app::theme::Palette,
    board::{
        camera::Camera,
        coordinates::{Coordinate, WorldBounds, WorldPoint},
    },
};

use super::{
    Item, ItemGeometry, brush,
    drawing::{screen_runs, simplify_screen_run},
    fragment::{self, Fragment},
    transform::Linear,
};

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct ErasePath {
    pub(super) points: Arc<[WorldPoint]>,
    pub(super) radius: Coordinate,
    #[serde(skip)]
    bounds: OnceLock<Option<WorldBounds>>,
}

impl PartialEq for ErasePath {
    fn eq(&self, other: &Self) -> bool {
        self.radius == other.radius && self.points == other.points
    }
}

impl ErasePath {
    pub(crate) fn new(points: &[WorldPoint], anchor: &WorldPoint, radius: &Coordinate) -> Self {
        Self {
            points: points
                .iter()
                .map(|point| point.difference(anchor))
                .collect(),
            radius: radius.clone(),
            bounds: OnceLock::new(),
        }
    }

    fn transformed(&self, linear: &Linear, scale: &Coordinate) -> Self {
        Self {
            points: self
                .points
                .iter()
                .map(|point| linear.apply(point))
                .collect(),
            radius: &self.radius * scale,
            bounds: OnceLock::new(),
        }
    }

    pub(super) fn local_bounds(&self) -> Option<&WorldBounds> {
        self.bounds
            .get_or_init(|| {
                let mut bounds = WorldBounds::from_points(self.points.iter())?;
                bounds.expand(&self.radius);
                Some(bounds)
            })
            .as_ref()
    }

    pub(super) fn covers(&self, bounds: &WorldBounds, anchor: &WorldPoint) -> bool {
        let local = WorldBounds {
            min: bounds.min.difference(anchor),
            max: bounds.max.difference(anchor),
        };
        if !self
            .local_bounds()
            .is_some_and(|bounds| bounds.contains(&local))
        {
            return false;
        }
        let corners = local.corners();
        let square = |point: &WorldPoint| &(&point.x * &point.x) + &(&point.y * &point.y);
        let radius_sq = &self.radius * &self.radius;
        let covers_segment = |start: &WorldPoint, end: &WorldPoint| {
            let axis = end.difference(start);
            let length_sq = square(&axis);
            corners.iter().all(|corner| {
                let offset = corner.difference(start);
                let along = &(&axis.x * &offset.x) + &(&axis.y * &offset.y);
                if along <= Coordinate::ZERO {
                    square(&offset) <= radius_sq
                } else if along >= length_sq {
                    square(&corner.difference(end)) <= radius_sq
                } else {
                    let cross = &(&axis.x * &offset.y) - &(&axis.y * &offset.x);
                    &cross * &cross <= &radius_sq * &length_sq
                }
            })
        };
        match self.points.as_ref() {
            [point] => covers_segment(point, point),
            points => points
                .windows(2)
                .any(|pair| covers_segment(&pair[0], &pair[1])),
        }
    }

    fn project(
        &self,
        camera: &Camera,
        viewport: Rect,
        pixels_per_point: f32,
        visible: &WorldBounds,
        outlines: &mut Vec<CutOutline>,
    ) -> bool {
        let radius = camera.zoom.screen_length(&self.radius);
        if radius * pixels_per_point < 0.25 {
            return false;
        }
        if self
            .local_bounds()
            .is_none_or(|bounds| !bounds.intersects(visible))
        {
            return false;
        }
        let big = radius > (2.0 * viewport.size().max_elem()).max(2048.0);
        if !big {
            let clip = viewport.expand(radius);
            let kernel = CapsuleKernel::new(radius, pixels_per_point);
            for run in screen_runs(&self.points, camera, viewport, clip) {
                let run = simplify_screen_run(run, 0.125 / pixels_per_point);
                kernel.outlines(&run, viewport, outlines);
            }
            return false;
        }
        let local_viewport = viewport.translate(-viewport.center().to_vec2());
        let extent = viewport.size().length();
        let draw = |first: &WorldPoint, last: &WorldPoint| {
            // Cull before projecting, particularly when a gesture spans a large board.
            if (&first.x).min(&last.x) - &self.radius > visible.max.x
                || (&first.x).max(&last.x) + &self.radius < visible.min.x
                || (&first.y).min(&last.y) - &self.radius > visible.max.y
                || (&first.y).max(&last.y) + &self.radius < visible.min.y
            {
                return None;
            }
            let capsule = brush::Capsule::new(camera, first, last, &self.radius);
            let points = capsule.clip(
                local_viewport,
                pixels_per_point,
                radius < extent * extent * pixels_per_point,
            );
            CutOutline::new(
                points
                    .into_iter()
                    .map(|p| p + viewport.center().to_vec2())
                    .collect(),
            )
        };
        let mut append = |first, last| {
            if let Some(cut) = draw(first, last) {
                let covers_view = cut.covers(viewport);
                outlines.push(cut);
                covers_view
            } else {
                false
            }
        };
        match self.points.as_ref() {
            [point] => append(point, point),
            points => points.windows(2).any(|pair| append(&pair[0], &pair[1])),
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct ErasedItem {
    pub(super) item: Box<Item>,
    cuts: Arc<Vec<ErasePath>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fragment: Option<Fragment>,
    #[serde(skip)]
    projection: Option<CutoutProjection>,
}

impl Clone for ErasedItem {
    fn clone(&self) -> Self {
        self.with_item((*self.item).clone())
    }
}

impl PartialEq for ErasedItem {
    fn eq(&self, other: &Self) -> bool {
        self.item == other.item && self.cuts == other.cuts && self.fragment == other.fragment
    }
}

struct CutoutProjection {
    view: CutoutView,
    outlines: Arc<[CutOutline]>,
    mask: Option<Shape>,
    covers_view: bool,
    fragment: Option<(Arc<[Vec<Pos2>]>, Shape)>,
}

#[derive(PartialEq)]
struct CutoutView {
    camera: Camera,
    viewport: Rect,
    pixels_per_point: f32,
}

impl CutoutProjection {
    fn new(view: CutoutView, cuts: &[ErasePath], fragment: Option<&Fragment>) -> Self {
        let mut outlines = Vec::new();
        let visible = WorldBounds {
            min: view.camera.to_world(view.viewport.min, view.viewport),
            max: view.camera.to_world(view.viewport.max, view.viewport),
        };
        let covers_view = cuts.iter().any(|cut| {
            cut.project(
                &view.camera,
                view.viewport,
                view.pixels_per_point,
                &visible,
                &mut outlines,
            )
        });
        let mask = (!covers_view).then(|| mask_mesh(&outlines)).flatten();
        let fragment = fragment.filter(|_| !covers_view).map(|fragment| {
            let rings = fragment.project(&view.camera, view.viewport);
            let mask = Fragment::mask(&rings);
            (rings.into(), mask)
        });
        Self {
            fragment,
            view,
            outlines: outlines.into(),
            mask,
            covers_view,
        }
    }
}

impl ErasedItem {
    pub(super) fn new(item: Item, cuts: Vec<ErasePath>) -> Self {
        Self {
            item: Box::new(item),
            cuts: Arc::new(cuts),
            fragment: None,
            projection: None,
        }
    }

    pub(super) fn split(self, painter: &Painter, group: Option<u64>) -> Vec<Item> {
        match fragment::remaining(&self.item, self.fragment.as_ref(), &self.cuts, painter) {
            Some(remainder) if remainder.parts.len() != 1 || self.fragment.is_some() => {
                let group = if remainder.parts.len() == 1 {
                    group
                } else {
                    None
                };
                let cuts = Arc::new(remainder.unresolved_cuts);
                remainder
                    .parts
                    .into_iter()
                    .map(|fragment| {
                        let part = Self {
                            item: self.item.clone(),
                            cuts: Arc::clone(&cuts),
                            fragment: Some(fragment),
                            projection: None,
                        };
                        Item::Erased(part).with_group(group)
                    })
                    .collect()
            }
            _ => vec![Item::Erased(self).with_group(group)],
        }
    }

    pub(super) fn fragment_bounds(&self) -> Option<WorldBounds> {
        self.fragment.as_ref()?.world_bounds(self.item.anchor())
    }

    pub(super) fn add(&mut self, cuts: Vec<ErasePath>) {
        Arc::make_mut(&mut self.cuts).extend(cuts);
        self.projection = None;
    }

    pub(super) fn with_item(&self, item: Item) -> Self {
        Self {
            item: Box::new(item),
            cuts: Arc::clone(&self.cuts),
            fragment: self.fragment.clone(),
            projection: None,
        }
    }

    pub(super) fn clear_preview(&mut self) {
        self.projection = None;
        self.item.clear_preview();
    }

    pub(super) fn transform_cuts(&mut self, original: &Self, angle: f64, scale: f64) {
        let linear = Linear::new(angle, scale);
        let scale = Coordinate::from_float(scale);
        self.cuts = Arc::new(
            original
                .cuts
                .iter()
                .map(|cut| cut.transformed(&linear, &scale))
                .collect(),
        );
        self.fragment = original
            .fragment
            .as_ref()
            .map(|fragment| fragment.transformed(&linear));
        self.projection = None;
    }

    pub(super) fn is_valid(&self) -> bool {
        !matches!(&*self.item, Item::Grouped { .. } | Item::Erased(_))
            && self
                .fragment
                .as_ref()
                .map_or_else(|| !self.cuts.is_empty(), Fragment::is_valid)
            && self
                .cuts
                .iter()
                .all(|cut| cut.radius.positive() && !cut.points.is_empty())
            && self.item.is_valid()
    }

    pub(super) fn paint(
        &mut self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
        additional: Option<&CutPreview>,
    ) -> ItemGeometry {
        // Cuts are stored relative to the object. Project with a relative
        // camera instead of adding the anchor to every sample.
        let view = CutoutView {
            camera: Camera {
                center: camera.center.difference(self.item.anchor()),
                zoom: camera.zoom,
            },
            viewport,
            pixels_per_point: painter.pixels_per_point(),
        };
        if self
            .projection
            .as_ref()
            .is_none_or(|projection| projection.view != view)
        {
            self.projection = Some(CutoutProjection::new(
                view,
                &self.cuts,
                self.fragment.as_ref(),
            ));
        }
        let projection = self.projection.as_ref().expect("masque projeté");
        if projection.covers_view {
            return ItemGeometry::card(Rect::NOTHING);
        }
        let fragment = projection.fragment.as_ref();
        if fragment.is_some_and(|(rings, _)| rings.is_empty()) {
            return ItemGeometry::card(Rect::NOTHING);
        }
        let mut geometry = paint_cutouts(
            painter,
            projection.mask.as_ref(),
            additional,
            fragment.map(|(_, mask)| mask),
            || self.item.paint(painter, camera, viewport, palette),
        );
        if let Some((rings, _)) = fragment {
            geometry = ItemGeometry::fragment(Arc::clone(rings), geometry.is_region());
        }
        if !projection.outlines.is_empty() {
            geometry.cutouts = Some(Arc::clone(&projection.outlines));
        }
        geometry
    }
}

#[derive(Clone)]
pub(crate) struct CutOutline {
    pub(super) points: Vec<Pos2>,
    bounds: Rect,
}

impl CutOutline {
    fn new(points: Vec<Pos2>) -> Option<Self> {
        (points.len() >= 3).then(|| Self {
            bounds: Rect::from_points(&points),
            points,
        })
    }

    pub(super) fn contains(&self, point: Pos2) -> bool {
        self.bounds.contains(point) && self.encloses_sweep(point, point, 0.0)
    }

    fn covers(&self, rect: Rect) -> bool {
        [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ]
        .into_iter()
        .all(|corner| self.contains(corner))
    }

    pub(super) fn encloses_sweep(&self, start: Pos2, end: Pos2, radius: f32) -> bool {
        self.bounds.contains(start)
            && self.bounds.contains(end)
            && self
                .points
                .iter()
                .copied()
                .zip(self.points.iter().copied().cycle().skip(1))
                .all(|(a, b)| {
                    let edge = b - a;
                    let inside = |point: Pos2| {
                        let offset = point - a;
                        edge.x * offset.y - edge.y * offset.x >= radius * edge.length()
                    };
                    inside(start) && inside(end)
                })
    }
}

struct CapsuleKernel {
    radius: f32,
    arc: Vec<Vec2>,
}

impl CapsuleKernel {
    fn new(radius: f32, pixels_per_point: f32) -> Self {
        let steps = (std::f32::consts::PI * (radius * pixels_per_point).sqrt())
            .ceil()
            .clamp(4.0, 192.0) as usize;
        let sweep = std::f32::consts::PI / steps as f32;
        let arc = (0..=steps)
            .map(|i| Vec2::angled(-std::f32::consts::FRAC_PI_2 + i as f32 * sweep) * radius)
            .collect();
        Self { radius, arc }
    }

    fn outline(&self, start: Pos2, end: Pos2, viewport: Rect) -> Option<CutOutline> {
        let bounds = Rect::from_two_pos(start, end).expand(self.radius);
        if !bounds.intersects(viewport) {
            return None;
        }
        let tangent = if start == end {
            Vec2::X
        } else {
            (end - start).normalized()
        };
        let normal = Vec2::new(-tangent.y, tangent.x);
        let offsets = || {
            self.arc
                .iter()
                .map(|point| tangent * point.x + normal * point.y)
        };
        let points = offsets()
            .map(|offset| end + offset)
            .chain(offsets().map(|offset| start - offset))
            .collect();
        Some(CutOutline { points, bounds })
    }

    fn outlines(&self, points: &[Pos2], viewport: Rect, outlines: &mut Vec<CutOutline>) {
        match points {
            [point] => outlines.extend(self.outline(*point, *point, viewport)),
            points => outlines.extend(
                points
                    .windows(2)
                    .filter_map(|pair| self.outline(pair[0], pair[1], viewport)),
            ),
        }
    }
}

pub(super) fn screen_cutouts(
    points: &[Pos2],
    radius: f32,
    pixels_per_point: f32,
    viewport: Rect,
) -> Vec<CutOutline> {
    let mut outlines = Vec::new();
    if radius * pixels_per_point >= 0.25 {
        let points = simplify_screen_run(points.to_vec(), 0.125 / pixels_per_point);
        CapsuleKernel::new(radius, pixels_per_point).outlines(&points, viewport, &mut outlines);
    }
    outlines
}

fn mask_mesh(outlines: &[CutOutline]) -> Option<Shape> {
    if outlines.is_empty() {
        return None;
    }
    let mut mask = Mesh::default();
    for outline in outlines {
        let first = mask.vertices.len() as u32;
        for &point in &outline.points {
            mask.colored_vertex(point, Color32::WHITE);
        }
        for i in 1..outline.points.len() as u32 - 1 {
            mask.add_triangle(first, first + i, first + i + 1);
        }
    }
    Some(Shape::mesh(mask))
}

fn screen_cutout_mask(points: &[Pos2], radius: f32, pixels_per_point: f32) -> Option<Shape> {
    mask_mesh(&screen_cutouts(
        points,
        radius,
        pixels_per_point,
        Rect::EVERYTHING,
    ))
}

/// Keep finished mesh chunks for the gesture and rebuild only its short tail.
#[derive(Default)]
pub(crate) struct CutPreview {
    ranges: Vec<RangeInclusive<usize>>,
    finished: Vec<Shape>,
    tail: Option<Shape>,
    tail_start: usize,
    dirty: bool,
}

impl CutPreview {
    const CHUNK_SEGMENTS: usize = 32;

    pub(crate) fn record(
        &mut self,
        points: &[Pos2],
        start: usize,
        end: usize,
        radius: f32,
        pixels_per_point: f32,
    ) {
        let last = self
            .ranges
            .last()
            .map(|range| (*range.start(), *range.end()));
        match last {
            Some((_, previous_end)) if previous_end == end => return,
            Some((begin, previous_end)) if previous_end == start => {
                *self.ranges.last_mut().expect("passage en cours") = begin..=end;
            }
            _ => {
                if let Some((begin, previous_end)) = last {
                    if self.tail_start < previous_end || begin == previous_end {
                        self.finished.extend(screen_cutout_mask(
                            &points[self.tail_start..=previous_end],
                            radius,
                            pixels_per_point,
                        ));
                    }
                    self.tail = None;
                }
                self.ranges.push(start..=end);
                self.tail_start = start;
            }
        }
        if end - self.tail_start >= Self::CHUNK_SEGMENTS {
            self.finished.extend(screen_cutout_mask(
                &points[self.tail_start..=end],
                radius,
                pixels_per_point,
            ));
            self.tail = None;
            self.tail_start = end;
        }
        self.dirty = true;
    }

    pub(crate) fn refresh_tail(&mut self, points: &[Pos2], radius: f32, pixels_per_point: f32) {
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let last = self.ranges.last().expect("passage en cours");
        let end = *last.end();
        self.tail = if self.tail_start < end || last.start() == last.end() {
            screen_cutout_mask(&points[self.tail_start..=end], radius, pixels_per_point)
        } else {
            None
        };
    }

    pub(crate) fn into_ranges(self) -> Vec<RangeInclusive<usize>> {
        self.ranges
    }

    fn is_empty(&self) -> bool {
        self.finished.is_empty() && self.tail.is_none()
    }

    fn shapes(&self) -> impl Iterator<Item = &Shape> {
        self.finished.iter().chain(self.tail.iter())
    }
}

pub(super) fn paint_cutouts(
    painter: &Painter,
    saved: Option<&Shape>,
    additional: Option<&CutPreview>,
    fragment: Option<&Shape>,
    paint: impl FnOnce() -> ItemGeometry,
) -> ItemGeometry {
    if fragment.is_none() && saved.is_none() && additional.is_none_or(CutPreview::is_empty) {
        return paint();
    }
    let command = |callback: fn(&glow::Context)| {
        painter.add(Shape::Callback(PaintCallback {
            rect: painter.clip_rect(),
            callback: Arc::new(CallbackFn::new(move |_, painter| callback(painter.gl()))),
        }));
    };
    // The mask writes through the stencil-failure operation, with no color
    // fragments. The original egui meshes then draw only outside the stencil.
    command(|gl| unsafe {
        gl.enable(glow::STENCIL_TEST);
        gl.stencil_mask(0xff);
        gl.clear_stencil(0);
        gl.clear(glow::STENCIL_BUFFER_BIT);
        gl.stencil_func(glow::NEVER, 1, 0xff);
        gl.stencil_op(glow::REPLACE, glow::KEEP, glow::KEEP);
    });
    if let Some(mask) = fragment {
        command(|gl| unsafe {
            gl.stencil_mask(1);
            gl.stencil_op(glow::INVERT, glow::KEEP, glow::KEEP);
        });
        painter.add(mask.clone());
    }
    let cut = |gl: &glow::Context| unsafe {
        gl.stencil_func(glow::NEVER, 0, 0xff);
        gl.stencil_op(glow::ZERO, glow::KEEP, glow::KEEP);
    };
    if fragment.is_some() && (saved.is_some() || additional.is_some_and(|cut| !cut.is_empty())) {
        command(cut);
    }
    painter.extend(
        saved
            .into_iter()
            .chain(additional.into_iter().flat_map(CutPreview::shapes))
            .cloned(),
    );
    if fragment.is_some() {
        command(|gl| test_stencil(gl, 1));
    } else {
        command(|gl| test_stencil(gl, 0));
    }
    let geometry = paint();
    command(|gl| unsafe {
        gl.disable(glow::STENCIL_TEST);
        gl.stencil_mask(0xff);
    });
    geometry
}

fn test_stencil(gl: &glow::Context, value: i32) {
    unsafe {
        gl.stencil_mask(0);
        gl.stencil_func(glow::EQUAL, value, 0xff);
        gl.stencil_op(glow::KEEP, glow::KEEP, glow::KEEP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, LayerId, RawInput, Vec2, vec2};

    use crate::board::items::{ImageBlock, RasterImage};

    #[test]
    fn a_long_preview_keeps_completed_meshes_and_separate_passages() {
        let points: Vec<_> = (0..100).map(|i| Pos2::new(i as f32, 30.0)).collect();
        let mut preview = CutPreview::default();
        for end in 1..=35 {
            preview.record(&points, end - 1, end, 9.0, 1.0);
        }
        preview.refresh_tail(&points, 9.0, 1.0);
        let Shape::Mesh(first) = &preview.finished[0] else {
            panic!("maillage attendu")
        };
        let first = Arc::clone(first);
        for end in 71..=90 {
            preview.record(&points, end - 1, end, 9.0, 1.0);
        }
        preview.refresh_tail(&points, 9.0, 1.0);
        let Shape::Mesh(cached) = &preview.finished[0] else {
            panic!("maillage attendu")
        };
        assert!(Arc::ptr_eq(&first, cached));
        let bounds: Vec<_> = preview.shapes().map(Shape::visual_bounding_rect).collect();
        assert!(
            bounds
                .iter()
                .all(|rect| !rect.contains(Pos2::new(52.0, 30.0)))
        );
        assert_eq!(preview.into_ranges(), [0..=35, 70..=90]);
    }

    #[test]
    fn cutouts_follow_an_image_through_movement_rotation_scaling_and_reload() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.0));
        let mut item = Item::Image(ImageBlock::new(
            WorldPoint::ZERO,
            Default::default(),
            vec2(100.0, 60.0),
            RasterImage::from_rgba(1, 1, &[255; 4]).unwrap(),
        ))
        .with_group(Some(1))
        .add_cutouts(vec![ErasePath::new(
            &[WorldPoint::from_units(12.0, 0.0)],
            &WorldPoint::ZERO,
            &Coordinate::from_float(4.0),
        )]);
        let shift = WorldPoint::from_units(30.0, -10.0);
        item.move_from(&item.position(), &shift);
        item = item
            .transformed(&shift, std::f64::consts::FRAC_PI_2, 2.0)
            .unwrap();
        let saved = serde_json::to_string(&item).unwrap();
        let mut item: Item = serde_json::from_str(&saved).unwrap();
        assert!(item.is_valid());
        assert_eq!(item.group_id(), Some(1));
        assert!(matches!(item.content(), Item::Image(_)));

        let context = Context::default();
        let output = context.run(RawInput::default(), |ctx| {
            let painter = Painter::new(ctx.clone(), LayerId::background(), viewport);
            let geometry = item.paint(&painter, &Camera::default(), viewport, Palette::new(false));
            let center = viewport.center() + vec2(30.0, -10.0);
            assert!(!geometry.contains(center + vec2(0.0, 24.0)));
            assert!(geometry.contains(center + vec2(0.0, 35.0)));
            assert!(geometry.contains(center + vec2(24.0, 0.0)));
        });
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|shape| matches!(shape.shape, Shape::Callback(_)))
                .count(),
            3
        );
    }

    #[test]
    fn the_edge_of_a_cutout_stays_in_place_at_extreme_zoom() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.0));
        let mut camera = Camera {
            center: WorldPoint::from_units(5.0, 0.0),
            ..Camera::default()
        };
        for _ in 0..1200 {
            camera.zoom_at(2.0, viewport.center(), viewport);
        }
        let cut = ErasePath::new(
            &[WorldPoint::ZERO],
            &WorldPoint::ZERO,
            &Coordinate::from_float(5.0),
        );
        let visible = WorldBounds {
            min: camera.to_world(viewport.min, viewport),
            max: camera.to_world(viewport.max, viewport),
        };
        let mut outlines = Vec::new();
        cut.project(&camera, viewport, 1.0, &visible, &mut outlines);
        assert_eq!(outlines.len(), 1);
        assert!(outlines[0].contains(viewport.center() - Vec2::X * 5.0));
        assert!(!outlines[0].contains(viewport.center() + Vec2::X * 5.0));
    }
}
