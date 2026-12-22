use crate::{
    Error, ImageData, MAX_IMAGE_DIMENSION, MAX_IMAGE_METADATA_BYTES, Result, dimensions,
    metadata::{self, Exif},
    sample_bytes,
};
use zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Quality used only when samples must be turned before they are stored.
const TURNED_QUALITY: u8 = 95;

/// Facts of a JPEG and its codestream without camera, location or preview data.
struct Checked {
    width: u32,
    height: u32,
    components: usize,
    clean: Vec<u8>,
    exif: Exif,
    density: Option<f64>,
    profile: Option<Vec<u8>>,
}

/// Validate a JPEG. With `upright`, a turned photo is stored again the right way up;
/// otherwise the original codestream is kept and its orientation reported.
pub(crate) fn decode(bytes: &[u8], upright: bool) -> Result<ImageData> {
    let checked = preflight(bytes)?;
    let (width, height, components) = (checked.width, checked.height, checked.components);
    let bytes = checked.clean.as_slice();
    let options = DecoderOptions::default()
        .set_strict_mode(true)
        .set_max_width(MAX_IMAGE_DIMENSION as usize)
        .set_max_height(MAX_IMAGE_DIMENSION as usize)
        .jpeg_set_max_scans(64);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|_| Error::Decode("JPEG header"))?;
    if decoder.dimensions() != Some((width as usize, height as usize)) {
        return Err(Error::Invalid("JPEG dimensions disagree"));
    }
    let input = decoder
        .input_colorspace()
        .ok_or(Error::Invalid("JPEG missing color space"))?;
    let transform = match input {
        ColorSpace::Luma => None,
        ColorSpace::RGB => Some(0),
        ColorSpace::YCbCr => Some(1),
        _ => return Err(Error::Unsupported("JPEG color space unsupported")),
    };
    let output = if components == 1 {
        ColorSpace::Luma
    } else {
        ColorSpace::RGB
    };
    decoder.set_options(decoder.options().jpeg_set_out_colorspace(output));
    let expected = sample_bytes(width, height, components)?;
    if decoder.output_buffer_size() != Some(expected) {
        return Err(Error::Invalid("JPEG decoded allocation mismatch"));
    }
    let mut samples = vec![0; expected];
    decoder
        .decode_into(&mut samples)
        .map_err(|_| Error::Decode("JPEG pixels"))?;
    let orientation = checked.exif.orientation.unwrap_or(1);
    let mut data = ImageData {
        width,
        height,
        color_space: if components == 1 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        },
        pixels: Vec::new(),
        alpha: None,
        format: "jpeg",
        jpeg_transform: transform,
        srgb: false,
        profile: checked
            .profile
            .map(|bytes| metadata::profile(bytes, components))
            .transpose()?,
        density: checked.density.or(checked.exif.density),
        orientation,
        reencoded: false,
    };
    if upright && orientation != 1 {
        let (turned, new_width, new_height) = metadata::upright(
            &samples,
            (width as usize, height as usize),
            components,
            orientation,
        );
        drop(samples);
        data.width = new_width as u32;
        data.height = new_height as u32;
        data.pixels = encode(&turned, data.width, data.height, components, TURNED_QUALITY)?;
        data.jpeg_transform = (components == 3).then_some(1);
        data.orientation = 1;
        data.reencoded = true;
    } else {
        data.pixels = checked.clean;
    }
    Ok(data)
}

/// Write 8-bit gray or RGB samples as a baseline JPEG.
pub(crate) fn encode(
    samples: &[u8],
    width: u32,
    height: u32,
    components: usize,
    quality: u8,
) -> Result<Vec<u8>> {
    let color = if components == 1 {
        image::ExtendedColorType::L8
    } else {
        image::ExtendedColorType::Rgb8
    };
    let mut output = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality)
        .encode(samples, width, height, color)
        .map_err(|_| Error::Decode("JPEG encoding"))?;
    Ok(output)
}

fn preflight(bytes: &[u8]) -> Result<Checked> {
    let mut offset = 2usize;
    let mut clean = Vec::with_capacity(bytes.len());
    clean.extend_from_slice(&bytes[..2]);
    let mut exif = Exif::default();
    let mut density = None;
    let mut profile: Vec<Option<&[u8]>> = Vec::new();
    let mut frame = None;
    let mut scans = 0usize;
    loop {
        let start = offset;
        if bytes.get(offset) != Some(&0xFF) {
            return Err(Error::Invalid("JPEG marker expected"));
        }
        while bytes.get(offset) == Some(&0xFF) {
            offset += 1;
        }
        let marker = *bytes
            .get(offset)
            .ok_or(Error::Invalid("truncated JPEG marker"))?;
        offset += 1;
        if marker == 0xD9 {
            if scans == 0 {
                return Err(Error::Invalid("JPEG missing scan"));
            }
            // Phones append extra pictures here; only the main one becomes a page.
            clean.extend_from_slice(&[0xFF, 0xD9]);
            let (width, height, components) = frame.ok_or(Error::Invalid("JPEG missing frame"))?;
            let profile = if profile.is_empty() {
                None
            } else {
                let parts = profile.into_iter().collect::<Option<Vec<_>>>();
                Some(
                    parts
                        .ok_or(Error::Unsupported(
                            "the image has a damaged or unusual color profile",
                        ))?
                        .concat(),
                )
            };
            return Ok(Checked {
                width,
                height,
                components,
                clean,
                exif,
                density,
                profile,
            });
        }
        if matches!(marker, 0x00 | 0xD8 | 0xD0..=0xD7 | 0x01) {
            return Err(Error::Invalid("unexpected standalone JPEG marker"));
        }
        let length_bytes = bytes
            .get(offset..offset + 2)
            .ok_or(Error::Invalid("truncated JPEG segment"))?;
        let length = u16::from_be_bytes(
            length_bytes
                .try_into()
                .map_err(|_| Error::Invalid("JPEG segment length"))?,
        ) as usize;
        if length < 2 {
            return Err(Error::Invalid("JPEG segment length below two"));
        }
        let end = offset
            .checked_add(length)
            .ok_or(Error::Invalid("JPEG segment overflow"))?;
        let data = bytes
            .get(offset + 2..end)
            .ok_or(Error::Invalid("truncated JPEG payload"))?;
        let mut keep = true;
        match marker {
            0xC0 | 0xC2 => {
                if frame.is_some() || data.len() < 6 {
                    return Err(Error::Invalid("JPEG frame invalid/repeated"));
                }
                let components = data[5] as usize;
                if data[0] != 8 || !matches!(components, 1 | 3) {
                    return Err(Error::Unsupported(
                        "this JPEG uses print colors (CMYK) or more than 8 bits",
                    ));
                }
                if data.len() != 6 + 3 * components {
                    return Err(Error::Invalid("JPEG frame component count invalid"));
                }
                let height = u16::from_be_bytes([data[1], data[2]]) as u32;
                let width = u16::from_be_bytes([data[3], data[4]]) as u32;
                dimensions(width, height)?;
                frame = Some((width, height, components));
            }
            0xDA => {
                scans += 1;
                if scans > 64 {
                    return Err(Error::Limit("more than 64 JPEG scans"));
                }
                if frame.is_none() {
                    return Err(Error::Invalid("JPEG scan before frame"));
                }
            }
            0xE0 => {
                let jfif = data.len() >= 14
                    && data.starts_with(b"JFIF\0")
                    && data.len() == 14 + 3 * data[12] as usize * data[13] as usize;
                if jfif {
                    let value = f64::from(u16::from_be_bytes([data[8], data[9]]));
                    density = match data[7] {
                        1 => Some(value),
                        2 => Some(value * 2.54),
                        _ => None,
                    };
                }
                keep = jfif;
            }
            0xE1 => {
                if let Some(tiff) = data.strip_prefix(b"Exif\0\0") {
                    exif = metadata::exif(tiff);
                }
                keep = false;
            }
            0xE2 => {
                if let Some([index, count, part @ ..]) = data.strip_prefix(b"ICC_PROFILE\0") {
                    if profile.is_empty() {
                        profile = vec![None; *count as usize];
                    }
                    if profile.len() != *count as usize {
                        return Err(Error::Invalid("JPEG color profile parts disagree"));
                    }
                    let slot = (*index as usize)
                        .checked_sub(1)
                        .and_then(|index| profile.get_mut(index))
                        .ok_or(Error::Invalid("JPEG color profile parts disagree"))?;
                    *slot = Some(part);
                    let size: usize = profile.iter().flatten().map(|part| part.len()).sum();
                    if size > MAX_IMAGE_METADATA_BYTES {
                        return Err(Error::Limit("the image color profile exceeds 1 MiB"));
                    }
                }
                keep = false;
            }
            // Other application data and comments never change the picture.
            0xE3..=0xED | 0xEF | 0xFE => keep = false,
            0xEE => {
                if data.len() != 12 || !data.starts_with(b"Adobe") || data[11] > 1 {
                    return Err(Error::Unsupported("this JPEG uses print colors (CMYK)"));
                }
            }
            0xDB | 0xC4 | 0xDD => {}
            _ => {
                return Err(Error::Unsupported("this JPEG uses a rare coding method"));
            }
        }
        offset = end;
        if marker == 0xDA {
            loop {
                let byte = *bytes
                    .get(offset)
                    .ok_or(Error::Invalid("JPEG missing end marker"))?;
                if byte != 0xFF {
                    offset += 1;
                    continue;
                }
                let start = offset;
                offset += 1;
                while bytes.get(offset) == Some(&0xFF) {
                    offset += 1;
                }
                let next = *bytes
                    .get(offset)
                    .ok_or(Error::Invalid("truncated JPEG entropy marker"))?;
                if next == 0 || (0xD0..=0xD7).contains(&next) {
                    offset += 1;
                } else {
                    offset = start;
                    break;
                }
            }
        }
        if keep {
            clean.extend_from_slice(bytes.get(start..offset).unwrap_or(&[]));
        }
    }
}
