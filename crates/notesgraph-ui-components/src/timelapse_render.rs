use std::{io, sync::Arc};

use eframe::{
    egui::{ColorImage, Context, LayerId, Pos2, RawInput, Rect, Vec2, emath::RectTransform},
    egui_glow,
    glow::{self, HasContext},
};

use crate::{
    board::{
        camera::{Background, Camera},
        capture,
    },
    document::{Board, PaintMode},
};

use super::{
    canvas_background::paint_canvas_background, theme::Palette, timelapse_crop::UNIT_RECT,
};

pub struct View {
    camera: Camera,
    background: Background,
    locked_dot_level: Option<i32>,
    palette: Palette,
    pub size: [u32; 2],
}

impl View {
    pub fn new(board: &Board, palette: Palette, viewport: Rect) -> Self {
        let (camera, size) = frame(&board.camera, viewport, viewport);
        Self {
            camera,
            background: board.background,
            locked_dot_level: board.locked_dot_level,
            palette,
            size,
        }
    }

    pub fn cropped(&self, normalized: Rect) -> Self {
        let viewport = self.rect();
        let area = RectTransform::from_to(UNIT_RECT, viewport).transform_rect(normalized);
        let (camera, size) = frame(&self.camera, area, viewport);
        Self {
            camera,
            size,
            ..*self
        }
    }

    fn rect(&self) -> Rect {
        Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(self.size[0] as f32, self.size[1] as f32),
        )
    }
}

fn frame(camera: &Camera, area: Rect, viewport: Rect) -> (Camera, [u32; 2]) {
    let fit = (Vec2::new(1280.0, 720.0) / area.size()).min_elem();
    let dimensions = area.size() * fit;
    let size = [dimensions.x, dimensions.y].map(|side| (side as u32 & !1).max(2));
    let mut camera = camera.clone();
    camera.center = camera.to_world(area.center(), viewport);
    camera.zoom_at(fit, area.center(), area);
    (camera, size)
}

pub struct Renderer {
    ctx: Context,
    painter: egui_glow::Painter,
    target: Target,
}

impl Renderer {
    pub fn new(gl: &Arc<glow::Context>, size: [u32; 2]) -> io::Result<Self> {
        let target = Target::new(gl, size)?;
        let painter =
            egui_glow::Painter::new(Arc::clone(gl), "", None, false).map_err(io::Error::other)?;
        Ok(Self {
            ctx: Context::default(),
            painter,
            target,
        })
    }

    pub fn render(
        &mut self,
        view: &View,
        mut board: Option<&mut Board>,
    ) -> io::Result<Option<Vec<u8>>> {
        let _timing = notesgraph_profiling::time_scope!("render timelapse frame");
        if self.target.size != view.size {
            self.target = Target::new(self.painter.gl(), view.size)?;
        }
        let viewport = view.rect();
        capture::begin(&self.ctx);
        let output = self.ctx.run(
            RawInput {
                screen_rect: Some(viewport),
                max_texture_side: Some(self.painter.max_texture_side()),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx
                    .layer_painter(LayerId::background())
                    .with_clip_rect(viewport);
                let palette = paint_canvas_background(
                    &painter,
                    &view.camera,
                    viewport,
                    view.background,
                    view.locked_dot_level,
                    view.palette,
                );
                if let Some(board) = &mut board {
                    board.paint_items(
                        &painter,
                        &view.camera,
                        viewport,
                        palette,
                        PaintMode::Display,
                        None,
                    );
                }
            },
        );
        let gl = self.painter.gl().clone();
        if capture::pending(&self.ctx) {
            for (id, delta) in &output.textures_delta.set {
                self.painter.set_texture(*id, delta);
            }
            for id in &output.textures_delta.free {
                self.painter.free_texture(*id);
            }
            return Ok(None);
        }
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        // All rendering takes place in eframe's current OpenGL context.
        // Restore its read and draw targets before it paints the main window.
        unsafe {
            let draw = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(glow::FRAMEBUFFER, self.target.framebuffer);
            self.painter.clear(view.size, [0.0, 0.0, 0.0, 1.0]);
            self.painter.paint_and_update_textures(
                view.size,
                output.pixels_per_point,
                &primitives,
                &output.textures_delta,
            );
            let [width, height] = view.size;
            let mut pixels = vec![0; width as usize * height as usize * 4];
            gl.read_pixels(
                0,
                0,
                width as i32,
                height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, draw);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, read);
            Ok(Some(pixels))
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        self.painter.destroy();
    }
}

struct Target {
    gl: Arc<glow::Context>,
    size: [u32; 2],
    framebuffer: Option<glow::Framebuffer>,
    color: Option<glow::Renderbuffer>,
    stencil: Option<glow::Renderbuffer>,
}

impl Target {
    fn new(gl: &Arc<glow::Context>, [width, height]: [u32; 2]) -> io::Result<Self> {
        let mut target = Self {
            gl: Arc::clone(gl),
            size: [width, height],
            framebuffer: None,
            color: None,
            stencil: None,
        };
        unsafe {
            target.framebuffer = Some(gl.create_framebuffer().map_err(io::Error::other)?);
            target.color = Some(gl.create_renderbuffer().map_err(io::Error::other)?);
            target.stencil = Some(gl.create_renderbuffer().map_err(io::Error::other)?);
            let draw = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            let buffer = gl.get_parameter_renderbuffer(glow::RENDERBUFFER_BINDING);
            gl.bind_framebuffer(glow::FRAMEBUFFER, target.framebuffer);
            for (format, attachment, renderbuffer) in [
                (glow::RGBA8, glow::COLOR_ATTACHMENT0, target.color),
                (
                    glow::DEPTH24_STENCIL8,
                    glow::DEPTH_STENCIL_ATTACHMENT,
                    target.stencil,
                ),
            ] {
                gl.bind_renderbuffer(glow::RENDERBUFFER, renderbuffer);
                gl.renderbuffer_storage(glow::RENDERBUFFER, format, width as i32, height as i32);
                gl.framebuffer_renderbuffer(
                    glow::FRAMEBUFFER,
                    attachment,
                    glow::RENDERBUFFER,
                    renderbuffer,
                );
            }
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_renderbuffer(glow::RENDERBUFFER, buffer);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, draw);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, read);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(io::Error::other(
                    "Impossible de créer la surface de rendu vidéo.",
                ));
            }
        }
        Ok(target)
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        unsafe {
            if let Some(stencil) = self.stencil {
                self.gl.delete_renderbuffer(stencil);
            }
            if let Some(color) = self.color {
                self.gl.delete_renderbuffer(color);
            }
            if let Some(framebuffer) = self.framebuffer {
                self.gl.delete_framebuffer(framebuffer);
            }
        }
    }
}

pub fn preview_image(mut pixels: Vec<u8>, [width, height]: [u32; 2]) -> ColorImage {
    let stride = width as usize * 4;
    for row in 0..height as usize / 2 {
        let top = row * stride;
        let bottom = (height as usize - row - 1) * stride;
        let (first, second) = pixels.split_at_mut(bottom);
        first[top..top + stride].swap_with_slice(&mut second[..stride]);
    }
    ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn crop_centers_and_scales_the_output_on_the_selected_world_area() {
        let board = Board::default();
        let viewport = Rect::from_min_size(pos2(24.0, 60.0), Vec2::new(1280.0, 720.0));
        let view = View::new(&board, Palette::new(true), viewport);
        let cropped = view.cropped(Rect::from_min_max(pos2(0.5, 0.25), pos2(0.75, 0.75)));
        assert_eq!(cropped.size, [640, 720]);
        let selected = view.camera.to_world(pos2(800.0, 360.0), view.rect());
        assert_eq!(cropped.camera.center, selected);
        assert_eq!(
            cropped.camera.zoom.units_on_screen(view.camera.zoom, 1.0),
            2.0
        );
    }
}
