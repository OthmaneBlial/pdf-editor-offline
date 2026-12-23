//! Keep only the outlines a document uses. Glyph numbers do not change.

use skrifa::raw::{TableProvider, types::Tag};
use skrifa::{FontRef, raw::tables::glyf::Glyph};
use std::collections::BTreeSet;

/// Tables a PDF reader needs to draw a TrueType outline.
const KEPT: [&[u8; 4]; 8] = [
    b"cvt ", b"fpgm", b"glyf", b"head", b"hhea", b"hmtx", b"loca", b"maxp",
];

/// A smaller font with the given glyphs, or nothing when the font is unusual.
pub(crate) fn subset(font: &FontRef, used: impl IntoIterator<Item = u16>) -> Option<Vec<u8>> {
    let loca = font.loca(None).ok()?;
    let glyf = font.glyf().ok()?;
    let data = font.table_data(Tag::new(b"glyf"))?;
    let count = font.maxp().ok()?.num_glyphs();
    let mut wanted: Vec<u16> = std::iter::once(0).chain(used).collect();
    let mut kept = BTreeSet::new();
    while let Some(glyph) = wanted.pop() {
        if glyph >= count || !kept.insert(glyph) {
            continue;
        }
        // Accented letters are built from other glyphs.
        if let Ok(Some(Glyph::Composite(glyph))) = loca.get_glyf(glyph.into(), &glyf) {
            wanted.extend(glyph.components().map(|part| part.glyph.to_u16()));
        }
    }
    let mut outlines: Vec<u8> = Vec::new();
    let mut offsets: Vec<u8> = Vec::new();
    for glyph in 0..count {
        offsets.extend_from_slice(&u32::try_from(outlines.len()).ok()?.to_be_bytes());
        if kept.contains(&glyph) {
            let start = loca.get_raw(usize::from(glyph))? as usize;
            let end = loca.get_raw(usize::from(glyph) + 1)? as usize;
            outlines.extend_from_slice(data.as_bytes().get(start..end)?);
            outlines.resize(outlines.len().next_multiple_of(4), 0);
        }
    }
    offsets.extend_from_slice(&u32::try_from(outlines.len()).ok()?.to_be_bytes());
    let mut tables: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
    for name in KEPT.iter().chain([b"prep"].iter()) {
        let table = match *name {
            b"glyf" => std::mem::take(&mut outlines),
            b"loca" => std::mem::take(&mut offsets),
            _ => match font.table_data(Tag::new(name)) {
                Some(table) => table.as_bytes().to_vec(),
                None => continue,
            },
        };
        tables.push((name, table));
    }
    // Glyph places are now written with four bytes.
    let head = &mut tables.iter_mut().find(|(name, _)| *name == b"head")?.1;
    head.get_mut(8..12)?.fill(0);
    head.get_mut(50..52)?.copy_from_slice(&[0, 1]);
    sfnt(&tables)
}

/// A font file from its tables, sorted by name.
pub(crate) fn sfnt(tables: &[(&[u8; 4], Vec<u8>)]) -> Option<Vec<u8>> {
    let number = u16::try_from(tables.len()).ok()?;
    let power = 15 - number.leading_zeros() as u16;
    let mut output = vec![0, 1, 0, 0];
    for value in [number, 16 << power, power, number * 16 - (16 << power)] {
        output.extend_from_slice(&value.to_be_bytes());
    }
    let mut position = 12 + tables.len() * 16;
    for (name, table) in tables {
        output.extend_from_slice(*name);
        output.extend_from_slice(&checksum(table).to_be_bytes());
        output.extend_from_slice(&u32::try_from(position).ok()?.to_be_bytes());
        output.extend_from_slice(&u32::try_from(table.len()).ok()?.to_be_bytes());
        position += table.len().next_multiple_of(4);
    }
    let mut head_at = None;
    for (name, table) in tables {
        if *name == b"head" {
            head_at = Some(output.len());
        }
        output.extend_from_slice(table);
        output.resize(output.len().next_multiple_of(4), 0);
    }
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&output));
    let at = head_at? + 8;
    output
        .get_mut(at..at + 4)?
        .copy_from_slice(&adjustment.to_be_bytes());
    Some(output)
}

fn checksum(table: &[u8]) -> u32 {
    table.chunks(4).fold(0, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::{DrawSettings, pen::ControlBoundsPen};
    use skrifa::{GlyphId, MetadataProvider};

    #[test]
    fn a_subset_draws_the_same_letters_in_a_small_file() {
        for face in pdf_fonts::Face::ALL {
            let font = FontRef::new(face.bytes()).unwrap();
            let glyphs: Vec<u16> = "Àéßw Жλ"
                .chars()
                .map(|c| font.charmap().map(c).unwrap().to_u32() as u16)
                .collect();
            let bytes = subset(&font, glyphs.iter().copied()).unwrap();
            assert!(bytes.len() < 60_000, "{}", bytes.len());
            assert_eq!(checksum(&bytes), 0xB1B0_AFBA);
            let small = FontRef::new(&bytes).unwrap();
            let bounds = |font: &FontRef, glyph: u16| {
                let mut pen = ControlBoundsPen::new();
                font.outline_glyphs()
                    .get(GlyphId::new(glyph.into()))
                    .unwrap()
                    .draw(
                        DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
                        &mut pen,
                    )
                    .unwrap();
                pen.bounding_box()
            };
            for glyph in glyphs {
                assert_eq!(bounds(&font, glyph), bounds(&small, glyph));
            }
            let unused = font.charmap().map('Q').unwrap().to_u32() as u16;
            assert!(bounds(&small, unused).is_none());
        }
    }
}
