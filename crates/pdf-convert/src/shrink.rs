//! Pictures stored again with less detail, to make a file smaller.

use crate::{Error, MAX_IMAGE_DIMENSION, Result};
use pdf_core::{PdfDocument, StoredPicture};
use serde::{Deserialize, Serialize};
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Smaller pictures are icons and rules: they gain nothing and lose a lot.
const SMALLEST_SIDE: u32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shrink {
    /// JPEG quality from 1 to 100.
    pub quality: u8,
    /// Pictures with more dots per inch, at the size the pages show them, are reduced to
    /// this. All dots stay without it.
    pub dpi: Option<u16>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShrinkReport {
    /// Pictures in ordinary gray or RGB, the ones this can change.
    pub pictures: usize,
    /// Pictures that became smaller. The others stay exactly as they were.
    pub changed: usize,
    /// Bytes of the changed pictures, before and after.
    pub before: usize,
    pub after: usize,
}

impl Shrink {
    pub fn validate(&self) -> Result<()> {
        if !(1..=100).contains(&self.quality) {
            return Err(Error::Invalid("JPEG quality goes from 1 to 100"));
        }
        if self.dpi.is_some_and(|dpi| !(36..=1200).contains(&dpi)) {
            return Err(Error::Invalid("resolution goes from 36 to 1200 dpi"));
        }
        Ok(())
    }
}

/// Store the pictures of a document again as JPEG where that makes them clearly smaller.
/// Text, drawings and masks keep every detail. `bytes` is the document as it is now.
pub fn shrink_pictures(
    document: &mut PdfDocument,
    bytes: &[u8],
    options: Shrink,
) -> Result<ShrinkReport> {
    options.validate()?;
    document.ensure_editable()?;
    // Sizes are only known in points, so pages with larger units keep all their dots.
    let shown = match options.dpi.filter(|_| !document.has_page_units()) {
        Some(dpi) => pdf_render::shown_sizes(bytes)
            .ok()
            .map(|sizes| (sizes, f64::from(dpi))),
        None => None,
    };
    let mut report = ShrinkReport::default();
    for id in document.storable_pictures() {
        report.pictures += 1;
        let Some(picture) = document.stored_picture(id) else {
            continue;
        };
        let (width, height) = (picture.width, picture.height);
        if width.min(height) < SMALLEST_SIDE || width.max(height) > MAX_IMAGE_DIMENSION {
            continue;
        }
        let goal = shown.as_ref().and_then(|(sizes, dpi)| {
            let shown = sizes.get(&(width, height))?;
            fewer_dots([width, height], *shown, *dpi)
        });
        let Some(samples) = samples(&picture) else {
            continue;
        };
        let channels = usize::from(picture.components);
        let ([new_width, new_height], samples) = match goal {
            Some(goal) => (goal, average(&samples, channels, [width, height], goal)),
            None => ([width, height], samples),
        };
        let jpeg = encode(&samples, new_width, new_height, channels, options.quality)?;
        // A second loss of quality must be worth it.
        if jpeg.len() >= picture.stored / 10 * 9 {
            continue;
        }
        report.changed += 1;
        report.before += picture.stored;
        report.after += jpeg.len();
        document.store_picture(id, new_width, new_height, jpeg)?;
    }
    Ok(report)
}

/// The dots needed to show a picture at a resolution, if it has clearly more.
fn fewer_dots(dots: [u32; 2], shown: [f64; 2], dpi: f64) -> Option<[u32; 2]> {
    // One factor for both sides keeps the shape of the dots.
    let factor = dots
        .iter()
        .zip(shown)
        .map(|(dots, points)| points / 72.0 * dpi / f64::from(*dots))
        .fold(0.0, f64::max);
    (factor > 0.0 && factor < 0.85)
        .then(|| dots.map(|dots| ((f64::from(dots) * factor).ceil() as u32).max(1)))
}

fn samples(picture: &StoredPicture) -> Option<Vec<u8>> {
    if !picture.jpeg {
        return Some(picture.data.clone());
    }
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(MAX_IMAGE_DIMENSION as usize)
        .set_max_height(MAX_IMAGE_DIMENSION as usize)
        .jpeg_set_max_scans(64);
    let mut decoder =
        zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(picture.data.as_slice()), options);
    decoder.decode_headers().ok()?;
    if decoder.dimensions() != Some((picture.width as usize, picture.height as usize)) {
        return None;
    }
    let color = match (decoder.input_colorspace()?, picture.components) {
        (ColorSpace::Luma, 1) => ColorSpace::Luma,
        // When the file and the JPEG disagree about the colors, readers do too.
        (ColorSpace::RGB, 3) if picture.ycbcr != Some(true) => ColorSpace::RGB,
        (ColorSpace::YCbCr, 3) if picture.ycbcr != Some(false) => ColorSpace::RGB,
        _ => return None,
    };
    decoder.set_options(decoder.options().jpeg_set_out_colorspace(color));
    let size = picture.width as usize * picture.height as usize * usize::from(picture.components);
    let mut samples = vec![0; size];
    (decoder.output_buffer_size() == Some(size)).then_some(())?;
    decoder.decode_into(&mut samples).ok()?;
    Some(samples)
}

/// Every new dot is the average of the area it covers.
fn average(samples: &[u8], channels: usize, from: [u32; 2], to: [u32; 2]) -> Vec<u8> {
    /// The old dots under each new one, with the share each contributes.
    fn shares(from: u32, to: u32) -> Vec<Vec<(usize, f32)>> {
        let step = f64::from(from) / f64::from(to);
        (0..to)
            .map(|index| {
                let start = f64::from(index) * step;
                let end = (start + step).min(f64::from(from));
                (start as u32..(end.ceil() as u32).min(from))
                    .map(|at| {
                        let covered = end.min(f64::from(at) + 1.0) - start.max(f64::from(at));
                        (at as usize, (covered / (end - start)) as f32)
                    })
                    .collect()
            })
            .collect()
    }
    let columns = shares(from[0], to[0]);
    let row_bytes = from[0] as usize * channels;
    let mut output = Vec::with_capacity(to[0] as usize * to[1] as usize * channels);
    let mut line = vec![0.0f32; to[0] as usize * channels];
    for rows in shares(from[1], to[1]) {
        line.fill(0.0);
        for (row, weight) in rows {
            let old = &samples[row * row_bytes..(row + 1) * row_bytes];
            for (new, columns) in line.chunks_exact_mut(channels).zip(&columns) {
                for (column, share) in columns {
                    let dot = &old[column * channels..(column + 1) * channels];
                    for (sum, value) in new.iter_mut().zip(dot) {
                        *sum += f32::from(*value) * share * weight;
                    }
                }
            }
        }
        output.extend(line.iter().map(|value| value.round() as u8));
    }
    output
}

fn encode(
    samples: &[u8],
    width: u32,
    height: u32,
    channels: usize,
    quality: u8,
) -> Result<Vec<u8>> {
    let color = if channels == 1 {
        image::ExtendedColorType::L8
    } else {
        image::ExtendedColorType::Rgb8
    };
    let mut output = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality)
        .encode(samples, width, height, color)
        .map_err(|_| Error::Decode("the JPEG could not be written"))?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_keep_the_brightness_of_an_area() {
        assert_eq!(average(&[0, 100, 200, 100], 1, [4, 1], [2, 1]), [50, 150]);
        assert_eq!(average(&[0, 90, 90], 1, [3, 1], [2, 1]), [30, 90]);
        assert_eq!(average(&[7; 5 * 3 * 3], 3, [5, 3], [2, 2]), [7; 12]);
        let colors = [10, 20, 30, 30, 40, 50];
        assert_eq!(average(&colors, 3, [1, 2], [1, 1]), [20, 30, 40]);
    }

    #[test]
    fn only_clearly_finer_pictures_lose_dots() {
        // 600 dots over 72 points are 600 dpi.
        assert_eq!(fewer_dots([600, 300], [72.0, 36.0], 150.0), Some([150, 75]));
        assert_eq!(fewer_dots([600, 300], [72.0, 36.0], 550.0), None);
        assert_eq!(fewer_dots([600, 300], [f64::INFINITY, 1.0], 150.0), None);
        // Shown stretched: the side that needs more decides.
        assert_eq!(
            fewer_dots([600, 600], [72.0, 144.0], 150.0),
            Some([300, 300])
        );
    }
}
