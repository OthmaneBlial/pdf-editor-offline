//! Positioned page text for selection, search highlighting and markup.
//!
//! The same interpreter that paints a page reports every glyph it would draw, so
//! positions agree with the preview for each supported font. Coordinates are
//! unrotated PDF user-space points, the space used by annotations.

use crate::{MAX_INPUT_BYTES, RenderError};
use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::kurbo::{Affine, BezPath, Point, Rect};
use std::panic::AssertUnwindSafe;

/// Glyphs retained for one page. Longer pages are cut and marked as truncated.
pub const MAX_LAYOUT_GLYPHS: usize = 60_000;
/// UTF-8 bytes kept for a single glyph; ligatures normally need two to four.
const MAX_GLYPH_BYTES: usize = 32;
const ASCENT: f64 = 800.0;
const DESCENT: f64 = -200.0;
const UNITS: f64 = 1000.0;
/// A gap this wide between two letters, in letter heights, is a space.
const WORD_GAP: f64 = 0.12;

/// One visible or invisible glyph, or a space inferred from a gap.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutGlyph {
    pub text: String,
    /// Bottom-left, bottom-right, top-right and top-left along the text direction.
    pub quad: [[f32; 2]; 4],
    /// Zero-based visual line; increases in content order.
    pub line: u32,
}

/// Text of one page in content order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PageLayout {
    pub glyphs: Vec<LayoutGlyph>,
    pub truncated: bool,
}

impl PageLayout {
    /// Plain text with one newline between detected lines.
    pub fn text(&self) -> String {
        let mut output = String::new();
        let mut line = None;
        for glyph in &self.glyphs {
            if line.is_some_and(|line| line != glyph.line) {
                output.push('\n');
            }
            line = Some(glyph.line);
            output.push_str(&glyph.text);
        }
        output
    }
}

/// Extract positioned text from a zero-based page of an unencrypted PDF.
///
/// Limits match [`crate::render_page`]: ordinary dependency panics become errors,
/// while hostile files still need an isolated worker with resource limits.
pub fn page_layout(bytes: &[u8], page_index: usize) -> Result<PageLayout, RenderError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(RenderError::InputTooLarge);
    }
    std::panic::catch_unwind(|| layout_inner(&open(bytes)?, page_index))
        .map_err(|_| RenderError::RendererFailed)?
}

/// Plain text of several zero-based pages, opening the document once. A page that cannot be
/// read gives an error of its own.
pub fn page_texts(
    bytes: &[u8],
    pages: &[usize],
) -> Result<Vec<Result<String, RenderError>>, RenderError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(RenderError::InputTooLarge);
    }
    let failed = |_| RenderError::RendererFailed;
    let pdf = std::panic::catch_unwind(|| open(bytes)).map_err(failed)??;
    let read = |page: &usize| {
        let layout = AssertUnwindSafe(|| layout_inner(&pdf, *page));
        let layout = std::panic::catch_unwind(layout).map_err(failed)??;
        if layout.truncated {
            return Err(RenderError::TooManyLetters);
        }
        Ok(layout.text())
    };
    Ok(pages.iter().map(read).collect())
}

fn open(bytes: &[u8]) -> Result<Pdf, RenderError> {
    Pdf::new(bytes.to_vec()).map_err(|error| match error {
        LoadPdfError::Invalid => RenderError::InvalidPdf,
        LoadPdfError::Decryption(_) => RenderError::PasswordRequired,
    })
}

fn layout_inner(pdf: &Pdf, page_index: usize) -> Result<PageLayout, RenderError> {
    let page = pdf
        .pages()
        .get(page_index)
        .ok_or(RenderError::PageOutOfRange {
            requested: page_index,
            page_count: pdf.pages().len(),
        })?;
    let cache = InterpreterCache::new();
    let mut context = Context::new(
        Affine::IDENTITY,
        Rect::new(-1.0e6, -1.0e6, 1.0e6, 1.0e6),
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut collector = Collector::default();
    interpret_page(page, &mut context, &mut collector);
    Ok(assemble(collector))
}

#[derive(Clone)]
struct Placed {
    text: String,
    quad: [Point; 4],
}

impl Placed {
    fn direction(&self) -> hayro::kurbo::Vec2 {
        self.quad[1] - self.quad[0]
    }
    fn height(&self) -> f64 {
        (self.quad[3] - self.quad[0]).hypot()
    }
}

#[derive(Default)]
struct Collector {
    glyphs: Vec<Placed>,
    previous_run: Option<(usize, usize)>,
    truncated: bool,
}

impl Collector {
    fn run(&mut self, run: &GlyphRun<'_, '_>, transform: Affine) {
        let start = self.glyphs.len();
        for glyph in run.glyphs() {
            if self.glyphs.len() >= MAX_LAYOUT_GLYPHS {
                self.truncated = true;
                break;
            }
            let Some(unicode) = glyph.as_unicode() else {
                continue;
            };
            let text: String = match unicode {
                hayro::hayro_interpret::hayro_cmap::BfString::Char(value) => value.into(),
                hayro::hayro_interpret::hayro_cmap::BfString::String(value) => value,
            }
            .chars()
            .fold(String::new(), |mut text, value| {
                match value {
                    // Joined letters are searched and copied as single ones.
                    '\u{fb00}' => text.push_str("ff"),
                    '\u{fb01}' => text.push_str("fi"),
                    '\u{fb02}' => text.push_str("fl"),
                    '\u{fb03}' => text.push_str("ffi"),
                    '\u{fb04}' => text.push_str("ffl"),
                    '\u{fb05}' | '\u{fb06}' => text.push_str("st"),
                    '\u{a0}' => text.push(' '),
                    value if value.is_control() => text.push(' '),
                    value => text.push(value),
                }
                text
            });
            if text.is_empty() || text.len() > MAX_GLYPH_BYTES {
                continue;
            }
            let advance = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width(),
                Glyph::Type3(shape) => Some(shape.advance_width()),
            }
            .filter(|width| width.is_finite() && *width > 0.0)
            .map_or(UNITS / 2.0, f64::from);
            let placement = transform * glyph.transform();
            let quad = [
                placement * Point::new(0.0, DESCENT),
                placement * Point::new(advance, DESCENT),
                placement * Point::new(advance, ASCENT),
                placement * Point::new(0.0, ASCENT),
            ];
            if quad
                .iter()
                .any(|point| !point.is_finite() || point.x.abs() > 1.0e6 || point.y.abs() > 1.0e6)
            {
                continue;
            }
            self.glyphs.push(Placed { text, quad });
        }
        // Fill-and-stroke modes and simulated bold paint the same run twice.
        if let Some((old, end)) = self.previous_run
            && end == start
            && end - old == self.glyphs.len() - start
            && self.glyphs[old..end]
                .iter()
                .zip(&self.glyphs[start..])
                .all(|(first, second)| {
                    first.text == second.text
                        && (first.quad[0] - second.quad[0]).hypot() < first.height() * 0.08
                })
        {
            self.glyphs.truncate(start);
            return;
        }
        if self.glyphs.len() > start {
            self.previous_run = Some((start, self.glyphs.len()));
        }
    }
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        self.run(run, props.transform);
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

enum Join {
    Same,
    Space,
    Line,
}

fn join(previous: &Placed, next: &Placed) -> Join {
    let direction = previous.direction();
    let length = direction.hypot();
    let size = previous.height().max(next.height());
    if length <= f64::EPSILON || size <= f64::EPSILON {
        return Join::Line;
    }
    let along = direction / length;
    let next_direction = next.direction();
    if along.dot(next_direction) < next_direction.hypot() * 0.95 {
        return Join::Line;
    }
    let gap = next.quad[0] - previous.quad[1];
    let forward = along.dot(gap);
    // The larger glyph sets the tolerance, so superscripts stay on their line.
    if along.cross(gap).abs() > size * 0.5 || forward < -size * 1.5 {
        return Join::Line;
    }
    // Wide gaps are normally columns or table cells: keep them on separate lines
    // so a selection does not run across a gutter.
    if forward > size * 3.0 {
        return Join::Line;
    }
    if forward > size * WORD_GAP && !previous.text.ends_with(' ') && !next.text.starts_with(' ') {
        Join::Space
    } else {
        Join::Same
    }
}

/// The mark that a letter of its own, such as "¨", stands for over another letter.
fn accent(text: &str) -> Option<char> {
    let mut letters = text.chars();
    let mark = match letters.next()? {
        '`' => '\u{300}',
        '\u{b4}' => '\u{301}',
        '^' | '\u{2c6}' => '\u{302}',
        '~' | '\u{2dc}' => '\u{303}',
        '\u{af}' | '\u{2c9}' => '\u{304}',
        '\u{2d8}' => '\u{306}',
        '\u{2d9}' => '\u{307}',
        '\u{a8}' => '\u{308}',
        '\u{2da}' => '\u{30a}',
        '\u{2dd}' => '\u{30b}',
        '\u{2c7}' => '\u{30c}',
        '\u{b8}' => '\u{327}',
        '\u{2db}' => '\u{328}',
        mark @ '\u{300}'..='\u{36f}' => mark,
        _ => return None,
    };
    letters.next().is_none().then_some(mark)
}

/// Older documents paint "ä" as two letters on top of each other. Read them as one.
fn merge_accents(glyphs: Vec<Placed>) -> Vec<Placed> {
    let over = |mark: &Placed, letter: &Placed| {
        let direction = letter.direction();
        let width = direction.hypot();
        if width <= f64::EPSILON || mark.direction().dot(direction) <= 0.0 {
            return false;
        }
        let along = direction / width;
        let offset = mark.quad[0].midpoint(mark.quad[1]) - letter.quad[0];
        let center = along.dot(offset) / width;
        (0.1..=0.95).contains(&center) && along.cross(offset).abs() < letter.height() * 0.5
    };
    let joined = |mark: char, letter: &str| {
        let mut letters = letter.chars();
        let base = match letters.next()? {
            '\u{131}' => 'i',
            '\u{237}' => 'j',
            base => base,
        };
        if letters.next().is_some() {
            return None;
        }
        unicode_normalization::char::compose(base, mark)
    };
    let mut output: Vec<Placed> = Vec::with_capacity(glyphs.len());
    for glyph in glyphs {
        if let Some(last) = output.last_mut() {
            let both = if let Some(mark) = accent(&last.text).filter(|_| over(last, &glyph)) {
                joined(mark, &glyph.text).map(|text| (text, glyph.quad))
            } else if let Some(mark) = accent(&glyph.text).filter(|_| over(&glyph, last)) {
                joined(mark, &last.text).map(|text| (text, last.quad))
            } else {
                None
            };
            if let Some((text, quad)) = both {
                *last = Placed {
                    text: text.into(),
                    quad,
                };
                continue;
            }
        }
        output.push(glyph);
    }
    output
}

fn assemble(collector: Collector) -> PageLayout {
    let glyphs = merge_accents(collector.glyphs);
    let mut output: Vec<LayoutGlyph> = Vec::with_capacity(glyphs.len());
    let mut line = 0u32;
    let points = |quad: [Point; 4]| quad.map(|point| [point.x as f32, point.y as f32]);
    let mut previous: Option<&Placed> = None;
    for glyph in &glyphs {
        if let Some(previous) = previous {
            match join(previous, glyph) {
                Join::Same => {}
                Join::Line => line += 1,
                Join::Space => output.push(LayoutGlyph {
                    text: " ".into(),
                    quad: points([
                        previous.quad[1],
                        glyph.quad[0],
                        glyph.quad[3],
                        previous.quad[2],
                    ]),
                    line,
                }),
            }
        }
        output.push(LayoutGlyph {
            text: glyph.text.clone(),
            quad: points(glyph.quad),
            line,
        });
        previous = Some(glyph);
    }
    PageLayout {
        glyphs: output,
        truncated: collector.truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(text: &str, left: f64, right: f64) -> Placed {
        let point = Point::new;
        Placed {
            text: text.into(),
            quad: [
                point(left, 0.0),
                point(right, 0.0),
                point(right, 10.0),
                point(left, 10.0),
            ],
        }
    }

    fn text(glyphs: Vec<Placed>) -> String {
        let collector = Collector {
            glyphs,
            ..Collector::default()
        };
        assemble(collector).text()
    }

    #[test]
    fn accents_painted_on_their_own_join_the_letter() {
        let word = vec![
            placed("t", 0.0, 4.0),
            placed("\u{a8}", 4.5, 8.5),
            placed("a", 4.0, 9.0),
            placed("t", 9.0, 13.0),
        ];
        assert_eq!(text(word), "tät");
        let dotless = vec![placed("\u{b4}", 0.0, 3.0), placed("\u{131}", 0.0, 3.0)];
        assert_eq!(text(dotless), "í");
        let below = vec![placed("c", 0.0, 4.0), placed("\u{b8}", 0.2, 4.2)];
        assert_eq!(text(below), "ç");
        // Beside a letter it stays what it is.
        let beside = vec![placed("~", 0.0, 5.0), placed("a", 5.0, 10.0)];
        assert_eq!(text(beside), "~a");
    }

    #[test]
    fn narrow_spaces_of_tight_lines_are_spaces() {
        let words = vec![
            placed("a", 0.0, 5.0),
            placed("b", 6.4, 11.0),
            placed("c", 11.5, 15.0),
        ];
        assert_eq!(text(words), "a bc");
    }
}
