//! Native, bounded image-to-PDF conversion. It never writes files, turns photos upright,
//! keeps color profiles and leaves camera, location and preview data out of the PDF.

mod export;
mod jpeg;
mod metadata;
mod ocr;
mod png_image;
mod redact;
mod shrink;

pub use export::{PictureFormat, encode_picture};
pub use ocr::{Reader, has_text, reading_dpi};
pub use redact::{
    Area, AreaRedaction, AreaRedactionReport, AreaSearch, MAX_AREAS, bounds, find_areas,
    redact_areas,
};
pub use shrink::{Shrink, ShrinkReport, shrink_pictures};

use lopdf::{Document, Object, Stream, dictionary};
use pdf_core::{MAX_INPUT_BYTES, MAX_OBJECTS, MAX_PAGES, MAX_STREAM_BYTES, PdfDocument};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;

pub const MAX_IMAGE_DIMENSION: u32 = pdf_core::MAX_IMAGE_DIMENSION;
pub const MAX_IMAGE_PIXELS: usize = pdf_core::MAX_IMAGE_PIXELS;
pub const MAX_IMAGE_METADATA_BYTES: usize = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid image: {0}")]
    Invalid(&'static str),
    #[error("image not supported: {0}")]
    Unsupported(&'static str),
    #[error("image too large: {0}")]
    Limit(&'static str),
    #[error("image decode failed: {0}")]
    Decode(&'static str),
    #[error(transparent)]
    Pdf(#[from] lopdf::Error),
    #[error(transparent)]
    Core(#[from] pdf_core::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImagePageInfo {
    pub page: u32,
    pub format: &'static str,
    pub width: u32,
    pub height: u32,
    pub color_space: &'static str,
    pub alpha_mask: bool,
    pub encoding: &'static str,
    pub srgb_profile: bool,
}

pub struct ImageConversion {
    pub document: PdfDocument,
    pub pages: Vec<ImagePageInfo>,
}

struct ImageData {
    width: u32,
    height: u32,
    color_space: &'static str,
    pixels: Vec<u8>,
    alpha: Option<Vec<u8>>,
    format: &'static str,
    jpeg_transform: Option<i64>,
    srgb: bool,
    profile: Option<metadata::Profile>,
    /// Declared pixels per inch.
    density: Option<f64>,
    /// EXIF orientation still to apply when the samples are drawn.
    orientation: u8,
    /// Samples had to be encoded again.
    reencoded: bool,
}

/// How an image decides the size of its page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageSize {
    /// One pixel is one point.
    Pixels,
    /// The printed size of the image, no wider than an A4 sheet.
    #[default]
    Fit,
    /// The image centered on an A4 sheet.
    A4,
    /// The image centered on a US Letter sheet.
    Letter,
}

impl PageSize {
    /// Page size, and position and size of the image on it, in points.
    fn place(self, width: u32, height: u32, density: Option<f64>) -> ([f64; 2], [f64; 4]) {
        let (width, height) = (f64::from(width), f64::from(height));
        let sheet = |short: f64, long: f64| {
            let page = if width > height {
                [long, short]
            } else {
                [short, long]
            };
            let scale = (page[0] / width).min(page[1] / height);
            let size = [width * scale, height * scale];
            let left = (page[0] - size[0]) / 2.0;
            let bottom = (page[1] - size[1]) / 2.0;
            (page, [left, bottom, size[0], size[1]])
        };
        match self {
            Self::Pixels => ([width, height], [0.0, 0.0, width, height]),
            Self::Fit => {
                // Screens and cameras write 72 without meaning it.
                let density = density
                    .filter(|value| (90.0..=2400.0).contains(value))
                    .unwrap_or(96.0);
                let widest = if width > height { 842.0 } else { 595.0 };
                let scale = (72.0 / density).min(widest / width).min(14_400.0 / height);
                // Extremely thin images keep a page a reader can open.
                let size = [(width * scale).max(3.0), (height * scale).max(3.0)];
                (size, [0.0, 0.0, size[0], size[1]])
            }
            Self::A4 => sheet(595.0, 842.0),
            Self::Letter => sheet(612.0, 792.0),
        }
    }
}

fn srgb() -> Result<metadata::Profile> {
    Ok(metadata::Profile {
        bytes: moxcms::ColorProfile::new_srgb()
            .encode()
            .map_err(|_| Error::Invalid("standard sRGB profile encoding failed"))?,
        intent: None,
    })
}

fn dimensions(width: u32, height: u32) -> Result<usize> {
    if width == 0 || height == 0 {
        return Err(Error::Invalid("empty image dimensions"));
    }
    let pixels = width as usize * height as usize;
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION || pixels > MAX_IMAGE_PIXELS {
        return Err(Error::Limit(
            "images can have up to 16384 pixels per side and 64 million pixels",
        ));
    }
    Ok(pixels)
}

fn sample_bytes(width: u32, height: u32, channels: usize) -> Result<usize> {
    dimensions(width, height)?
        .checked_mul(channels)
        .ok_or(Error::Limit("decoded image size overflow"))
}

/// Convert PNG/JPEG byte slices in caller order, one source pixel per PDF point.
pub fn images_to_pdf(images: &[&[u8]]) -> Result<ImageConversion> {
    convert(images, PageSize::Pixels, false)
}

/// Convert PNG/JPEG byte slices in caller order. Photos appear upright. JPEG codestreams
/// are retained without their metadata; PNG samples and alpha are stored losslessly
/// (16-bit samples become 8-bit). Color profiles are kept. Unsupported color is refused.
/// Publication uses the returned document's existing verified `save_new` API.
pub fn images_to_pages(images: &[&[u8]], size: PageSize) -> Result<ImageConversion> {
    convert(images, size, false)
}

fn convert(images: &[&[u8]], size: PageSize, upright: bool) -> Result<ImageConversion> {
    if images.is_empty() {
        return Err(Error::Invalid("select at least one image"));
    }
    if images.len() > MAX_PAGES {
        return Err(Error::Limit("more than 20000 image pages"));
    }
    // At most five objects per page (image, mask, profile, content, page), plus tree/catalog.
    if images.len().saturating_mul(5).saturating_add(2) > MAX_OBJECTS {
        return Err(Error::Limit("generated object count exceeds core limit"));
    }
    let mut input_bytes = 0usize;
    for bytes in images {
        if bytes.len() > MAX_STREAM_BYTES {
            return Err(Error::Limit("one image exceeds 32 MiB"));
        }
        input_bytes = input_bytes
            .checked_add(bytes.len())
            .ok_or(Error::Limit("image input size overflow"))?;
        if input_bytes > MAX_INPUT_BYTES {
            return Err(Error::Limit("image inputs exceed 128 MiB"));
        }
    }
    let mut document = Document::with_version("1.7");
    let parent = document.new_object_id();
    let mut kids = Vec::with_capacity(images.len());
    let mut pages = Vec::with_capacity(images.len());
    let mut stored_bytes = 0usize;
    let mut profiles: HashMap<Vec<u8>, lopdf::ObjectId> = HashMap::new();
    for (index, bytes) in images.iter().enumerate() {
        let image = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            png_image::decode(bytes)?
        } else if bytes.starts_with(b"\xFF\xD8") {
            jpeg::decode(bytes, upright)?
        } else {
            return Err(Error::Unsupported("only PNG and JPEG inputs are supported"));
        };
        let alpha_mask = image.alpha.is_some();
        let mask = if let Some(alpha) = image.alpha {
            let mut mask = Stream::new(
                dictionary! {"Type"=>"XObject", "Subtype"=>"Image", "Width"=>image.width, "Height"=>image.height,
                "ColorSpace"=>"DeviceGray", "BitsPerComponent"=>8, "Interpolate"=>false},
                alpha,
            );
            mask.compress()?;
            stored_bytes = stored_bytes.saturating_add(mask.content.len());
            Some(document.add_object(mask))
        } else {
            None
        };
        let mut dictionary = dictionary! {"Type"=>"XObject", "Subtype"=>"Image", "Width"=>image.width, "Height"=>image.height,
        "ColorSpace"=>image.color_space, "BitsPerComponent"=>8, "Interpolate"=>false};
        let color_space = match &image.profile {
            None => image.color_space,
            Some(_) if image.srgb => "ICCBased-sRGB",
            Some(_) => "ICCBased",
        };
        if let Some(profile) = image.profile {
            let id = if let Some(id) = profiles.get(&profile.bytes) {
                *id
            } else {
                let channels = if image.color_space == "DeviceGray" {
                    1
                } else {
                    3
                };
                let id = document.add_object(Stream::new(
                    dictionary! {"N"=>channels,"Alternate"=>image.color_space},
                    profile.bytes.clone(),
                ));
                stored_bytes = stored_bytes.saturating_add(profile.bytes.len());
                profiles.insert(profile.bytes, id);
                id
            };
            dictionary.set(
                "ColorSpace",
                vec![Object::Name(b"ICCBased".to_vec()), Object::Reference(id)],
            );
            if let Some(intent) = profile.intent {
                dictionary.set("Intent", intent);
            }
        }
        if let Some(mask) = mask {
            dictionary.set("SMask", mask);
        }
        let original_jpeg = image.format == "jpeg";
        if original_jpeg {
            dictionary.set("Filter", "DCTDecode");
            if let Some(transform) = image.jpeg_transform {
                dictionary.set("DecodeParms", dictionary! {"ColorTransform"=>transform});
            }
        }
        let mut stream = Stream::new(dictionary, image.pixels);
        if !original_jpeg {
            stream.compress()?;
        }
        stored_bytes = stored_bytes.saturating_add(stream.content.len());
        if stored_bytes > MAX_INPUT_BYTES {
            return Err(Error::Limit("stored image payloads exceed 128 MiB"));
        }
        let image_id = document.add_object(stream);
        let (width, height) = if image.orientation >= 5 {
            (image.height, image.width)
        } else {
            (image.width, image.height)
        };
        let ([page_width, page_height], [left, bottom, shown_width, shown_height]) =
            size.place(width, height, image.density);
        let [a, b, c, d, e, f] = metadata::matrix(image.orientation, shown_width, shown_height);
        let content = document.add_object(Stream::new(
            dictionary! {},
            format!(
                "q {} {} {} {} {} {} cm /Im0 Do Q",
                number(a),
                number(b),
                number(c),
                number(d),
                number(e + left),
                number(f + bottom)
            )
            .into_bytes(),
        ));
        let page = document.add_object(dictionary! {"Type"=>"Page", "Parent"=>parent,
        "MediaBox"=>vec![0.into(),0.into(),real(page_width),real(page_height)],
        "Resources"=>dictionary! {"XObject"=>dictionary! {"Im0"=>image_id}}, "Contents"=>content});
        kids.push(Object::Reference(page));
        pages.push(ImagePageInfo {
            page: index as u32 + 1,
            format: image.format,
            width,
            height,
            color_space,
            alpha_mask,
            encoding: if image.reencoded {
                "reencoded_dct"
            } else if original_jpeg {
                "original_dct"
            } else {
                "lossless_samples"
            },
            srgb_profile: image.srgb,
        });
    }
    document.objects.insert(
        parent,
        dictionary! {"Type"=>"Pages","Kids"=>kids,"Count"=>images.len() as i64}.into(),
    );
    let catalog = document.add_object(dictionary! {"Type"=>"Catalog","Pages"=>parent});
    document.trailer.set("Root", catalog);
    let mut output = BoundedOutput(Vec::new());
    if let Err(error) = document.save_to(&mut output) {
        if error.kind() == std::io::ErrorKind::FileTooLarge {
            return Err(Error::Limit("PDF output exceeds 128 MiB"));
        }
        return Err(error.into());
    }
    let document = PdfDocument::from_bytes(&output.0, None)?;
    if document.page_count() != pages.len() {
        return Err(Error::Invalid("generated page count changed"));
    }
    Ok(ImageConversion { document, pages })
}

/// Round to a tenth of a thousandth: exact for whole points, short for the rest.
fn rounded(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0 + 0.0
}

fn number(value: f64) -> String {
    format!("{}", rounded(value))
}

fn real(value: f64) -> Object {
    let value = rounded(value);
    if value.fract() == 0.0 {
        Object::Integer(value as i64)
    } else {
        Object::Real(value as f32)
    }
}

struct BoundedOutput(Vec<u8>);
impl Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) > MAX_INPUT_BYTES {
            return Err(std::io::Error::from(std::io::ErrorKind::FileTooLarge));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Decode one PNG/JPEG with the existing bounded color/orientation policy and
/// insert its real image XObject into a page. This adds content; it does not edit
/// or replace an existing image. The destination rectangle controls aspect ratio.
pub fn add_image_overlay(
    document: &mut PdfDocument,
    placement: &pdf_core::ImageOverlay,
    image: &[u8],
) -> Result<ImagePageInfo> {
    document.ensure_editable()?;
    let conversion = convert(&[image], PageSize::Pixels, true)?;
    document.add_image_overlay(placement, &conversion.document)?;
    conversion
        .pages
        .into_iter()
        .next()
        .ok_or(Error::Invalid("converted image report missing"))
}

/// Replace exactly one source-bound direct page image Do using the validated PNG/JPEG
/// decoder. The original transform/clipping is retained; this is not secure erasure.
pub fn replace_image_instance(
    document: &mut PdfDocument,
    selection: &pdf_core::ImageSelection,
    image: &[u8],
) -> Result<ImagePageInfo> {
    document.ensure_editable()?;
    let conversion = convert(&[image], PageSize::Pixels, true)?;
    document.replace_image_instance(selection, &conversion.document)?;
    conversion
        .pages
        .into_iter()
        .next()
        .ok_or(Error::Invalid("converted replacement image report missing"))
}
