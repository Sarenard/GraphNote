use std::{path::PathBuf, sync::Arc};

use egui::{Color32, FontId, Galley, Painter, Rect, Stroke, StrokeKind, Vec2};
use serde::{Deserialize, Serialize};

use super::{
    camera::{Camera, Zoom, paint_galley},
    coordinates::{WorldBounds, WorldPoint},
};
use crate::{
    app::theme::{ACCENT, Palette},
    document::CanvasId,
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

#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct LinkBlock {
    pub position: WorldPoint,
    #[serde(default, skip_serializing_if = "Zoom::is_default")]
    pub scale: Zoom,
    pub label: String,
    pub target: CanvasTarget,
}

impl LinkBlock {
    pub fn size_upper_bound(&self) -> Vec2 {
        let target_length = self
            .target
            .file
            .as_deref()
            .and_then(|path| path.file_name())
            .map_or(16, |name| name.to_string_lossy().len());
        Vec2::new(
            266.0,
            32.0 + 68.0 * (self.label.len() + 1) as f32 + 48.0 * (target_length + 1) as f32,
        )
    }

    fn layout(
        &self,
        painter: &Painter,
        ink: Color32,
        muted: Color32,
    ) -> (Vec2, Arc<Galley>, Arc<Galley>) {
        let width = 266.0;
        let padding = 14.0;
        let text = painter.layout(
            self.label.clone(),
            FontId::proportional(17.0),
            ink,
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
            muted,
            width - 2.0 * padding,
        );
        let gap = 4.0;
        let height = text.size().y + gap + detail.size().y + 2.0 * padding;
        (Vec2::new(width, height), text, detail)
    }

    pub(crate) fn erasure_bounds(&self, painter: &Painter) -> WorldBounds {
        let (size, ..) = self.layout(painter, Color32::WHITE, Color32::WHITE);
        WorldBounds {
            min: self.position.clone(),
            max: self.position.offset(&self.scale.world_delta(size)),
        }
    }

    pub fn paint(
        &self,
        painter: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: Palette,
    ) -> Rect {
        let (size, text, detail) = self.layout(painter, palette.ink, palette.muted);
        let padding = 14.0;
        let gap = 4.0;
        let bounds = camera.card_bounds(&self.position, size, self.scale, viewport);
        if viewport.intersects(bounds)
            && bounds.size().max_elem() * painter.pixels_per_point() >= 1.0
        {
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
