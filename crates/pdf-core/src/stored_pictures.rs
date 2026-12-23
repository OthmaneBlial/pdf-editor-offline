//! Pictures as the file stores them, for storing them again in fewer bytes.

use crate::{Error, MAX_STREAM_BYTES, PdfDocument, Result};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::BTreeSet;

/// A picture with ordinary gray or RGB samples of eight bits.
pub struct StoredPicture {
    pub width: u32,
    pub height: u32,
    /// One for gray, three for RGB.
    pub components: u8,
    /// Whether `data` is a JPEG. Otherwise it holds the samples, row by row.
    pub jpeg: bool,
    /// What the file says about the colors of a JPEG: true for YCbCr, false for RGB.
    pub ycbcr: Option<bool>,
    pub data: Vec<u8>,
    /// Bytes the picture takes in the file.
    pub stored: usize,
}

fn resolved<'a>(document: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let value = dict.get(key).ok()?;
    document.dereference(value).ok().map(|(_, value)| value)
}

/// Gray or RGB, also when a profile or a calibration describes the exact colors.
fn components(document: &Document, dict: &Dictionary) -> Option<u8> {
    let space = resolved(document, dict, b"ColorSpace")?;
    let (name, rest) = match space {
        Object::Name(name) => (name.as_slice(), &[][..]),
        Object::Array(parts) => (parts.first()?.as_name().ok()?, &parts[1..]),
        _ => return None,
    };
    match name {
        b"DeviceGray" | b"CalGray" => Some(1),
        b"DeviceRGB" | b"CalRGB" => Some(3),
        b"ICCBased" => {
            let (_, profile) = document.dereference(rest.first()?).ok()?;
            let profile = profile.as_stream().ok()?;
            let bytes = profile
                .decompressed_content_with_limit(MAX_STREAM_BYTES)
                .or_else(|_| Ok::<_, lopdf::Error>(profile.content.clone()))
                .ok()?;
            // Lab profiles have three components too.
            match (
                resolved(document, &profile.dict, b"N")?.as_i64().ok()?,
                bytes.get(16..20)?,
            ) {
                (1, b"GRAY") => Some(1),
                (3, b"RGB ") => Some(3),
                _ => None,
            }
        }
        _ => None,
    }
}

impl PdfDocument {
    /// Pictures that can be stored as a JPEG without changing anything but their detail.
    /// Masks, color keys, special colors and other bit depths are left out.
    pub fn storable_pictures(&self) -> Vec<ObjectId> {
        let mut masks = BTreeSet::new();
        for object in self.document.objects.values() {
            if let Ok(stream) = object.as_stream() {
                for key in [b"SMask".as_slice(), b"Mask"] {
                    masks.extend(stream.dict.get(key).and_then(Object::as_reference).ok());
                }
            }
        }
        self.document
            .objects
            .keys()
            .filter(|id| !masks.contains(id) && self.picture_shape(**id).is_some())
            .copied()
            .collect()
    }

    /// Width, height, components and whether the picture is a JPEG.
    fn picture_shape(&self, id: ObjectId) -> Option<(u32, u32, u8, bool)> {
        let document = &self.document;
        let stream = document.objects.get(&id)?.as_stream().ok()?;
        let dict = &stream.dict;
        let get = |key: &[u8]| resolved(document, dict, key);
        let size = |key: &[u8]| {
            u32::try_from(get(key)?.as_i64().ok()?)
                .ok()
                .filter(|v| *v > 0)
        };
        if get(b"Subtype")?.as_name().ok()? != b"Image"
            || get(b"BitsPerComponent")?.as_i64().ok()? != 8
            || get(b"ImageMask").is_some_and(|value| !matches!(value.as_bool(), Ok(false)))
            || dict.has(b"Decode")
            || dict.has(b"Alternates")
            || dict.has(b"F")
            // A color key needs exact colors.
            || get(b"Mask").is_some_and(|mask| mask.as_stream().is_err())
        {
            return None;
        }
        // Colors mixed with a matte need a mask of the same size.
        if let Some(mask) = get(b"SMask")
            && mask.as_stream().ok()?.dict.has(b"Matte")
        {
            return None;
        }
        let filter = match get(b"Filter") {
            None => None,
            Some(Object::Name(name)) => Some(name.as_slice()),
            Some(Object::Array(names)) => match names.as_slice() {
                [] => None,
                [one] => Some(document.dereference(one).ok()?.1.as_name().ok()?),
                _ => return None,
            },
            Some(_) => return None,
        };
        let jpeg = match filter {
            None | Some(b"FlateDecode") => false,
            Some(b"DCTDecode") => true,
            _ => return None,
        };
        Some((
            size(b"Width")?,
            size(b"Height")?,
            components(document, dict)?,
            jpeg,
        ))
    }

    pub fn stored_picture(&self, id: ObjectId) -> Option<StoredPicture> {
        let (width, height, components, jpeg) = self.picture_shape(id)?;
        let stream = self.document.objects.get(&id)?.as_stream().ok()?;
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(usize::from(components))
            .filter(|bytes| *bytes <= crate::MAX_INPUT_BYTES)?;
        let data = if jpeg || !stream.dict.has(b"Filter") {
            stream.content.clone()
        } else {
            stream
                .decompressed_content_with_limit(expected.checked_add(1)?)
                .ok()?
        };
        let ycbcr = match resolved(&self.document, &stream.dict, b"DecodeParms") {
            Some(Object::Array(parts)) => match parts.first() {
                Some(part) => self.document.dereference(part).ok().map(|(_, part)| part),
                None => None,
            },
            parameters => parameters,
        }
        .and_then(|parameters| parameters.as_dict().ok())
        .and_then(|parameters| resolved(&self.document, parameters, b"ColorTransform"))
        .and_then(|transform| transform.as_i64().ok())
        .map(|transform| transform != 0);
        (jpeg || data.len() == expected).then_some(StoredPicture {
            width,
            height,
            components,
            jpeg,
            ycbcr,
            data,
            stored: stream.content.len(),
        })
    }

    /// Put a JPEG with the same components in place of a picture. Its colors, its mask
    /// and every place that shows it stay.
    pub fn store_picture(
        &mut self,
        id: ObjectId,
        width: u32,
        height: u32,
        jpeg: Vec<u8>,
    ) -> Result<()> {
        self.ensure_editable()?;
        if self.picture_shape(id).is_none() || width == 0 || height == 0 {
            return Err(Error::Refused("this picture cannot be stored again"));
        }
        let stream = self.document.get_object_mut(id)?.as_stream_mut()?;
        stream.dict.remove(b"DecodeParms");
        stream.dict.set("Filter", "DCTDecode");
        stream.dict.set("Width", i64::from(width));
        stream.dict.set("Height", i64::from(height));
        stream.set_content(jpeg);
        stream.allows_compression = false;
        Ok(())
    }

    /// Whether a page uses a larger unit than a point.
    pub fn has_page_units(&self) -> bool {
        self.pages.iter().any(|id| {
            self.document
                .get_dictionary(*id)
                .is_ok_and(|page| page.has(b"UserUnit"))
        })
    }
}
