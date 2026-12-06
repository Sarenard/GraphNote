use eframe::egui::{
    self, Color32, CursorIcon, Frame, Key, Margin, PointerButton, Pos2, Rect, RichText, Sense,
    Stroke, Theme, Ui, Vec2,
};

use crate::canvas::Camera;

#[derive(Clone, Copy)]
pub struct Palette {
    pub canvas: Color32,
    pub chrome: Color32,
    pub border: Color32,
    pub dots: Color32,
    pub ink: Color32,
    pub muted: Color32,
}

impl Palette {
    fn new(dark: bool) -> Self {
        let rgb = Color32::from_rgb;
        if dark {
            Self {
                canvas: rgb(23, 25, 30),
                chrome: rgb(31, 34, 41),
                border: rgb(55, 62, 70),
                dots: rgb(63, 70, 79),
                ink: rgb(238, 241, 238),
                muted: rgb(165, 176, 182),
            }
        } else {
            Self {
                canvas: rgb(251, 250, 246),
                chrome: rgb(242, 241, 235),
                border: rgb(214, 218, 210),
                dots: rgb(201, 208, 198),
                ink: rgb(33, 43, 41),
                muted: rgb(93, 105, 99),
            }
        }
    }
}

pub struct NotesGraph {
    camera: Camera,
    dark: bool,
    pan: Option<(PointerButton, Pos2)>,
    viewport: Rect,
}

impl Default for NotesGraph {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            dark: true,
            pan: None,
            viewport: Rect::NOTHING,
        }
    }
}

impl eframe::App for NotesGraph {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let palette = Palette::new(self.dark);
        self.show_toolbar(ctx, palette);
        self.show_status(ctx, palette);
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ctx, |ui| self.show_canvas(ui, palette));
    }
}

impl NotesGraph {
    fn show_toolbar(&mut self, ctx: &egui::Context, palette: Palette) {
        egui::TopBottomPanel::top("toolbar")
            .frame(chrome(palette, Margin::symmetric(16, 10)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("NotesGraph")
                            .size(21.0)
                            .strong()
                            .color(palette.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if self.dark {
                            "Mode clair"
                        } else {
                            "Mode sombre"
                        };
                        if ui.button(label).clicked() {
                            self.dark = !self.dark;
                            ctx.set_theme(if self.dark { Theme::Dark } else { Theme::Light });
                        }
                    });
                });
            });
    }

    fn show_status(&mut self, ctx: &egui::Context, palette: Palette) {
        egui::TopBottomPanel::bottom("status")
            .frame(chrome(palette, Margin::symmetric(16, 6)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Espace + glisser pour naviguer  ·  Molette pour zoomer")
                            .color(palette.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("Origine")
                            .on_hover_text("Recentrer le tableau et rétablir le zoom")
                            .clicked()
                        {
                            self.camera = Camera::default();
                        }
                        if ui.button("+").on_hover_text("Zoom avant").clicked() {
                            self.zoom_at_center(1.25);
                        }
                        ui.label(
                            RichText::new(format!("{:.0} %", self.camera.zoom * 100.0))
                                .monospace()
                                .color(palette.ink),
                        );
                        if ui.button("−").on_hover_text("Zoom arrière").clicked() {
                            self.zoom_at_center(0.8);
                        }
                    });
                });
            });
    }

    fn zoom_at_center(&mut self, factor: f32) {
        if self.viewport.is_positive() {
            self.camera
                .zoom_at(factor, self.viewport.center(), self.viewport);
        }
    }

    fn show_canvas(&mut self, ui: &mut Ui, palette: Palette) {
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        self.viewport = response.rect;
        self.handle_navigation(ui, &response);
        self.camera
            .paint_grid(&painter, self.viewport, palette.canvas, palette.dots);
    }

    fn handle_navigation(&mut self, ui: &Ui, response: &egui::Response) {
        let space =
            !ui.ctx().wants_keyboard_input() && ui.input(|input| input.key_down(Key::Space));

        ui.input(|input| {
            let pointer = &input.pointer;
            if let Some((button, previous)) = self.pan {
                if let Some(position) = pointer.interact_pos() {
                    self.camera.pan(position - previous);
                    self.pan = Some((button, position));
                }
                if !pointer.button_down(button) || !input.focused {
                    self.pan = None;
                }
            } else if response.contains_pointer()
                && let Some(position) = pointer.interact_pos()
                && let Some(button) = [
                    PointerButton::Middle,
                    PointerButton::Secondary,
                    PointerButton::Primary,
                ]
                .into_iter()
                .find(|&button| {
                    pointer.button_pressed(button) && (button != PointerButton::Primary || space)
                })
            {
                self.pan = Some((button, position));
            }

            if self.pan.is_none()
                && response.hovered()
                && let Some(position) = pointer.hover_pos()
            {
                let zoom = input.zoom_delta();
                let factor = if zoom != 1.0 {
                    zoom
                } else {
                    (input.raw_scroll_delta.y * 0.002).exp()
                };
                if factor != 1.0 {
                    self.camera.zoom_at(factor, position, response.rect);
                }
            }
        });

        if self.pan.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if space {
            response.clone().on_hover_cursor(CursorIcon::Grab);
        }
    }
}

fn chrome(palette: Palette, margin: Margin) -> Frame {
    Frame::NONE
        .fill(palette.chrome)
        .stroke(Stroke::new(1.0, palette.border))
        .inner_margin(margin)
}
