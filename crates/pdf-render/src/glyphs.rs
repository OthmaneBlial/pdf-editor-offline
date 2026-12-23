//! Every glyph shown by a page, exactly as the renderer decodes and places it.
//!
//! The text editor asks the renderer what each string byte means instead of
//! decoding fonts a second time, so an edit agrees with what the reader sees.

use crate::{MAX_INPUT_BYTES, RenderError};
use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::kurbo::{Affine, BezPath, Rect, Shape as _};

/// Glyphs reported for one page.
pub const MAX_SHOWN_GLYPHS: usize = 400_000;

/// One glyph in the order the page shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ShownGlyph {
    /// Character code and the string bytes it was read from.
    pub code: u32,
    pub code_length: u8,
    /// Matrix from glyph space (1000 units per em) to page space.
    pub matrix: [f64; 6],
    /// Movement of the text position in page space, spacing included.
    pub advance: [f64; 2],
    pub text: Option<String>,
    /// Whether the glyph has an outline. Spaces and missing glyphs do not.
    pub inked: bool,
}

/// Report the glyphs shown by a zero-based page of an unencrypted PDF.
pub fn shown_glyphs(bytes: &[u8], page_index: usize) -> Result<Vec<ShownGlyph>, RenderError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(RenderError::InputTooLarge);
    }
    std::panic::catch_unwind(|| {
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
        Ok(collector.glyphs)
    })
    .map_err(|_| RenderError::RendererFailed)?
}

#[derive(Default)]
struct Collector {
    glyphs: Vec<ShownGlyph>,
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            if self.glyphs.len() >= MAX_SHOWN_GLYPHS {
                return;
            }
            let (code, length) = glyph.code();
            let [a, b, c, d, _, _] = props.transform.as_coeffs();
            let movement = glyph.advance();
            self.glyphs.push(ShownGlyph {
                code,
                code_length: length.min(4) as u8,
                matrix: (props.transform * glyph.transform()).as_coeffs(),
                advance: [
                    a * movement.x + c * movement.y,
                    b * movement.x + d * movement.y,
                ],
                text: glyph.as_unicode().map(|value| match value {
                    BfString::Char(value) => value.into(),
                    BfString::String(value) => value,
                }),
                inked: match &**glyph {
                    // Glyph 0 is the box shown for a missing character.
                    Glyph::Outline(outline) => {
                        outline.glyph_id().to_u32() != 0
                            && outline.outline().bounding_box().area() > 0.0
                    }
                    Glyph::Type3(_) => true,
                },
            });
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
