use eframe::egui::{Color32, Frame, Margin, Stroke};

pub const ACCENT: Color32 = Color32::from_rgb(79, 156, 133);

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
    pub(super) fn new(dark: bool) -> Self {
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

pub(super) fn chrome(palette: Palette, margin: Margin) -> Frame {
    Frame::NONE
        .fill(palette.chrome)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .inner_margin(margin)
}
