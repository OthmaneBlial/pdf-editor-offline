//! Lines of text as a reader sees them, whatever order the file draws them in.

use super::Family;
use super::reader::{Glyph, PageContent};
use std::collections::BTreeMap;

/// Largest gap inside a line, in ems. Wider ones separate columns and table cells.
const MAX_GAP: f64 = 1.1;
/// Smallest gap read as a space, in ems.
const SPACE_GAP: f64 = 0.17;
const ASCENT: f64 = 0.8;
const DESCENT: f64 = -0.2;

/// A character of a line. A space may come from a gap instead of a glyph.
#[derive(Debug, Clone)]
pub(super) struct Cell {
    pub glyph: Option<usize>,
    pub text: String,
    /// Start and end along the baseline, in points from the line's anchor glyph.
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone)]
pub(super) struct Line {
    pub cells: Vec<Cell>,
    /// Unit vector of the baseline and page origin of the first glyph.
    pub direction: [f64; 2],
    pub origin: [f64; 2],
    /// Letter spacing, when set, shows on the page.
    pub spaced: bool,
    /// Same text drawn again almost in place, to look bold or shadowed.
    pub copies: Vec<Line>,
}

pub(super) fn length(vector: [f64; 2]) -> f64 {
    vector[0].hypot(vector[1])
}
pub(super) fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn minus(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

/// Glyphs drawn one after another on one baseline.
struct Chunk {
    glyphs: Vec<usize>,
    layer: usize,
    direction: [f64; 2],
    /// Distance of the baseline from the page corner, and extent along it.
    baseline: f64,
    start: f64,
    end: f64,
    /// End without letter spacing, which files sometimes take back.
    tight: f64,
    size: f64,
}

impl PageContent {
    /// Fingerprint of everything the page draws text from.
    pub(super) fn digest(&self) -> [u8; 32] {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        for layer in &self.layers {
            digest.update((layer.bytes.len() as u64).to_le_bytes());
            digest.update(layer.bytes.as_slice());
        }
        digest.finalize().into()
    }

    fn direction(&self, glyph: &Glyph) -> Option<[f64; 2]> {
        let size = length(glyph.along);
        let height = length(glyph.above);
        let usable = size.is_finite() && height.is_finite() && size > 1e-6 && height > 1e-6;
        // Mirrored text advances against its own direction; follow the movement.
        usable.then(|| glyph.along.map(|value| value / size))
    }

    /// Movement of a glyph along the page, in points.
    pub(super) fn movement(&self, glyph: &Glyph) -> f64 {
        let state = &self.shows[glyph.show].state;
        let scale = state.size * state.stretch;
        if scale == 0.0 {
            0.0
        } else {
            glyph.advance / scale * length(glyph.along)
        }
    }

    /// Width of a glyph on the page, letter spacing excluded.
    fn width(&self, glyph: &Glyph) -> f64 {
        glyph.width * length(glyph.along)
    }

    fn chunks(&self) -> Vec<Chunk> {
        let mut chunks: Vec<Chunk> = Vec::new();
        for (index, glyph) in self.glyphs.iter().enumerate() {
            let Some(direction) = self.direction(glyph) else {
                continue;
            };
            let layer = self.shows[glyph.show].layer;
            let start = dot(glyph.origin, direction);
            let end = start + self.movement(glyph);
            let tight = start + self.width(glyph).min(self.movement(glyph));
            let baseline = cross(direction, glyph.origin);
            let size = length(glyph.above);
            // Code is set out with several spaces in a row.
            let font = self.shows[glyph.show].state.font;
            let fixed = font.is_some_and(|font| self.fonts[font].family == Family::Mono);
            let max_gap = if fixed { MAX_GAP * 3.0 } else { MAX_GAP };
            if let Some(last) = chunks.last_mut()
                && last.layer == layer
                && dot(last.direction, direction) > 0.9995
            {
                let largest = last.size.max(size);
                let gap = if start < last.end {
                    (start - last.tight).min(0.0)
                } else {
                    start - last.end
                };
                // Raised and lowered characters stay with their line.
                if (baseline - last.baseline).abs() < largest * 0.4
                    // Letters of a logo may be raised and tucked in.
                    && gap > -largest * if size < last.size * 0.9 { 0.7 } else { 0.35 }
                    && gap < largest * max_gap
                {
                    last.glyphs.push(index);
                    last.end = last.end.max(end);
                    last.tight = last.tight.max(tight);
                    if size > last.size * 1.05 {
                        last.size = size;
                        last.baseline = baseline;
                    }
                    continue;
                }
            }
            chunks.push(Chunk {
                glyphs: vec![index],
                layer,
                direction,
                baseline,
                start,
                end,
                tight,
                size,
            });
        }
        chunks
    }

    pub(super) fn lines(&self) -> Vec<Line> {
        let mut chunks = self.chunks();
        // Bring pieces of one baseline together, then join the neighbours.
        let mut order: Vec<usize> = (0..chunks.len()).collect();
        let key = |chunk: &Chunk| {
            let angle = chunk.direction[1].atan2(chunk.direction[0]);
            (
                chunk.layer,
                (angle * 500.0).round() as i64,
                (chunk.baseline * 2.0).round() as i64,
            )
        };
        order.sort_by(|a, b| {
            let (a, b) = (&chunks[*a], &chunks[*b]);
            key(a).cmp(&key(b)).then(a.start.total_cmp(&b.start))
        });
        let mut joined_to: Vec<usize> = (0..chunks.len()).collect();
        for pair in 0..order.len().saturating_sub(1) {
            let (left, right) = (order[pair], order[pair + 1]);
            let target = joined_to[left];
            let (a, b) = (&chunks[target], &chunks[right]);
            let largest = a.size.max(b.size);
            let gap = if b.start < a.end {
                (b.start - a.tight).min(0.0)
            } else {
                b.start - a.end
            };
            if key(a) == key(b)
                && gap > -largest * 0.1
                && gap < largest * MAX_GAP
                && a.size.min(b.size) > largest * 0.55
            {
                let (end, tight) = (b.end, b.tight);
                let size = largest;
                let glyphs = std::mem::take(&mut chunks[right].glyphs);
                let into = &mut chunks[target];
                into.glyphs.extend(glyphs);
                into.end = into.end.max(end);
                into.tight = into.tight.max(tight);
                into.size = size;
                joined_to[right] = target;
            }
        }
        chunks.retain(|chunk| !chunk.glyphs.is_empty());
        chunks.sort_by_key(|chunk| chunk.glyphs.iter().min().copied());
        let mut lines: Vec<Line> = Vec::new();
        let mut places: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
        for chunk in chunks {
            let line = self.line(chunk);
            if line.cells.iter().all(|cell| cell.text.trim().is_empty()) {
                continue;
            }
            let place = line.origin.map(|value| (value / 4.0).round() as i64);
            let twin = (-1..=1)
                .flat_map(|x| (-1..=1).map(move |y| (place[0] + x, place[1] + y)))
                .filter_map(|place| places.get(&place))
                .flatten()
                .copied()
                .find(|index| {
                    let other: &Line = &lines[*index];
                    let size = length(self.glyphs[other.anchor()].above);
                    length(minus(other.origin, line.origin)) < size * 0.12
                        && other.cells.len() == line.cells.len()
                        && other
                            .cells
                            .iter()
                            .zip(&line.cells)
                            .all(|(a, b)| a.text == b.text)
                });
            if let Some(index) = twin {
                lines[index].copies.push(line);
            } else {
                places
                    .entry((place[0], place[1]))
                    .or_default()
                    .push(lines.len());
                lines.push(line);
            }
        }
        lines
    }

    fn line(&self, chunk: Chunk) -> Line {
        let direction = chunk.direction;
        let mut glyphs = chunk.glyphs;
        glyphs.sort_by(|a, b| {
            dot(self.glyphs[*a].origin, direction)
                .total_cmp(&dot(self.glyphs[*b].origin, direction))
                .then(a.cmp(b))
        });
        let origin = glyphs
            .first()
            .map_or([0.0; 2], |index| self.glyphs[*index].origin);
        // Some files set letter spacing and then take it back between letters.
        let mut spacing: Vec<bool> = glyphs
            .windows(2)
            .filter_map(|pair| {
                let [a, b] = [pair[0], pair[1]].map(|index| &self.glyphs[index]);
                let space = self.movement(a) - self.width(a);
                let gap = dot(minus(b.origin, a.origin), direction) - self.width(a);
                (a.inked && b.inked && space > length(a.along) * 0.02).then_some(gap > space / 2.0)
            })
            .collect();
        spacing.sort_unstable();
        let spaced = spacing.get(spacing.len() / 2).copied().unwrap_or(true);
        let mut cells: Vec<Cell> = Vec::with_capacity(glyphs.len());
        for index in glyphs {
            let glyph = &self.glyphs[index];
            let start = dot(minus(glyph.origin, origin), direction);
            let end = start
                + if spaced {
                    self.movement(glyph)
                } else {
                    self.width(glyph)
                };
            let size = length(glyph.along);
            let text = match glyph.text.as_deref() {
                // Every kind of blank reads as a space.
                Some(text) if text.chars().all(|c| c.is_whitespace() || c.is_control()) => {
                    " ".into()
                }
                Some(text) => letters(text),
                None if !glyph.inked => " ".into(),
                None => char::REPLACEMENT_CHARACTER.into(),
            };
            if let Some(last) = cells.last()
                && start - last.end > size * SPACE_GAP
                && last.text != " "
                && text != " "
            {
                let gap = Cell {
                    glyph: None,
                    text: " ".into(),
                    start: last.end,
                    end: start,
                };
                cells.push(gap);
            }
            cells.push(Cell {
                glyph: Some(index),
                text,
                start,
                end,
            });
        }
        // Blanks at the ends are invisible; leave them out of the text.
        while cells.last().is_some_and(|cell| cell.text == " ") {
            cells.pop();
        }
        let blanks = cells.iter().take_while(|cell| cell.text == " ").count();
        cells.drain(..blanks);
        Line {
            cells,
            direction,
            origin,
            spaced,
            copies: Vec::new(),
        }
    }

    /// Why a line cannot be edited, in words for the reader.
    pub(super) fn refusal(&self, line: &Line) -> Option<&'static str> {
        for cell in &line.cells {
            let Some(index) = cell.glyph else { continue };
            let show = &self.shows[self.glyphs[index].show];
            if show.state.mode == 3 || show.state.mode == 7 {
                return Some("This is a scanned page. Its text is part of a picture.");
            }
            if show.state.mode > 3 {
                return Some("This text is used as a stencil for a picture.");
            }
            if cell.text.chars().any(right_to_left) {
                return Some("Text written from right to left cannot be edited yet.");
            }
        }
        None
    }

    pub(super) fn baseline(&self, line: &Line) -> [f64; 2] {
        let start = line
            .cells
            .iter()
            .map(|cell| cell.start)
            .fold(f64::MAX, f64::min);
        [0, 1].map(|axis| line.origin[axis] + line.direction[axis] * start)
    }

    /// Where each character starts from the start of the line, and where the last ends.
    pub(super) fn places(&self, line: &Line) -> Vec<f32> {
        let first = line
            .cells
            .iter()
            .map(|cell| cell.start)
            .fold(f64::MAX, f64::min);
        let place = |along: f64| ((along - first) * 100.0).round() as f32 / 100.0;
        let mut places = Vec::with_capacity(line.cells.len() + 1);
        for cell in &line.cells {
            // Joined letters share their width.
            let count = cell.text.chars().count();
            for part in 0..count {
                let within = (cell.end - cell.start) * part as f64 / count as f64;
                places.push(place(cell.start + within));
            }
        }
        places.extend(line.cells.last().map(|cell| place(cell.end)));
        places
    }

    pub(super) fn quad(&self, line: &Line) -> [[f64; 2]; 4] {
        let [u, v] = line.direction;
        let mut low = f64::MAX;
        let mut high = f64::MIN;
        let (mut start, mut end) = (f64::MAX, f64::MIN);
        // Up is a quarter turn from the baseline, or the opposite in mirrored text.
        for cell in &line.cells {
            start = start.min(cell.start);
            end = end.max(cell.end);
            let Some(glyph) = cell.glyph.map(|index| &self.glyphs[index]) else {
                continue;
            };
            let base = cross(line.direction, minus(glyph.origin, line.origin));
            let height = cross(line.direction, glyph.above);
            for edge in [base + height * ASCENT, base + height * DESCENT] {
                low = low.min(edge);
                high = high.max(edge);
            }
        }
        let main = &self.glyphs[line.main()];
        if cross(line.direction, main.above) < 0.0 {
            std::mem::swap(&mut low, &mut high);
        }
        let at = |along: f64, up: f64| {
            [
                line.origin[0] + u * along - v * up,
                line.origin[1] + v * along + u * up,
            ]
        };
        [at(start, low), at(end, low), at(end, high), at(start, high)]
    }
}

impl Line {
    pub fn text(&self) -> String {
        self.cells.iter().map(|cell| cell.text.as_str()).collect()
    }
    /// Distances between words.
    pub fn blanks(&self) -> impl Iterator<Item = f64> {
        let cells = &self.cells;
        cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.text == " ")
            .map(|(at, cell)| {
                let before = at.checked_sub(1).map_or(cell.start, |at| cells[at].end);
                let after = cells.get(at + 1).map_or(cell.end, |next| next.start);
                after - before
            })
    }
    fn anchor(&self) -> usize {
        self.cells.iter().find_map(|cell| cell.glyph).unwrap_or(0)
    }
    /// The closest glyph to a cell, earlier ones first.
    pub fn nearest(&self, cell: usize) -> Option<usize> {
        let cell = cell.min(self.cells.len().saturating_sub(1));
        (0..=cell)
            .rev()
            .chain(cell + 1..self.cells.len())
            .find_map(|index| self.cells[index].glyph)
    }
    /// First visible glyph: its look stands for the line.
    pub fn main(&self) -> usize {
        self.cells
            .iter()
            .filter(|cell| cell.text != " ")
            .find_map(|cell| cell.glyph)
            .unwrap_or_else(|| self.anchor())
    }
}

/// Joined letters written as one character read as the letters themselves.
fn letters(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{FB00}' => output.push_str("ff"),
            '\u{FB01}' => output.push_str("fi"),
            '\u{FB02}' => output.push_str("fl"),
            '\u{FB03}' => output.push_str("ffi"),
            '\u{FB04}' => output.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => output.push_str("st"),
            other => output.push(other),
        }
    }
    output
}

pub(super) fn right_to_left(c: char) -> bool {
    matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF)
}
