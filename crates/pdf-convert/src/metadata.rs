//! The few facts taken from photo metadata: orientation, density and color profile.
//! Everything else (camera, location, comments, previews) is dropped.

use crate::{Error, MAX_IMAGE_METADATA_BYTES, Result};

/// Color profile kept with an image so its colors stay the ones the author saw.
#[derive(Clone)]
pub(crate) struct Profile {
    pub bytes: Vec<u8>,
    pub intent: Option<&'static str>,
}

/// Accept only an ICC profile whose header agrees with its size and the samples.
pub(crate) fn profile(bytes: Vec<u8>, channels: usize) -> Result<Profile> {
    let space: &[u8] = if channels == 1 { b"GRAY" } else { b"RGB " };
    let declared = bytes
        .get(..4)
        .and_then(|size| size.try_into().ok())
        .map(u32::from_be_bytes);
    if bytes.len() < 132
        || bytes.len() > MAX_IMAGE_METADATA_BYTES
        || bytes.get(36..40) != Some(b"acsp")
        || bytes.get(16..20) != Some(space)
        || declared != Some(bytes.len() as u32)
    {
        return Err(Error::Unsupported(
            "the image has a damaged or unusual color profile",
        ));
    }
    Ok(Profile {
        bytes,
        intent: None,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Exif {
    /// EXIF orientation, 1 to 8.
    pub orientation: Option<u8>,
    pub density: Option<f64>,
}

/// Read orientation and density from a TIFF block. A damaged block tells nothing.
pub(crate) fn exif(tiff: &[u8]) -> Exif {
    let mut found = Exif::default();
    let little = match tiff.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return found,
    };
    let short = |at: usize| -> Option<u16> {
        let bytes: [u8; 2] = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let long = |at: usize| -> Option<u32> {
        let bytes: [u8; 4] = tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let Some(directory) = long(4).map(|at| at as usize) else {
        return found;
    };
    let count = short(directory).unwrap_or(0).min(512) as usize;
    let mut unit = 2;
    let mut resolution = None;
    for index in 0..count {
        let Some(entry) = directory.checked_add(2 + index * 12) else {
            break;
        };
        let (Some(tag), Some(kind)) = (short(entry), short(entry + 2)) else {
            break;
        };
        match (tag, kind) {
            (0x0112, 3) => {
                found.orientation = short(entry + 8)
                    .and_then(|value| u8::try_from(value).ok())
                    .filter(|value| (1..=8).contains(value));
            }
            (0x011A, 5) => {
                resolution = long(entry + 8).and_then(|at| {
                    let at = at as usize;
                    let (top, bottom) = (long(at)?, long(at.checked_add(4)?)?);
                    (bottom != 0).then(|| f64::from(top) / f64::from(bottom))
                });
            }
            (0x0128, 3) => unit = short(entry + 8).unwrap_or(2),
            _ => {}
        }
    }
    found.density = resolution.map(|value| if unit == 3 { value * 2.54 } else { value });
    found
}

/// Turn samples upright for an EXIF orientation. Returns the new width and height.
pub(crate) fn upright(
    samples: &[u8],
    (width, height): (usize, usize),
    channels: usize,
    orientation: u8,
) -> (Vec<u8>, usize, usize) {
    let swapped = orientation >= 5;
    let (new_width, new_height) = if swapped {
        (height, width)
    } else {
        (width, height)
    };
    let mut output = Vec::with_capacity(samples.len());
    for y in 0..new_height {
        for x in 0..new_width {
            let (from_x, from_y) = match orientation {
                2 => (width - 1 - x, y),
                3 => (width - 1 - x, height - 1 - y),
                4 => (x, height - 1 - y),
                5 => (y, x),
                6 => (y, height - 1 - x),
                7 => (width - 1 - y, height - 1 - x),
                8 => (width - 1 - y, x),
                _ => (x, y),
            };
            let start = (from_y * width + from_x) * channels;
            output.extend_from_slice(samples.get(start..start + channels).unwrap_or(&[]));
        }
    }
    (output, new_width, new_height)
}

/// Image matrix showing stored samples upright in a `width` by `height` frame.
pub(crate) fn matrix(orientation: u8, width: f64, height: f64) -> [f64; 6] {
    match orientation {
        2 => [-width, 0.0, 0.0, height, width, 0.0],
        3 => [-width, 0.0, 0.0, -height, width, height],
        4 => [width, 0.0, 0.0, -height, 0.0, height],
        5 => [0.0, -height, -width, 0.0, width, height],
        6 => [0.0, -height, width, 0.0, 0.0, height],
        7 => [0.0, height, width, 0.0, 0.0, 0.0],
        8 => [0.0, height, -width, 0.0, width, 0.0],
        _ => [width, 0.0, 0.0, height, 0.0, 0.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The matrix and the sample turn must describe the same upright picture.
    #[test]
    fn matrices_agree_with_turned_samples() {
        let (width, height) = (3usize, 2usize);
        let samples: Vec<u8> = (0..6).collect();
        for orientation in 1..=8 {
            let (turned, new_width, new_height) =
                upright(&samples, (width, height), 1, orientation);
            let [a, b, c, d, e, f] = matrix(orientation, new_width as f64, new_height as f64);
            for row in 0..height {
                for column in 0..width {
                    let u = (column as f64 + 0.5) / width as f64;
                    let v = 1.0 - (row as f64 + 0.5) / height as f64;
                    let x = a * u + c * v + e;
                    let y = new_height as f64 - (b * u + d * v + f);
                    assert_eq!(
                        turned[y as usize * new_width + x as usize],
                        samples[row * width + column],
                        "orientation {orientation}"
                    );
                }
            }
        }
    }

    #[test]
    fn exif_reads_both_byte_orders_and_survives_damage() {
        let little = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        assert_eq!(exif(little).orientation, Some(6));
        let big = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x08\0\0\0\0\0\0";
        assert_eq!(exif(big).orientation, Some(8));
        for end in 0..little.len() {
            let _ = exif(&little[..end]);
        }
        assert_eq!(exif(b"II*\0\xff\xff\xff\xff"), Exif::default());
    }
}
