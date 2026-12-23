//! Words that can be found, selected and copied but are never painted.
//! They lie over a picture of a page, such as a scan.

use crate::forms::sfnt;
use crate::{Error, MAX_STREAM_BYTES, PdfDocument, Result, structure};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Words laid over one page.
pub const MAX_PAGE_WORDS: usize = 60_000;
/// UTF-8 bytes in one word.
pub const MAX_WORD_BYTES: usize = 1024;
/// Every letter is half as wide as the text is high; words are stretched to their box.
const ADVANCE: f64 = 0.5;
const DESCENT: f64 = 0.2;

/// A word and its box in unrotated page points: bottom left, bottom right, top right and
/// top left, seen along the word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageWord {
    pub text: String,
    pub quad: [[f64; 2]; 4],
}

/// The words of one page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordLayer {
    pub page: u32,
    pub words: Vec<PageWord>,
}

/// Letters used so far, each with its own code.
#[derive(Default)]
pub(crate) struct Letters(BTreeMap<char, u16>);

impl Letters {
    fn code(&mut self, letter: char) -> Result<u16> {
        let next = u16::try_from(self.0.len() + 1)
            .map_err(|_| Error::Limit("a text layer can use 65,535 different letters"))?;
        Ok(*self.0.entry(letter).or_insert(next))
    }

    /// Page operators for words, in a font called `/Words`.
    pub(crate) fn paint(&mut self, words: &[PageWord]) -> Result<Vec<u8>> {
        if words.len() > MAX_PAGE_WORDS {
            return Err(Error::Limit(
                "a page can have 60,000 words in its text layer",
            ));
        }
        let failed = |_| Error::Invalid("text layer formatting");
        let mut output = String::from("q\nBT\n3 Tr\n0 Tc\n0 Tw\n0 Ts\n");
        for word in words {
            if word.text.len() > MAX_WORD_BYTES
                || word
                    .quad
                    .iter()
                    .flatten()
                    .any(|value| !value.is_finite() || value.abs() > 1.0e6)
            {
                return Err(Error::Invalid("a word of the text layer is not valid"));
            }
            let [start, end, _, top] = word.quad;
            let along = [end[0] - start[0], end[1] - start[1]];
            let up = [top[0] - start[0], top[1] - start[1]];
            let (width, height) = (along[0].hypot(along[1]), up[0].hypot(up[1]));
            let letters = word.text.chars().filter(|letter| !letter.is_control());
            let count = letters.clone().count();
            if count == 0 || width < 0.01 || height < 0.01 {
                continue;
            }
            let stretch = width / (count as f64 * ADVANCE * height) * 100.0;
            let base = [start[0] + up[0] * DESCENT, start[1] + up[1] * DESCENT];
            write!(
                output,
                "/Words {height:.4} Tf {stretch:.4} Tz {:.6} {:.6} {:.6} {:.6} {:.4} {:.4} Tm <",
                along[0] / width,
                along[1] / width,
                up[0] / height,
                up[1] / height,
                base[0],
                base[1],
            )
            .map_err(failed)?;
            for letter in letters {
                write!(output, "{:04X}", self.code(letter)?).map_err(failed)?;
            }
            output.push_str("> Tj\n");
            if output.len() > MAX_STREAM_BYTES {
                return Err(Error::Limit("the text layer exceeds 32 MiB"));
            }
        }
        output.push_str("ET\nQ\n");
        Ok(output.into_bytes())
    }

    /// A small font with one empty shape for all letters.
    pub(crate) fn embed(&self, document: &mut Document) -> Result<ObjectId> {
        let failed = |_| Error::Invalid("text layer formatting");
        let mut sorted = self.0.iter().collect::<Vec<_>>();
        sorted.sort_by_key(|(_, code)| **code);
        let mut unicode = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Words def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        for chunk in sorted.chunks(100) {
            writeln!(unicode, "{} beginbfchar", chunk.len()).map_err(failed)?;
            for (letter, code) in chunk {
                write!(unicode, "<{code:04X}> <").map_err(failed)?;
                for unit in letter.encode_utf16(&mut [0; 2]) {
                    write!(unicode, "{unit:04X}").map_err(failed)?;
                }
                unicode.push_str(">\n");
            }
            unicode.push_str("endbfchar\n");
        }
        unicode.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        let mut shapes = vec![0, 0];
        shapes.extend([0, 1].repeat(self.0.len()));
        let program = empty_font().ok_or(Error::Invalid("text layer font"))?;
        let length = program.len() as i64;
        let program = document.add_object(Stream::new(dictionary! {"Length1" => length}, program));
        let unicode = document.add_object(Stream::new(Dictionary::new(), unicode.into_bytes()));
        let shapes = document.add_object(Stream::new(Dictionary::new(), shapes));
        let descriptor = document.add_object(dictionary! {
            "Type" => "FontDescriptor", "FontName" => "Words", "Flags" => 4,
            "FontBBox" => vec![0.into(), (-200).into(), 500.into(), 800.into()],
            "ItalicAngle" => 0, "Ascent" => 800, "Descent" => -200, "CapHeight" => 700,
            "StemV" => 80, "FontFile2" => program,
        });
        let descendant = document.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => "Words",
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"),
                "Ordering" => Object::string_literal("Identity"), "Supplement" => 0,
            },
            "FontDescriptor" => descriptor, "CIDToGIDMap" => shapes, "DW" => 500,
        });
        Ok(document.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "Words",
            "Encoding" => "Identity-H", "DescendantFonts" => vec![descendant.into()],
            "ToUnicode" => unicode,
        }))
    }
}

/// A TrueType program with two empty glyphs, 500 units wide and 1000 to the em.
fn empty_font() -> Option<Vec<u8>> {
    let words = |values: &[i16]| {
        values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect::<Vec<_>>()
    };
    let mut head = words(&[1, 0, 1, 0, 0, 0, 0x5F0F, 0x3CF5, 0, 1000]);
    head.extend([0; 16]);
    head.extend(words(&[0, -200, 500, 800, 0, 8, 2, 0, 0]));
    let mut widths = words(&[1, 0, 800, -200, 0, 500]);
    widths.extend([0; 22]);
    widths.extend(words(&[1]));
    let mut limits = words(&[1, 0, 2]);
    limits.extend([0; 26]);
    sfnt(&[
        (b"glyf", vec![0; 4]),
        (b"head", head),
        (b"hhea", widths),
        (b"hmtx", words(&[500, 0, 0])),
        (b"loca", vec![0; 6]),
        (b"maxp", limits),
    ])
}

impl PdfDocument {
    /// Lay words over pages without painting them, so that a scan can be searched.
    pub fn add_words(&mut self, layers: &[WordLayer]) -> Result<usize> {
        self.ensure_editable()?;
        let pages = layers.iter().map(|layer| layer.page).collect::<Vec<_>>();
        self.validate_selection(&pages)?;
        let mut letters = Letters::default();
        let mut paints = Vec::with_capacity(layers.len());
        let mut total = 0usize;
        for layer in layers {
            let paint = letters.paint(&layer.words)?;
            total = total.saturating_add(paint.len());
            if total > MAX_STREAM_BYTES {
                return Err(Error::Limit("the text layers exceed 32 MiB"));
            }
            paints.push(paint);
        }
        let count = layers.iter().map(|layer| layer.words.len()).sum();
        if count == 0 {
            return Err(Error::Refused("there are no words to add"));
        }
        let mut candidate = self.clone();
        crate::require_pdf_1_4(&mut candidate.document);
        let font = letters.embed(&mut candidate.document)?;
        for (layer, paint) in layers.iter().zip(paints) {
            let id = self.pages[layer.page as usize - 1];
            // The words sit in a form of their own, away from the names of the page.
            let bounds = structure::page_box(&self.document, id, b"MediaBox")?;
            let form = candidate.document.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Form",
                    "BBox" => bounds.map(Object::Real).to_vec(),
                    "Resources" => dictionary! {"Font" => dictionary! {"Words" => font}},
                },
                paint,
            ));
            candidate.draw_form(id, form)?;
        }
        let rebuilt = Self::from_document(candidate.document, false)?;
        if rebuilt.info()?.pages != self.info()?.pages {
            return Err(Error::Verification("the text layer changed the pages"));
        }
        rebuilt.verified_bytes()?;
        *self = rebuilt;
        Ok(count)
    }
}
