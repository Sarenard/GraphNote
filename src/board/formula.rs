use std::sync::{Arc, OnceLock};

use egui::{Color32, FontId, Galley, Vec2, epaint::text::FontsView};
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::{color::Color, math_style::MathStyle};
use resvg::usvg;

use super::vector::{Outlines, VectorArt};

struct Formula {
    tree: usvg::Tree,
    size: Vec2,
    baseline: f32,
    legacy: bool,
}

const FONT_SIZE: f64 = 17.0;
pub(crate) const MAX_SOURCE_CHARS: usize = 4096;

impl Formula {
    fn render(source: &str, ink: Color32, display: bool) -> Result<Self, String> {
        let ast = match ratex_parser::parse(source) {
            Ok(ast) => ast,
            Err(error)
                if matches!(
                    error.message.strip_prefix("Undefined control sequence: "),
                    Some(r"\definecolor" | r"\cancelto" | r"\intertext" | r"\label" | r"\ref")
                ) =>
            {
                return Self::render_legacy(source, ink, display).map_err(|_| error.to_string());
            }
            Err(error) => return Err(error.to_string()),
        };
        let math = layout(
            &ast,
            &LayoutOptions {
                style: if display {
                    MathStyle::Display
                } else {
                    MathStyle::Text
                },
                color: Color::rgb(
                    f32::from(ink.r()) / 255.0,
                    f32::from(ink.g()) / 255.0,
                    f32::from(ink.b()) / 255.0,
                ),
                ..LayoutOptions::default()
            },
        );
        validate_layout(&math)?;
        let list = to_display_list(&math);
        let options = SvgOptions {
            font_size: FONT_SIZE,
            padding: 0.25,
            embed_glyphs: true,
            ..SvgOptions::default()
        };
        let svg = render_to_svg_with_color_syntax(&list, &options, SvgColorSyntax::Rgb);
        Self::from_svg(&svg, (list.height * FONT_SIZE + options.padding) as f32)
    }

    fn from_svg(svg: &str, baseline: f32) -> Result<Self, String> {
        // The renderers write a point-sized viewport. Keep it in the same units
        // as the calculated baseline and the note's logical font size.
        let options = usvg::Options {
            dpi: 72.0,
            ..Default::default()
        };
        let tree = usvg::Tree::from_str(svg, &options).map_err(|error| error.to_string())?;
        let size = Vec2::new(tree.size().width(), tree.size().height());
        Ok(Self {
            tree,
            size,
            baseline,
            legacy: false,
        })
    }

    fn render_legacy(source: &str, ink: Color32, display: bool) -> Result<Self, String> {
        use latex_rust::{Color, Dim, MathFont, MathStyle, SvgOptions, layout, parse, render_svg};

        let options = SvgOptions {
            font_size_pt: Dim::from_i64(FONT_SIZE as i64),
            color: Color::rgb(ink.r(), ink.g(), ink.b()),
            display,
        };
        let style = if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        };
        let ast = parse(source).map_err(|error| error.to_string())?;
        let font = MathFont::stix_two_math().map_err(|error| error.to_string())?;
        let math = layout(&ast, &font, style).map_err(|error| error.to_string())?;
        let svg = render_svg(&math, &font, &options).map_err(|error| error.to_string())?;
        let mut formula = Self::from_svg(&svg, 0.0)?;
        formula.baseline = formula.size.y
            * f32::from_bits((&math.height / &(&math.height + &math.depth)).to_ieee32_bits());
        formula.legacy = true;
        Ok(formula)
    }

    fn digit_height(&self) -> Option<f32> {
        static RATEX_DIGIT: OnceLock<Option<f32>> = OnceLock::new();
        static LEGACY_DIGIT: OnceLock<Option<f32>> = OnceLock::new();
        let reference = if self.legacy {
            &LEGACY_DIGIT
        } else {
            &RATEX_DIGIT
        };
        *reference.get_or_init(|| {
            let digit = if self.legacy {
                Self::render_legacy("0", Color32::WHITE, false)
            } else {
                Self::render("0", Color32::WHITE, false)
            }
            .ok()?;
            let height = digit.tree.root().abs_bounding_box().height();
            (height > 0.0).then_some(height)
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SourcePart<'a> {
    Text(&'a str),
    Math(&'a str, bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delimiter<'a> {
    Dollar,
    DoubleDollar,
    InlineOpen,
    InlineClose,
    DisplayOpen,
    DisplayClose,
    Environment(&'a str),
}

#[derive(Clone, Copy)]
struct Marker<'a> {
    start: usize,
    end: usize,
    kind: Delimiter<'a>,
}

fn markers(source: &str) -> impl Iterator<Item = Marker<'_>> {
    let mut chars = source.char_indices().peekable();
    std::iter::from_fn(move || {
        while let Some((start, ch)) = chars.next() {
            let (end, kind) = match ch {
                '$' if chars.next_if(|&(_, ch)| ch == '$').is_some() => {
                    (start + 2, Delimiter::DoubleDollar)
                }
                '$' => (start + 1, Delimiter::Dollar),
                '\\' => {
                    let Some((_, next)) = chars.next() else { break };
                    let kind = match next {
                        '(' => Delimiter::InlineOpen,
                        ')' => Delimiter::InlineClose,
                        '[' => Delimiter::DisplayOpen,
                        ']' => Delimiter::DisplayClose,
                        'b' => {
                            let Some((name, _)) = source[start..]
                                .strip_prefix(r"\begin{")
                                .and_then(|tail| tail.split_once('}'))
                            else {
                                continue;
                            };
                            if !matches!(
                                name,
                                "equation"
                                    | "equation*"
                                    | "align"
                                    | "align*"
                                    | "alignat"
                                    | "alignat*"
                                    | "gather"
                                    | "gather*"
                            ) {
                                continue;
                            }
                            let end = start + r"\begin{".len() + name.len() + 1;
                            while chars.next_if(|&(index, _)| index < end).is_some() {}
                            return Some(Marker {
                                start,
                                end,
                                kind: Delimiter::Environment(name),
                            });
                        }
                        _ => continue,
                    };
                    (start + 2, kind)
                }
                _ => continue,
            };
            return Some(Marker { start, end, kind });
        }
        None
    })
}

pub(crate) fn has_latex_syntax(source: &str) -> bool {
    markers(source).next().is_some()
        || source
            .as_bytes()
            .windows(2)
            .any(|pair| pair[0] == b'\\' && pair[1].is_ascii_alphabetic())
        || source
            .split_whitespace()
            .next()
            .is_some_and(|word| word.contains(['^', '_', '=']) && !word.contains(['/', '.']))
}

fn source_parts(source: &str) -> Result<Vec<SourcePart<'_>>, String> {
    let missing_close = "Il manque le délimiteur de fin de la formule.";
    let mut marks = markers(source).peekable();
    let mut parts = Vec::new();
    let mut cursor = 0;
    while let Some(open) = marks.next() {
        if cursor < open.start {
            parts.push(SourcePart::Text(&source[cursor..open.start]));
        }
        let (start, end, display) = match open.kind {
            Delimiter::Environment(name) => {
                let closer = format!(r"\end{{{name}}}");
                let tail = source[open.end..].find(&closer).ok_or(missing_close)?;
                cursor = open.end + tail + closer.len();
                while marks.next_if(|mark| mark.start < cursor).is_some() {}
                (open.start, cursor, true)
            }
            kind => {
                let expected = match kind {
                    Delimiter::InlineOpen => Delimiter::InlineClose,
                    Delimiter::DisplayOpen => Delimiter::DisplayClose,
                    Delimiter::Dollar | Delimiter::DoubleDollar => kind,
                    _ => return Err("Il manque le délimiteur de début de la formule.".into()),
                };
                let close = marks
                    .find(|mark| mark.kind == expected)
                    .ok_or(missing_close)?;
                cursor = close.end;
                (
                    open.end,
                    close.start,
                    matches!(kind, Delimiter::DoubleDollar | Delimiter::DisplayOpen),
                )
            }
        };
        let math = source[start..end].trim();
        if math.is_empty() {
            return Err("La formule est vide.".into());
        }
        parts.push(SourcePart::Math(math, display));
    }
    if parts.is_empty() {
        return Ok(vec![SourcePart::Math(source.trim(), true)]);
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
        if source.chars().count() > MAX_SOURCE_CHARS {
            return Err("Une note LaTeX peut contenir jusqu’à 4 096 caractères.".into());
        }
        source_parts(source)?
            .into_iter()
            .map(|part| match part {
                SourcePart::Text(text) => Ok(Part::Text(text.replace(r"\$", "$"))),
                SourcePart::Math(source, display) => Formula::render(source, ink, display)
                    .map(|formula| Part::Math(Box::new(formula), display)),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Self)
    }

    pub fn layout(
        &self,
        fonts: &mut FontsView<'_>,
        outlines: &mut Outlines<'_>,
        font: FontId,
        wrap: f32,
    ) -> FormulaLayout<'_> {
        let sample = fonts.layout_no_wrap("M".into(), font.clone(), Color32::WHITE);
        let line_height = sample.size().y;
        let digit_height = outlines.glyph_height('0', font.size);
        let mut lines = vec![Line::default()];
        let mut after_display = false;
        for part in &self.0 {
            match part {
                Part::Math(formula, display) => {
                    // Measure a reference digit to preserve the proportions
                    // of fractions, roots and scripts.
                    let scale = if *display {
                        1.0
                    } else {
                        digit_height
                            .zip(formula.digit_height())
                            .map_or(1.0, |(text, math)| text / math)
                    };
                    let piece = Piece::Math(formula, scale);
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
    Math(&'a Formula, f32),
}

impl Piece<'_> {
    fn size(&self) -> Vec2 {
        match self {
            Self::Text(text) => text.size(),
            Self::Math(formula, scale) => formula.size * *scale,
        }
    }

    fn baseline(&self) -> f32 {
        match self {
            Self::Text(text) => text
                .rows
                .first()
                .and_then(|row| row.glyphs.first())
                .map_or(0.0, |glyph| glyph.pos.y),
            Self::Math(formula, scale) => formula.baseline * scale,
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
                    Piece::Math(formula, scale) => art.add_svg(&formula.tree, origin, scale),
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
    use crate::board::vector::with_fonts;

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

    #[test]
    fn overleaf_delimiters_and_aligned_equations_keep_their_math_style() {
        let aligned = r"\begin{align*} a &= \sqrt{x} \\ b &= \frac{1}{2} \end{align*}";
        let source = format!(r"Soit \(\sqrt{{x}}\), puis \[\sqrt[3]{{y}}\]. {aligned}");
        assert_eq!(
            source_parts(&source).unwrap(),
            [
                SourcePart::Text("Soit "),
                SourcePart::Math(r"\sqrt{x}", false),
                SourcePart::Text(", puis "),
                SourcePart::Math(r"\sqrt[3]{y}", true),
                SourcePart::Text(". "),
                SourcePart::Math(aligned, true),
            ]
        );
        assert!(LatexNote::render(&source, Color32::WHITE).is_ok());
        assert!(source_parts(r"avant \(x\]").is_err());
        assert!(LatexNote::render(r"\cancelto{0}{x}", Color32::WHITE).is_ok());
    }

    #[test]
    fn inline_digits_match_prose_and_keep_the_same_baseline() {
        let note = LatexNote::render("0 $0$", Color32::WHITE).unwrap();
        with_fonts(|fonts, outlines| {
            let font = FontId::proportional(FONT_SIZE as f32);
            let layout = note.layout(fonts, outlines, font.clone(), f32::INFINITY);
            let [line] = layout.lines.as_slice() else {
                panic!("Le texte et la formule doivent tenir sur une ligne");
            };
            let [Piece::Text(prose), Piece::Math(formula, scale)] = line.pieces.as_slice() else {
                panic!("La ligne doit contenir du texte puis une formule");
            };
            let reference = outlines.glyph_height('0', font.size).unwrap();
            let math_ink_height = formula.tree.root().abs_bounding_box().height() * scale;
            assert!((math_ink_height - reference).abs() < 0.05);
            let mut prose_art = VectorArt::default();
            prose_art.add_text(prose, Vec2::ZERO, font.size, Color32::WHITE, outlines);
            let math_bounds = formula.tree.root().abs_bounding_box();
            let baseline = formula.baseline;
            let art = layout.vectorize(0.0, font.size, Color32::WHITE, outlines);
            assert!(
                (art.bounds().height() - prose_art.bounds().height()).abs() < 0.3,
                "art={:?} prose={:?} math={math_bounds:?} baseline={baseline}",
                art.bounds(),
                prose_art.bounds(),
            );
        });
    }

    #[test]
    fn inline_roots_can_expand_the_line_and_display_math_gets_its_own_line() {
        let note = LatexNote::render(
            r"Racine \(\sqrt{\frac{x}{y}}\)\[\sqrt{\frac{x}{y}}\]",
            Color32::WHITE,
        )
        .unwrap();
        with_fonts(|fonts, outlines| {
            let font = FontId::proportional(FONT_SIZE as f32);
            let layout = note.layout(fonts, outlines, font, f32::INFINITY);
            let [inline, display] = layout.lines.as_slice() else {
                panic!("La formule hors texte doit occuper sa propre ligne");
            };
            let [Piece::Text(_), inline_math @ Piece::Math(_, _)] = inline.pieces.as_slice() else {
                panic!("Il manque la racine dans le texte");
            };
            let [Piece::Math(_, scale)] = display.pieces.as_slice() else {
                panic!("Il manque la racine hors texte");
            };
            assert!(inline_math.size().y > layout.line_height);
            assert_eq!(*scale, 1.0);
        });
    }

    #[test]
    fn radical_bar_joins_the_surd_and_covers_a_stacked_radicand() {
        fn path_bounds(group: &usvg::Group, paths: &mut Vec<usvg::NonZeroRect>) {
            for node in group.children() {
                match node {
                    usvg::Node::Path(path) => {
                        if let Some(bounds) = path.abs_stroke_bounding_box().to_non_zero_rect() {
                            paths.push(bounds);
                        }
                    }
                    usvg::Node::Group(child) => path_bounds(child, paths),
                    _ => {}
                }
            }
        }
        for (source, display) in [
            (r"\sqrt{x+1}", false),
            (r"\sqrt[3]{\frac{x^2+1}{y^2}}", true),
            (r"\sqrt{1+\sqrt{\frac{a}{b}}}", true),
        ] {
            let formula = Formula::render(source, Color32::WHITE, display).unwrap();
            let mut paths = Vec::new();
            path_bounds(formula.tree.root(), &mut paths);
            let bar = paths
                .iter()
                .filter(|bounds| bounds.width() > bounds.height() * 5.0)
                .min_by(|a, b| a.top().total_cmp(&b.top()))
                .unwrap_or_else(|| panic!("{source} : {paths:?}"));
            let surd = paths
                .iter()
                .filter(|bounds| bounds.right() <= bar.left() + 1.0)
                .max_by(|a, b| a.height().total_cmp(&b.height()))
                .unwrap();
            assert!(
                surd.right() >= bar.left() - 0.1,
                "{source} : {surd:?} {bar:?}"
            );
            assert!(
                surd.top() <= bar.bottom() && surd.bottom() > bar.bottom(),
                "{source}"
            );
            let radicand_bottom = paths
                .iter()
                .filter(|bounds| bounds.left() >= bar.left() - 0.1)
                .map(|bounds| bounds.bottom())
                .fold(bar.bottom(), f32::max);
            assert!(surd.bottom() >= radicand_bottom - 0.1, "{source}");
            assert!(bar.right() <= formula.size.x + 0.01 && formula.baseline > bar.bottom());
        }
    }
}
