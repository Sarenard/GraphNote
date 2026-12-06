use eframe::egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions, Vec2};
use latex_rust::{Color, Dim, MathFont, SvgOptions, latex_to_svg};
use resvg::{tiny_skia, usvg};

pub struct Formula {
    pub texture: TextureHandle,
    pub size: Vec2,
}

impl Formula {
    pub fn render(ctx: &Context, source: &str, ink: Color32) -> Result<Self, String> {
        let font = MathFont::stix_two_math().map_err(|error| error.to_string())?;
        let options = SvgOptions {
            font_size_pt: Dim::from_i64(17),
            color: Color::rgb(ink.r(), ink.g(), ink.b()),
            display: true,
        };
        let svg = latex_to_svg(source, &font, &options).map_err(|error| error.to_string())?;
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default())
            .map_err(|error| error.to_string())?;
        let size = Vec2::new(tree.size().width(), tree.size().height());
        let max_side = size.x.max(size.y);
        if max_side > 4096.0 {
            return Err("La formule est trop grande.".into());
        }

        let scale = (4096.0 / max_side).min(3.0);
        let width = (size.x * scale).ceil() as u32;
        let height = (size.y * scale).ceil() as u32;
        let mut pixels = tiny_skia::Pixmap::new(width, height)
            .ok_or("Impossible de préparer l’image de la formule.")?;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        let image =
            ColorImage::from_rgba_premultiplied([width as usize, height as usize], pixels.data());
        Ok(Self {
            texture: ctx.load_texture("formule LaTeX", image, TextureOptions::LINEAR),
            size: Vec2::new(width as f32, height as f32) / scale,
        })
    }
}
