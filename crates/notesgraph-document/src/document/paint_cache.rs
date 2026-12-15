use std::sync::Arc;

use egui::{Color32, Painter, Rect, Shape};

use crate::{
    app::theme::Palette,
    board::{
        camera::Camera,
        items::{Item, ItemGeometry},
    },
};

use super::PaintMode;

pub(super) type PaintedItems = Arc<Vec<(usize, ItemGeometry)>>;

#[derive(PartialEq)]
pub(super) struct PaintView<'a> {
    pub camera: &'a Camera,
    pub viewport: Rect,
    pub clip: Rect,
    pub pixels_per_point: f32,
    pub ink: Color32,
    pub mode: PaintMode,
    pub item_count: usize,
}

pub(super) enum PaintStep {
    Strokes(Shape),
    Item(usize),
}

pub(super) struct PaintCache {
    camera: Camera,
    viewport: Rect,
    clip: Rect,
    pixels_per_point: f32,
    ink: Color32,
    mode: PaintMode,
    item_count: usize,
    steps: Vec<PaintStep>,
    geometry: PaintedItems,
}

impl PaintCache {
    pub(super) fn new(view: PaintView<'_>, steps: Vec<PaintStep>, geometry: PaintedItems) -> Self {
        Self {
            camera: view.camera.clone(),
            viewport: view.viewport,
            clip: view.clip,
            pixels_per_point: view.pixels_per_point,
            ink: view.ink,
            mode: view.mode,
            item_count: view.item_count,
            steps,
            geometry,
        }
    }

    pub(super) fn matches(&self, view: &PaintView<'_>) -> bool {
        *view
            == PaintView {
                camera: &self.camera,
                viewport: self.viewport,
                clip: self.clip,
                pixels_per_point: self.pixels_per_point,
                ink: self.ink,
                mode: self.mode,
                item_count: self.item_count,
            }
    }

    pub(super) fn paint(
        &self,
        items: &mut [Item],
        painter: &Painter,
        palette: Palette,
    ) -> PaintedItems {
        for step in &self.steps {
            match step {
                PaintStep::Strokes(shape) => {
                    painter.add(shape.clone());
                }
                // Raster and vector previews can finish loading between passes.
                PaintStep::Item(index) => {
                    items[*index].paint(painter, &self.camera, self.viewport, palette);
                }
            }
        }
        Arc::clone(&self.geometry)
    }
}
