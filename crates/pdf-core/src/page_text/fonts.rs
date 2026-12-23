//! Fonts of a page, decoded by the renderer itself.

use crate::{Error, Result};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
pub use pdf_fonts::Family;
use std::collections::{BTreeMap, BTreeSet, HashMap};

const MAX_FONT_OBJECTS: usize = 5_000;

/// What one character code means in a font.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CodeInfo {
    pub code: u32,
    pub length: u8,
    /// Movement for one unit of font size.
    pub width: f64,
    pub vertical: bool,
    pub text: Option<String>,
    pub inked: bool,
}

/// A font as the page names it.
pub(crate) struct PageFont {
    pub object: Object,
    pub name: String,
    pub composite: bool,
    pub bold: bool,
    pub italic: bool,
    pub family: Family,
    /// Characters seen on this page with the code that shows them.
    pub seen: HashMap<String, CodeInfo>,
}

pub(crate) fn resolve<'a>(document: &'a Document, object: &'a Object) -> Option<&'a Object> {
    document.dereference(object).ok().map(|(_, value)| value)
}

fn entry<'a>(document: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    resolve(document, dict.get(key).ok()?)
}

impl PageFont {
    pub fn new(document: &Document, object: &Object) -> Option<Self> {
        let dict = resolve(document, object)?.as_dict().ok()?;
        let composite = entry(document, dict, b"Subtype").and_then(|value| value.as_name().ok())
            == Some(b"Type0");
        let descendant = entry(document, dict, b"DescendantFonts")
            .and_then(|value| value.as_array().ok())
            .and_then(|list| resolve(document, list.first()?))
            .and_then(|value| value.as_dict().ok());
        let raw = entry(document, dict, b"BaseFont")
            .and_then(|value| value.as_name().ok())
            .unwrap_or(b"");
        let name = String::from_utf8_lossy(raw).into_owned();
        let name = match name.split_once('+') {
            Some((prefix, rest)) if prefix.len() == 6 => rest.to_owned(),
            _ => name,
        };
        let descriptor = descendant
            .and_then(|dict| entry(document, dict, b"FontDescriptor"))
            .or_else(|| entry(document, dict, b"FontDescriptor"))
            .and_then(|value| value.as_dict().ok());
        let number = |key: &[u8]| {
            descriptor
                .and_then(|dict| entry(document, dict, key))
                .and_then(|value| value.as_float().ok())
                .unwrap_or(0.0)
        };
        let flags = descriptor
            .and_then(|dict| entry(document, dict, b"Flags"))
            .and_then(|value| value.as_i64().ok())
            .unwrap_or(0);
        let lower = name.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        let family = if flags & 1 != 0 || has(&["courier", "mono", "consol", "typewriter", "cmtt"])
        {
            Family::Mono
        } else if has(&["sans", "helvet", "arial", "calibri", "verdana", "roboto"]) {
            Family::Sans
        } else if flags & 2 != 0
            || has(&[
                "times", "serif", "roman", "georgia", "garamond", "cambria", "cmr", "cmb",
                "minion", "palatino", "bookman", "century",
            ])
        {
            Family::Serif
        } else {
            Family::Sans
        };
        Some(Self {
            object: object.clone(),
            bold: number(b"FontWeight") >= 600.0
                || flags & (1 << 18) != 0
                || has(&["bold", "black", "heavy", "semibold", "demi", "cmbx"]),
            italic: number(b"ItalicAngle") != 0.0
                || flags & (1 << 6) != 0
                || has(&["italic", "oblique", "cmti"]),
            family,
            name,
            composite,
            seen: HashMap::new(),
        })
    }

    /// Codes that could show a character, best first.
    pub fn candidates(&self, document: &Document, text: &str) -> Vec<Vec<u8>> {
        let Some(dict) = resolve(document, &self.object).and_then(|value| value.as_dict().ok())
        else {
            return Vec::new();
        };
        if !self.composite {
            // Few enough to try them all.
            return (0..=255u8).map(|code| vec![code]).collect();
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut map = Dictionary::new();
        map.set("Type", "Font");
        let Some(object) = dict.get(b"ToUnicode").ok() else {
            return Vec::new();
        };
        map.set("ToUnicode", object.clone());
        let Ok(lopdf::Encoding::UnicodeMapEncoding(map)) =
            map.get_font_encoding_with_limit(document, crate::MAX_STREAM_BYTES)
        else {
            return Vec::new();
        };
        map.get_source_codes_for_unicode(&units)
            .unwrap_or(&[])
            .iter()
            .take(8)
            .filter_map(|entry| {
                let bytes = entry.source_code.to_be_bytes();
                let length = usize::from(entry.code_len);
                bytes.get(4usize.checked_sub(length)?..).map(<[u8]>::to_vec)
            })
            .collect()
    }
}

/// Copy an object with everything it refers to into another document.
fn copy_closure(from: &Document, object: &Object, to: &mut Document) -> Result<Object> {
    fn rewrite(
        object: &Object,
        known: &mut BTreeMap<ObjectId, ObjectId>,
        pending: &mut Vec<ObjectId>,
        to: &mut Document,
        depth: usize,
    ) -> Result<Object> {
        if depth > 64 {
            return Err(Error::Limit("a font is nested too deeply"));
        }
        let mut dictionary = |dict: &Dictionary| -> Result<Dictionary> {
            let mut output = Dictionary::new();
            for (key, value) in dict.iter() {
                output.set(key.clone(), rewrite(value, known, pending, to, depth + 1)?);
            }
            Ok(output)
        };
        Ok(match object {
            Object::Reference(id) => Object::Reference(match known.get(id) {
                Some(id) => *id,
                None => {
                    if known.len() >= MAX_FONT_OBJECTS {
                        return Err(Error::Limit("a font uses too many objects"));
                    }
                    let new = to.new_object_id();
                    known.insert(*id, new);
                    pending.push(*id);
                    new
                }
            }),
            Object::Dictionary(dict) => Object::Dictionary(dictionary(dict)?),
            Object::Stream(stream) => {
                let mut copy = stream.clone();
                copy.dict = dictionary(&stream.dict)?;
                Object::Stream(copy)
            }
            Object::Array(items) => Object::Array(
                items
                    .iter()
                    .map(|item| rewrite(item, known, pending, to, depth + 1))
                    .collect::<Result<_>>()?,
            ),
            other => other.clone(),
        })
    }
    let mut known = BTreeMap::new();
    let mut pending = Vec::new();
    let output = rewrite(object, &mut known, &mut pending, to, 0)?;
    let mut done = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !done.insert(id) {
            continue;
        }
        let copy = match from.get_object(id) {
            Ok(value) => rewrite(value, &mut known, &mut pending, to, 0)?,
            Err(_) => Object::Null,
        };
        if let Some(new) = known.get(&id) {
            to.objects.insert(*new, copy);
        }
    }
    Ok(output)
}

/// Ask the renderer what each string shows in a font. One list per string.
pub(crate) fn probe(
    document: &Document,
    font: &Object,
    strings: &[Vec<u8>],
) -> Result<Vec<Vec<CodeInfo>>> {
    let mut sheet = Document::with_version("1.7");
    let pages = sheet.new_object_id();
    let mut font = copy_closure(document, font, &mut sheet)?;
    if let Object::Dictionary(dict) = &mut font {
        dict.remove(b"Parent");
    }
    let mut content = b"BT /F 1 Tf ".to_vec();
    for bytes in strings {
        content.push(b'<');
        for byte in bytes {
            content.extend_from_slice(format!("{byte:02X}").as_bytes());
        }
        content.extend_from_slice(b"> Tj ");
    }
    content.extend_from_slice(b"ET");
    let content = sheet.add_object(Stream::new(Dictionary::new(), content));
    let page = sheet.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => content,
        "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
        "Resources" => dictionary! {"Font" => dictionary! {"F" => font}},
    });
    sheet.objects.insert(
        pages,
        dictionary! {"Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1}.into(),
    );
    let catalog = sheet.add_object(dictionary! {"Type" => "Catalog", "Pages" => pages});
    sheet.trailer.set("Root", catalog);
    let bytes = crate::save::serialize_bounded(&sheet, crate::MAX_INPUT_BYTES)?;
    let shown = pdf_render::shown_glyphs(&bytes, 0)
        .map_err(|_| Error::Refused("this font could not be read"))?;
    let mut shown = shown.into_iter();
    strings
        .iter()
        .map(|bytes| {
            let mut left = bytes.len();
            let mut output = Vec::new();
            while left > 0 {
                let glyph = shown
                    .next()
                    .filter(|glyph| (1..=left).contains(&usize::from(glyph.code_length)))
                    .ok_or(Error::Refused("this font could not be read"))?;
                left -= usize::from(glyph.code_length);
                let [x, y] = glyph.advance;
                output.push(CodeInfo {
                    code: glyph.code,
                    length: glyph.code_length,
                    width: x,
                    vertical: y.abs() > 1e-9,
                    text: glyph.text.filter(|text| !text.is_empty()),
                    inked: glyph.inked,
                });
            }
            Ok(output)
        })
        .collect()
}
