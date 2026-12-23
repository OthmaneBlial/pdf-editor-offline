//! The pictures a page shows, at their own resolution.

use crate::{MAX_INPUT_BYTES, RenderError};
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::{
    BlendMode, CacheKey, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageData,
    ImageDrawProps, InterpreterCache, InterpreterSettings, LumaData, Paint, SoftMask,
    interpret_page,
};
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::kurbo::{Affine, BezPath, Rect};
use std::collections::{BTreeMap, BTreeSet};

/// Decoded bytes kept for one page. Further pictures are counted as left out.
pub const MAX_PICTURE_BYTES: usize = 256 * 1024 * 1024;
/// Pictures kept for one page.
pub const MAX_PICTURES: usize = 1000;

/// RGBA8 pixels, top-to-bottom rows with no padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pictures {
    /// Each different picture once, in drawing order.
    pub items: Vec<Picture>,
    /// Pictures that could not be decoded or exceed the limits.
    pub left_out: usize,
}

/// Decode the pictures of a zero-based page of an unencrypted PDF. Fills made of one
/// or two pixels are not pictures. Hostile files need an isolated worker.
pub fn page_pictures(bytes: &[u8], page_index: usize) -> Result<Pictures, RenderError> {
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
        Ok(collector.found)
    })
    .map_err(|_| RenderError::RendererFailed)?
}

/// The largest size, in points, at which pages show pictures of each pixel size.
/// Pictures with the same width and height share one entry.
pub type ShownSizes = BTreeMap<(u32, u32), [f64; 2]>;

/// Measure the pictures of all pages of an unencrypted PDF.
pub fn shown_sizes(bytes: &[u8]) -> Result<ShownSizes, RenderError> {
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(RenderError::InputTooLarge);
    }
    std::panic::catch_unwind(|| {
        let pdf = Pdf::new(bytes.to_vec()).map_err(|error| match error {
            LoadPdfError::Invalid => RenderError::InvalidPdf,
            LoadPdfError::Decryption(_) => RenderError::PasswordRequired,
        })?;
        let mut sizes = Sizes::default();
        for page in pdf.pages().iter() {
            let cache = InterpreterCache::new();
            let mut context = Context::new(
                Affine::IDENTITY,
                Rect::new(-1.0e6, -1.0e6, 1.0e6, 1.0e6),
                &cache,
                page.xref(),
                InterpreterSettings::default(),
            );
            interpret_page(page, &mut context, &mut sizes);
        }
        Ok(sizes.0)
    })
    .map_err(|_| RenderError::RendererFailed)?
}

#[derive(Default)]
struct Sizes(ShownSizes);

impl<'a> Device<'a> for Sizes {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph_run(&mut self, _: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {}
    fn draw_image(&mut self, image: Image<'a, '_>, props: ImageDrawProps<'a>) {
        let (width, height) = (image.width(), image.height());
        let [a, b, c, d, ..] = props.transform.as_coeffs();
        let shown = [
            a.hypot(b) * f64::from(width),
            c.hypot(d) * f64::from(height),
        ];
        let largest = self.0.entry((width, height)).or_default();
        for (largest, shown) in largest.iter_mut().zip(shown) {
            // A size that cannot be measured counts as endless, so nothing is lost.
            *largest = largest.max(if shown.is_finite() {
                shown
            } else {
                f64::INFINITY
            });
        }
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

#[derive(Default)]
struct Collector {
    found: Pictures,
    seen: BTreeSet<u128>,
    bytes: usize,
}

/// The mask value for a pixel of a picture that can have another size.
fn mask_at(mask: &LumaData, x: u32, y: u32, width: u32, height: u32) -> u8 {
    let column = u64::from(x) * u64::from(mask.width) / u64::from(width.max(1));
    let row = u64::from(y) * u64::from(mask.height) / u64::from(height.max(1));
    mask.data
        .get((row * u64::from(mask.width) + column) as usize)
        .copied()
        .unwrap_or(255)
}

impl Collector {
    fn picture(
        width: u32,
        height: u32,
        color: impl Fn(usize) -> Option<[u8; 3]>,
        alpha: impl Fn(u32, u32) -> u8,
    ) -> Option<Picture> {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                let [r, g, b] = color(y as usize * width as usize + x as usize)?;
                rgba.extend([r, g, b, alpha(x, y)]);
            }
        }
        Some(Picture {
            width,
            height,
            rgba,
        })
    }
}

impl<'a> Device<'a> for Collector {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph_run(&mut self, _: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {}
    fn draw_image(&mut self, image: Image<'a, '_>, _: ImageDrawProps<'a>) {
        let (width, height) = (image.width(), image.height());
        if (width <= 2 && height <= 2) || !self.seen.insert(image.cache_key()) {
            return;
        }
        let size = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .filter(|size| self.bytes.saturating_add(*size) <= MAX_PICTURE_BYTES);
        let Some(size) = size.filter(|_| self.found.items.len() < MAX_PICTURES) else {
            self.found.left_out += 1;
            return;
        };
        let mut result = None;
        match &image {
            Image::Raster(raster) => raster.with_rgba(
                |data, mask| {
                    let (width, height) = (data.width(), data.height());
                    let alpha = |x, y| {
                        mask.as_ref()
                            .map_or(255, |mask| mask_at(mask, x, y, width, height))
                    };
                    result = match &data {
                        ImageData::Rgb(rgb) => Self::picture(
                            width,
                            height,
                            |at| rgb.data.get(at * 3..at * 3 + 3)?.try_into().ok(),
                            alpha,
                        ),
                        ImageData::Luma(luma) => Self::picture(
                            width,
                            height,
                            |at| luma.data.get(at).map(|value| [*value; 3]),
                            alpha,
                        ),
                    };
                },
                None,
            ),
            Image::Stencil(stencil) => stencil.with_stencil(
                |mask, paint| {
                    let [r, g, b, _] = match paint {
                        Paint::Color(color) => color.to_rgba().to_rgba8(),
                        Paint::Pattern(_) => [0, 0, 0, 255],
                    };
                    result = Self::picture(
                        mask.width,
                        mask.height,
                        |_| Some([r, g, b]),
                        |x, y| mask_at(&mask, x, y, mask.width, mask.height),
                    );
                },
                None,
            ),
        }
        match result.filter(|picture| !picture.rgba.is_empty()) {
            Some(picture) => {
                self.bytes += size;
                self.found.items.push(picture);
            }
            None => self.found.left_out += 1,
        }
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
