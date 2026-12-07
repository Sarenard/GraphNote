use std::sync::Arc;

use egui::{Color32, FontId, Galley, Vec2, epaint::text::FontsView};
use latex_rust::{Color, Dim, MathFont, MathStyle, SvgOptions, layout, parse, render_svg};
use resvg::usvg;

use super::vector::{Outlines, VectorArt};

struct Formula {
    tree: usvg::Tree,
    size: Vec2,
    baseline: f32,
}

impl Formula {
    fn render(source: &str, font: &MathFont, ink: Color32, display: bool) -> Result<Self, String> {
        let options = SvgOptions {
            font_size_pt: Dim::from_i64(17),
            color: Color::rgb(ink.r(), ink.g(), ink.b()),
            display,
        };
        let style = if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        };
        let ast = parse(source).map_err(|error| error.to_string())?;
        let math = layout(&ast, font, style).map_err(|error| error.to_string())?;
        let svg = render_svg(&math, font, &options).map_err(|error| error.to_string())?;
        let tree = usvg::Tree::from_str(&svg, &usvg::Options::default())
            .map_err(|error| error.to_string())?;
        let size = Vec2::new(tree.size().width(), tree.size().height());
        let baseline = size.y
            * f32::from_bits((&math.height / &(&math.height + &math.depth)).to_ieee32_bits());
        Ok(Self {
            tree,
            size,
            baseline,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SourcePart<'a> {
    Text(&'a str),
    Math(&'a str, bool),
}

fn source_parts(source: &str) -> Result<Vec<SourcePart<'_>>, String> {
    let mut chars = source.char_indices().peekable();
    let mut escaped = false;
    let mut markers = Vec::new();
    while let Some((index, ch)) = chars.next() {
        if ch == '$' && !escaped {
            let display = chars.next_if(|&(_, ch)| ch == '$').is_some();
            markers.push((index, if display { 2 } else { 1 }));
        }
        escaped = ch == '\\' && !escaped;
    }
    if markers.is_empty() {
        return Ok(vec![SourcePart::Math(source.trim(), true)]);
    }

    let mut parts = Vec::new();
    let mut cursor = 0;
    let mut markers = markers.into_iter();
    while let Some((open, length)) = markers.next() {
        let close = markers
            .find_map(|(index, size)| (size == length).then_some(index))
            .ok_or("Il manque le délimiteur de fin de la formule.")?;
        if cursor < open {
            parts.push(SourcePart::Text(&source[cursor..open]));
        }
        let math = source[open + length..close].trim();
        if math.is_empty() {
            return Err("La formule est vide.".into());
        }
        parts.push(SourcePart::Math(math, length == 2));
        cursor = close + length;
    }
    if cursor < source.len() {
        parts.push(SourcePart::Text(&source[cursor..]));
    }
    Ok(parts)
}

enum Part {
    Text(String),
    Math(Box<Formula>, bool),
}

pub struct LatexNote(Vec<Part>);

impl LatexNote {
    pub fn render(source: &str, ink: Color32) -> Result<Self, String> {
        let font = MathFont::stix_two_math().map_err(|error| error.to_string())?;
        source_parts(source)?
            .into_iter()
            .map(|part| match part {
                SourcePart::Text(text) => Ok(Part::Text(text.replace(r"\$", "$"))),
                SourcePart::Math(source, display) => Formula::render(source, &font, ink, display)
                    .map(|formula| Part::Math(Box::new(formula), display)),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }

    pub fn layout(&self, fonts: &mut FontsView<'_>, font: FontId, wrap: f32) -> FormulaLayout<'_> {
        let sample = fonts.layout_no_wrap("M".into(), font.clone(), Color32::WHITE);
        let line_height = sample.size().y;
        let mut lines = vec![Line::default()];
        let mut after_display = false;
        for part in &self.0 {
            match part {
                Part::Math(formula, display) => {
                    let piece = Piece::Math(formula);
                    add_piece(&mut lines, piece, wrap, after_display || *display);
                    after_display = *display;
                }
                Part::Text(text) => {
                    for segment in text.split_inclusive(char::is_whitespace) {
                        let newline = segment.ends_with('\n');
                        let word = segment.trim_end_matches(['\n', '\r']);
                        if !word.is_empty() && (!after_display || !word.trim().is_empty()) {
                            let text =
                                fonts.layout_no_wrap(word.into(), font.clone(), Color32::WHITE);
                            add_piece(&mut lines, Piece::Text(text), wrap, after_display);
                            after_display = false;
                        }
                        if newline {
                            lines.push(Line::default());
                            after_display = false;
                        }
                    }
                }
            }
        }
        let size = Vec2::new(
            lines.iter().map(|line| line.width).fold(0.0, f32::max),
            lines.iter().map(|line| line.height(line_height)).sum(),
        );
        FormulaLayout {
            lines,
            size,
            line_height,
        }
    }
}

enum Piece<'a> {
    Text(Arc<Galley>),
    Math(&'a Formula),
}

impl Piece<'_> {
    fn size(&self) -> Vec2 {
        match self {
            Self::Text(text) => text.size(),
            Self::Math(formula) => formula.size,
        }
    }

    fn baseline(&self) -> f32 {
        match self {
            Self::Text(text) => text
                .rows
                .first()
                .and_then(|row| row.glyphs.first())
                .map_or(0.0, |glyph| glyph.pos.y),
            Self::Math(formula) => formula.baseline,
        }
    }
}

#[derive(Default)]
struct Line<'a> {
    pieces: Vec<Piece<'a>>,
    width: f32,
    ascent: f32,
    descent: f32,
}

impl Line<'_> {
    fn height(&self, minimum: f32) -> f32 {
        (self.ascent + self.descent).max(minimum)
    }
}

fn add_piece<'a>(lines: &mut Vec<Line<'a>>, piece: Piece<'a>, wrap: f32, new_line: bool) {
    let size = piece.size();
    let last = lines.last().expect("ligne initiale");
    if !last.pieces.is_empty() && (new_line || last.width + size.x > wrap) {
        lines.push(Line::default());
    }
    let line = lines.last_mut().expect("ligne de la formule");
    let baseline = piece.baseline();
    line.width += size.x;
    line.ascent = line.ascent.max(baseline);
    line.descent = line.descent.max(size.y - baseline);
    line.pieces.push(piece);
}

pub struct FormulaLayout<'a> {
    lines: Vec<Line<'a>>,
    pub size: Vec2,
    line_height: f32,
}

impl FormulaLayout<'_> {
    pub fn vectorize(
        self,
        align: f32,
        font_size: f32,
        ink: Color32,
        fonts: &mut Outlines<'_>,
    ) -> VectorArt {
        let mut art = VectorArt::default();
        let mut y = 0.0;
        for line in self.lines {
            let mut x = (self.size.x - line.width) * align;
            let height = line.height(self.line_height);
            let baseline = y + line.ascent + (height - line.ascent - line.descent) * 0.5;
            for piece in line.pieces {
                let size = piece.size();
                let origin = Vec2::new(x, baseline - piece.baseline());
                match piece {
                    Piece::Text(text) => art.add_text(&text, origin, font_size, ink, fonts),
                    Piece::Math(formula) => art.add_svg(&formula.tree, origin),
                }
                x += size.x;
            }
            y += height;
        }
        art
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_latex_preserves_text_equations_and_escaped_dollars() {
        assert_eq!(
            source_parts(r"Coucou $1+1=2$ et \$ prix. $$x+y$$").unwrap(),
            [
                SourcePart::Text("Coucou "),
                SourcePart::Math("1+1=2", false),
                SourcePart::Text(r" et \$ prix. "),
                SourcePart::Math("x+y", true),
            ]
        );
        assert_eq!(
            source_parts(r"\frac{1}{2}").unwrap(),
            [SourcePart::Math(r"\frac{1}{2}", true)]
        );
        assert!(source_parts("Coucou $x").is_err());
    }
}
