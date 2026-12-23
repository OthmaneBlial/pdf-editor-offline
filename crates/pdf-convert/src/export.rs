//! Picture files made from pixels.

use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureFormat {
    Png,
    /// Quality from 1 to 100.
    Jpeg(u8),
}

impl PictureFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg(_) => "jpg",
        }
    }
}

/// Encode RGBA8 rows. A JPEG has no transparency, so it gets a white background.
/// `dpi` is written into the file, so that it prints at its size.
pub fn encode_picture(
    rgba: &[u8],
    width: u32,
    height: u32,
    format: PictureFormat,
    dpi: Option<u16>,
) -> Result<Vec<u8>> {
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .filter(|pixels| *pixels > 0)
        .ok_or(Error::Invalid("a picture needs a width and a height"))?;
    if pixels.checked_mul(4) != Some(rgba.len()) {
        return Err(Error::Invalid("the pixels do not match the picture size"));
    }
    let opaque = rgba.chunks_exact(4).all(|pixel| pixel[3] == 255);
    match format {
        PictureFormat::Png => {
            let gray = opaque
                && rgba
                    .chunks_exact(4)
                    .all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2]);
            let (color, data): (_, Cow<'_, [u8]>) = if gray {
                (
                    png::ColorType::Grayscale,
                    rgba.chunks_exact(4).map(|pixel| pixel[0]).collect(),
                )
            } else if opaque {
                (
                    png::ColorType::Rgb,
                    rgba.chunks_exact(4)
                        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
                        .collect(),
                )
            } else {
                (png::ColorType::Rgba, rgba.into())
            };
            let mut output = Vec::new();
            let mut encoder = png::Encoder::new(&mut output, width, height);
            encoder.set_color(color);
            encoder.set_depth(png::BitDepth::Eight);
            if let Some(dpi) = dpi {
                let per_meter = (f64::from(dpi) / 0.0254).round() as u32;
                encoder.set_pixel_dims(Some(png::PixelDimensions {
                    xppu: per_meter,
                    yppu: per_meter,
                    unit: png::Unit::Meter,
                }));
            }
            let failed = |_| Error::Decode("the PNG could not be written");
            let mut writer = encoder.write_header().map_err(failed)?;
            writer.write_image_data(&data).map_err(failed)?;
            writer.finish().map_err(failed)?;
            Ok(output)
        }
        PictureFormat::Jpeg(quality) => {
            if !(1..=100).contains(&quality) {
                return Err(Error::Invalid("JPEG quality goes from 1 to 100"));
            }
            if width > u32::from(u16::MAX) || height > u32::from(u16::MAX) {
                return Err(Error::Limit("a JPEG can have 65,535 pixels on each side"));
            }
            let rgb: Vec<u8> = rgba
                .chunks_exact(4)
                .flat_map(|pixel| {
                    let alpha = u32::from(pixel[3]);
                    [pixel[0], pixel[1], pixel[2]].map(|value| {
                        ((u32::from(value) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
                    })
                })
                .collect();
            let mut output = Vec::new();
            let mut encoder =
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality);
            if let Some(dpi) = dpi {
                encoder.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(dpi));
            }
            encoder
                .encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
                .map_err(|_| Error::Decode("the JPEG could not be written"))?;
            Ok(output)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> (u32, u32, png::ColorType, Vec<u8>) {
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut pixels).unwrap();
        (frame.width, frame.height, frame.color_type, pixels)
    }

    #[test]
    fn png_keeps_every_pixel_and_uses_the_smallest_color_type() {
        for (rgba, color, expected) in [
            (
                vec![9, 9, 9, 255, 7, 7, 7, 255],
                png::ColorType::Grayscale,
                vec![9, 7],
            ),
            (
                vec![1, 2, 3, 255, 4, 5, 6, 255],
                png::ColorType::Rgb,
                vec![1, 2, 3, 4, 5, 6],
            ),
            (
                vec![1, 2, 3, 0, 4, 5, 6, 255],
                png::ColorType::Rgba,
                vec![1, 2, 3, 0, 4, 5, 6, 255],
            ),
        ] {
            let bytes = encode_picture(&rgba, 2, 1, PictureFormat::Png, Some(150)).unwrap();
            assert_eq!(decode(&bytes), (2, 1, color, expected));
            assert!(bytes.windows(4).any(|part| part == b"pHYs"));
        }
    }

    #[test]
    fn jpeg_puts_transparent_pixels_on_white() {
        let rgba = [0, 0, 0, 0].repeat(64);
        let bytes = encode_picture(&rgba, 8, 8, PictureFormat::Jpeg(90), Some(300)).unwrap();
        // JFIF density: dots per inch, 300 both ways.
        assert_eq!(&bytes[13..18], &[1, 1, 44, 1, 44]);
        let image = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert!(
            image
                .pixels()
                .all(|pixel| pixel.0.iter().all(|value| *value > 250))
        );
    }

    #[test]
    fn wrong_sizes_and_qualities_are_refused() {
        assert!(encode_picture(&[0; 4], 1, 2, PictureFormat::Png, None).is_err());
        assert!(encode_picture(&[], 0, 0, PictureFormat::Png, None).is_err());
        for quality in [0, 101] {
            assert!(encode_picture(&[0; 4], 1, 1, PictureFormat::Jpeg(quality), None).is_err());
        }
    }
}
