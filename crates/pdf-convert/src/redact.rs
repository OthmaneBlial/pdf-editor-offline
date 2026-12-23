//! Remove areas of pages for good. A page with such an area becomes one picture with the
//! areas painted over, so there is nothing left under them to uncover.

use crate::{PictureFormat, encode_picture};
use pdf_core::{Error, PagePicture, PagePixels, PageWord, PdfDocument, Result, SanitizationReport};
use pdf_render::{LayoutGlyph, PageLayout};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Areas in one request.
pub const MAX_AREAS: usize = 5_000;
/// Phrases in one search.
pub const MAX_PHRASES: usize = 100;
/// UTF-8 bytes in one phrase.
pub const MAX_PHRASE_BYTES: usize = 1024;
/// Letters are kept when an area covers less than this share of them.
const TOUCH: f64 = 0.1;
/// The finished copy is written with rounded numbers.
const CHECKED: f64 = 0.15;

/// An upright box in unrotated page points: left, bottom, right and top.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub page: u32,
    pub rectangle: [f64; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaRedaction {
    pub areas: Vec<Area>,
    /// Dots per inch of the new page pictures.
    pub dpi: u16,
    /// Keep the other words of the page searchable.
    pub searchable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaRedactionReport {
    pub areas: usize,
    /// Pages which are pictures now.
    pub pages: Vec<u32>,
    pub letters_removed: usize,
    pub words_kept: usize,
    pub fields_removed: usize,
    pub marks_removed: usize,
    pub links_removed: usize,
    /// Bookmarks whose title still holds a removed line of text.
    pub bookmarks_to_check: usize,
    pub cleanup: SanitizationReport,
}

/// What to look for.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct AreaSearch {
    pub phrases: Vec<String>,
    pub match_case: bool,
    pub emails: bool,
    /// Phone, account and card numbers: eight digits or more in one line.
    pub numbers: bool,
}

impl std::fmt::Debug for AreaSearch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AreaSearch({} phrases)", self.phrases.len())
    }
}

impl AreaSearch {
    pub fn validate(&self) -> Result<()> {
        if self.phrases.is_empty() && !self.emails && !self.numbers {
            return Err(Error::Invalid("nothing to look for"));
        }
        if self.phrases.len() > MAX_PHRASES
            || self
                .phrases
                .iter()
                .any(|phrase| phrase.len() > MAX_PHRASE_BYTES)
        {
            return Err(Error::Limit(
                "a search takes up to 100 phrases of 1,024 bytes",
            ));
        }
        if self.phrases.iter().any(|phrase| phrase.trim().is_empty()) {
            return Err(Error::Invalid("a phrase is empty"));
        }
        Ok(())
    }
}

/// Boxes around everything that matches on one page.
pub fn find_areas(bytes: &[u8], page: u32, search: &AreaSearch) -> Result<Vec<Area>> {
    search.validate()?;
    let index = (page as usize)
        .checked_sub(1)
        .ok_or(Error::Invalid("page numbers start at 1"))?;
    let layout = pdf_render::page_layout(bytes, index).map_err(render)?;
    if layout.truncated {
        return Err(Error::Limit(
            "this page has too many letters to search it completely",
        ));
    }
    let mut found = Vec::new();
    for phrase in &search.phrases {
        found.extend(matches(&layout, phrase, search.match_case));
    }
    if search.emails {
        found.extend(emails(&layout));
    }
    if search.numbers {
        found.extend(numbers(&layout));
    }
    let mut areas = Vec::new();
    for quad in found.into_iter().flat_map(|range| layout.quads(range)) {
        let area = Area {
            page,
            rectangle: bounds(&quad),
        };
        if !areas.contains(&area) {
            areas.push(area);
        }
    }
    Ok(areas)
}

/// How two letters of a page follow each other.
#[derive(Clone, Copy, PartialEq)]
enum Gap {
    None,
    Space,
    /// A word goes on in the next line after a hyphen.
    Hyphen,
}

struct Letter {
    value: char,
    glyph: usize,
    before: Gap,
}

/// Letters as they are compared: without joined forms, in lower case unless case matters.
fn letters(text: &str, match_case: bool) -> Vec<char> {
    let mut output = Vec::new();
    for value in text.chars() {
        let joined = match value {
            '\u{fb00}' => "ff",
            '\u{fb01}' => "fi",
            '\u{fb02}' => "fl",
            '\u{fb03}' => "ffi",
            '\u{fb04}' => "ffl",
            '\u{fb05}' | '\u{fb06}' => "st",
            '\u{ad}' => continue,
            '\u{2019}' => "'",
            _ => {
                if match_case {
                    output.push(value);
                } else {
                    output.extend(value.to_lowercase());
                }
                continue;
            }
        };
        output.extend(joined.chars());
    }
    output
}

fn page_letters(layout: &PageLayout, match_case: bool, join: bool) -> Vec<Letter> {
    let glyphs = &layout.glyphs;
    let mut output = Vec::with_capacity(glyphs.len());
    let mut gap = Gap::None;
    for (index, glyph) in glyphs.iter().enumerate() {
        if index > 0 && glyphs[index - 1].line != glyph.line && gap == Gap::None {
            gap = Gap::Space;
        }
        if glyph.text.trim().is_empty() {
            if gap == Gap::None {
                gap = Gap::Space;
            }
            continue;
        }
        let ends_line = glyphs[index + 1..]
            .iter()
            .find(|next| !next.text.trim().is_empty())
            .is_some_and(|next| next.line != glyph.line);
        if ends_line && join && ["-", "\u{ad}", "\u{2010}"].contains(&glyph.text.trim()) {
            gap = Gap::Hyphen;
            continue;
        }
        for value in letters(glyph.text.trim(), match_case) {
            output.push(Letter {
                value,
                glyph: index,
                before: gap,
            });
            gap = Gap::None;
        }
    }
    output
}

/// Every place that reads like the phrase: also with spaced letters, and with a word that is
/// broken at the end of a line. Too many boxes can be removed again, a missed one is a leak.
fn matches(layout: &PageLayout, phrase: &str, match_case: bool) -> Vec<std::ops::Range<usize>> {
    let mut needle = Vec::new();
    for word in phrase.split_whitespace() {
        for (index, value) in letters(word, match_case).into_iter().enumerate() {
            needle.push((value, index == 0));
        }
    }
    let inner = needle.iter().filter(|(_, first)| !first).count();
    let mut found = Vec::new();
    for join in [true, false] {
        let page = page_letters(layout, match_case, join);
        let mut start = 0;
        while !needle.is_empty() && start + needle.len() <= page.len() {
            let part = &page[start..start + needle.len()];
            let same = part.iter().zip(&needle).all(|(a, b)| a.value == b.0);
            let spaced = part
                .iter()
                .zip(&needle)
                .filter(|(letter, (_, first))| !first && letter.before == Gap::Space)
                .count();
            if same && (spaced == 0 || spaced == inner && needle.len() > 3) {
                let range = part[0].glyph..part[part.len() - 1].glyph + 1;
                if !found.contains(&range) {
                    found.push(range);
                }
                if found.len() > MAX_AREAS {
                    return found;
                }
                start += needle.len();
            } else {
                start += 1;
            }
        }
    }
    found
}

fn render(error: pdf_render::RenderError) -> Error {
    match error {
        pdf_render::RenderError::OutputTooLarge => {
            Error::Limit("a page is too large for this resolution; choose a lower one")
        }
        _ => Error::Invalid("a page could not be drawn"),
    }
}

/// Runs of letters on one line for which `inside` holds.
fn runs(
    glyphs: &[LayoutGlyph],
    inside: impl Fn(&LayoutGlyph) -> bool,
) -> Vec<std::ops::Range<usize>> {
    let mut runs = Vec::new();
    let mut start = None;
    for (index, glyph) in glyphs.iter().enumerate() {
        let broken = index > 0 && glyphs[index - 1].line != glyph.line;
        if (broken || !inside(glyph))
            && let Some(from) = start.take()
        {
            runs.push(from..index);
        }
        if inside(glyph) && start.is_none() {
            start = Some(index);
        }
    }
    if let Some(from) = start {
        runs.push(from..glyphs.len());
    }
    runs
}

fn emails(layout: &PageLayout) -> Vec<std::ops::Range<usize>> {
    let part = |glyph: &LayoutGlyph| {
        !glyph.text.is_empty()
            && glyph
                .text
                .chars()
                .all(|c| c.is_alphanumeric() || "@._%+-".contains(c))
    };
    runs(&layout.glyphs, part)
        .into_iter()
        .filter(|range| {
            let text = layout.words(range.clone());
            text.trim_matches(['.', '-'])
                .split_once('@')
                .is_some_and(|(name, place)| {
                    !name.is_empty()
                        && place
                            .rsplit_once('.')
                            .is_some_and(|(host, end)| !host.is_empty() && end.chars().count() > 1)
                })
        })
        .collect()
}

fn numbers(layout: &PageLayout) -> Vec<std::ops::Range<usize>> {
    let digit = |glyph: &LayoutGlyph| glyph.text.chars().any(|c| c.is_ascii_digit());
    let part = |glyph: &LayoutGlyph| {
        digit(glyph)
            || !glyph.text.is_empty()
                && glyph
                    .text
                    .chars()
                    .all(|c| " \u{a0}\u{202f}+-–./()".contains(c))
    };
    runs(&layout.glyphs, part)
        .into_iter()
        .filter_map(|range| {
            let glyphs = &layout.glyphs[range.clone()];
            let digits = glyphs.iter().filter(|glyph| digit(glyph)).count();
            // Dots in a table of contents are no part of a number.
            let first = glyphs
                .iter()
                .position(|glyph| digit(glyph) || glyph.text == "+")?;
            let last = glyphs.iter().rposition(digit)?;
            (digits >= 8).then_some(range.start + first..range.start + last + 1)
        })
        .filter(|range| {
            let text = layout.words(range.clone());
            !text.contains("..") && !text.contains("   ")
        })
        .collect()
}

/// The upright box around a turned one.
pub fn bounds(quad: &[[f32; 2]; 4]) -> [f64; 4] {
    quad.iter().fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[x0, y0, x1, y1], [x, y]| {
            let (x, y) = (f64::from(*x), f64::from(*y));
            [x0.min(x), y0.min(y), x1.max(x), y1.max(y)]
        },
    )
}

/// Whether an area covers a letter by more than a hair.
fn covers(area: &[f64; 4], glyph: &LayoutGlyph, touch: f64) -> bool {
    let [x0, y0, x1, y1] = bounds(&glyph.quad);
    let share = |from: f64, to: f64, low: f64, high: f64| {
        let size = to - from;
        if size <= 0.0 {
            f64::from(from >= low && from <= high)
        } else {
            (to.min(high) - from.max(low)) / size
        }
    };
    share(x0, x1, area[0], area[2]) > touch && share(y0, y1, area[1], area[3]) > touch
}

/// What an area takes away from a page and what stays.
#[derive(Default)]
struct Split {
    /// Each letter on its own, so that it stays exactly where it was.
    kept: Vec<PageWord>,
    words: usize,
    /// Text of the covered lines.
    lines: Vec<String>,
    removed: usize,
}

fn split(layout: &PageLayout, areas: &[[f64; 4]], touch: f64) -> Split {
    let mut split = Split::default();
    let mut lines = BTreeMap::<u32, String>::new();
    let mut word = None;
    for glyph in &layout.glyphs {
        let blank = glyph.text.trim().is_empty();
        if areas.iter().any(|area| covers(area, glyph, touch)) {
            lines.entry(glyph.line).or_default().push_str(&glyph.text);
            split.removed += usize::from(!blank);
            word = None;
        } else if blank {
            word = None;
        } else {
            split.words += usize::from(word != Some(glyph.line));
            word = Some(glyph.line);
            split.kept.push(PageWord {
                text: glyph.text.clone(),
                quad: glyph.quad.map(|point| point.map(f64::from)),
            });
        }
    }
    split.lines = lines.into_values().collect();
    split
}

/// Paint boxes over pixels. Every pixel a box touches is replaced, and one more around it.
fn cover(rgba: &mut [u8], width: u32, height: u32, boxes: &[[f64; 4]]) {
    for [left, top, right, bottom] in boxes {
        let clamp = |value: f64, limit: u32| value.clamp(0.0, f64::from(limit)) as usize;
        let columns = clamp(left.floor() - 1.0, width)..clamp(right.ceil() + 1.0, width);
        for row in clamp(top.floor() - 1.0, height)..clamp(bottom.ceil() + 1.0, height) {
            let start = row * width as usize;
            for pixel in
                rgba[(start + columns.start) * 4..(start + columns.end) * 4].chunks_exact_mut(4)
            {
                pixel.copy_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
}

/// Line art stays exact; photographs become a JPEG.
fn pixels(rgba: &[u8], width: u32, height: u32) -> Result<PagePixels> {
    let mut repeated = 0usize;
    let mut gray = true;
    let mut last = [0u8; 4];
    for pixel in rgba.chunks_exact(4) {
        repeated += usize::from(pixel == last);
        gray &= pixel[0] == pixel[1] && pixel[1] == pixel[2];
        last.copy_from_slice(pixel);
    }
    let jpeg = repeated * 100 < rgba.len() / 4 * 80;
    let data = if jpeg {
        gray = false;
        encode_picture(rgba, width, height, PictureFormat::Jpeg(88), None)
            .map_err(|_| Error::Invalid("a page picture could not be written"))?
    } else if gray {
        rgba.chunks_exact(4).map(|pixel| pixel[0]).collect()
    } else {
        rgba.chunks_exact(4)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect()
    };
    Ok(PagePixels {
        width,
        height,
        gray,
        jpeg,
        data,
    })
}

/// A new document without the content of the areas. The original stays as it is.
pub fn redact_areas(
    document: &PdfDocument,
    request: &AreaRedaction,
) -> Result<(PdfDocument, AreaRedactionReport)> {
    if request.areas.is_empty() {
        return Err(Error::Invalid("no area was chosen"));
    }
    if request.areas.len() > MAX_AREAS {
        return Err(Error::Limit("one redaction takes up to 5,000 areas"));
    }
    if !(72..=300).contains(&request.dpi) {
        return Err(Error::Invalid(
            "page pictures can have 72 to 300 dots per inch",
        ));
    }
    let mut by_page = BTreeMap::<u32, Vec<[f64; 4]>>::new();
    for area in &request.areas {
        let [x0, y0, x1, y1] = area.rectangle;
        if area.rectangle.iter().any(|value| !value.is_finite()) || x0 >= x1 || y0 >= y1 {
            return Err(Error::Invalid("an area is empty"));
        }
        by_page.entry(area.page).or_default().push(area.rectangle);
    }
    let bytes = document.verified_bytes()?;
    let scale = f64::from(request.dpi) / 72.0;
    let mut pictures = Vec::with_capacity(by_page.len());
    let mut lines = BTreeSet::new();
    let (mut letters_removed, mut words_kept) = (0, 0);
    for (page, areas) in &by_page {
        let frame = document.page_frame(*page)?;
        let index = *page as usize - 1;
        let mut shown = Vec::with_capacity(areas.len());
        for area in areas {
            let [left, top, right, bottom] = frame.shown(*area);
            if right <= 0.0 || bottom <= 0.0 || left >= frame.size[0] || top >= frame.size[1] {
                return Err(Error::Invalid("an area lies outside its page"));
            }
            shown.push([left, top, right, bottom].map(|value| value * scale));
        }
        let mut image = pdf_render::render_page(&bytes, index, scale as f32).map_err(render)?;
        cover(&mut image.rgba, image.width, image.height, &shown);
        let layout = pdf_render::page_layout(&bytes, index).map_err(render)?;
        let split = split(&layout, areas, TOUCH);
        letters_removed += split.removed;
        lines.extend(
            split
                .lines
                .iter()
                .map(|line| line.trim().to_lowercase())
                .filter(|line| line.chars().count() > 3),
        );
        let words = if request.searchable {
            words_kept += split.words;
            split.kept
        } else {
            Vec::new()
        };
        pictures.push(PagePicture {
            page: *page,
            pixels: pixels(&image.rgba, image.width, image.height)?,
            scale,
            words,
            closed: areas.clone(),
        });
    }
    let (pictured, removed) = document.with_plain_links()?.with_pictured_pages(pictures)?;
    let (result, cleanup) = pictured.sanitized_copy()?;
    check(&result.verified_bytes()?, document, &by_page)?;
    let bookmarks_to_check = result
        .guide()?
        .bookmarks
        .iter()
        .filter(|bookmark| {
            let title = bookmark.title.to_lowercase();
            lines.iter().any(|line| title.contains(line))
        })
        .count();
    Ok((
        result,
        AreaRedactionReport {
            areas: request.areas.len(),
            pages: by_page.into_keys().collect(),
            letters_removed,
            words_kept,
            fields_removed: removed.fields,
            marks_removed: removed.marks,
            links_removed: removed.links,
            bookmarks_to_check,
            cleanup,
        },
    ))
}

/// Look at the finished file: the areas must be black, with no text and no other drawing.
fn check(bytes: &[u8], document: &PdfDocument, pages: &BTreeMap<u32, Vec<[f64; 4]>>) -> Result<()> {
    let failed = || {
        Err(Error::Verification(
            "an area could still be read, so no file was made",
        ))
    };
    for (page, areas) in pages {
        let index = *page as usize - 1;
        let layout = pdf_render::page_layout(bytes, index).map_err(render)?;
        if split(&layout, areas, CHECKED).removed > 0 {
            return failed();
        }
        let image = pdf_render::render_page(bytes, index, 1.0).map_err(render)?;
        let frame = document.page_frame(*page)?;
        for area in areas {
            let [left, top, right, bottom] = frame.shown(*area);
            let inside = |low: f64, high: f64, limit: u32| {
                low.ceil().max(0.0) as u32..(high.floor().max(0.0) as u32).min(limit)
            };
            for y in inside(top, bottom, image.height) {
                for x in inside(left, right, image.width) {
                    let at = (y as usize * image.width as usize + x as usize) * 4;
                    if image.rgba[at..at + 3].iter().any(|value| *value > 40) {
                        return failed();
                    }
                }
            }
        }
    }
    Ok(())
}
