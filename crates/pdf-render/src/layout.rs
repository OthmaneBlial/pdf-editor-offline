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

/// Glyphs retained for one page. Longer pages are cut and marked as truncated.
pub const MAX_LAYOUT_GLYPHS: usize = 60_000;
/// UTF-8 bytes kept for a single glyph; ligatures normally need two to four.
const MAX_GLYPH_BYTES: usize = 32;
const ASCENT: f64 = 800.0;
const DESCENT: f64 = -200.0;
const UNITS: f64 = 1000.0;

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
    std::panic::catch_unwind(|| layout_inner(bytes, page_index))
        .map_err(|_| RenderError::RendererFailed)?
}

fn layout_inner(bytes: &[u8], page_index: usize) -> Result<PageLayout, RenderError> {
    let pdf = Pdf::new(bytes.to_vec()).map_err(|error| match error {
        LoadPdfError::Invalid => RenderError::InvalidPdf,
        LoadPdfError::Decryption(_) => RenderError::PasswordRequired,
    })?;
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
            .map(|value| {
                if value == '\u{a0}' || value.is_control() {
                    ' '
                } else {
                    value
                }
            })
            .collect();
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
    if forward > size * 0.18 && !previous.text.ends_with(' ') && !next.text.starts_with(' ') {
        Join::Space
    } else {
        Join::Same
    }
}

fn assemble(collector: Collector) -> PageLayout {
    let mut output: Vec<LayoutGlyph> = Vec::with_capacity(collector.glyphs.len());
    let mut line = 0u32;
    let points = |quad: [Point; 4]| quad.map(|point| [point.x as f32, point.y as f32]);
    let mut previous: Option<&Placed> = None;
    for glyph in &collector.glyphs {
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
