//! Paragraphs: lines that belong together and share a column.

use super::lines::{Line, dot, length};
use super::reader::PageContent;
use super::{Alignment, PageText, TextBlock, TextLine};
use std::ops::Range;

/// Lines of one paragraph, top to bottom, with the shape of their column.
#[derive(Debug, Clone)]
pub(super) struct Block {
    pub lines: Vec<usize>,
    pub alignment: Alignment,
    /// Edges of the column along the baseline.
    pub column: Range<f64>,
    /// Space a lone line may take before it meets other text or the margins.
    pub room: Option<Range<f64>>,
    /// Distance between baselines, or a usual one for a single line.
    pub leading: f64,
}

/// Measures of a line in the direction of its text.
#[derive(Clone, Copy)]
pub(super) struct Extent {
    pub start: f64,
    pub end: f64,
    /// Distance below the page corner; it grows down the page.
    pub down: f64,
    pub size: f64,
    first_word: f64,
    one_word: bool,
    bold: bool,
    family: usize,
}

impl PageContent {
    pub(super) fn extent(&self, line: &Line) -> Extent {
        let along = dot(line.origin, line.direction);
        let end_of = |index: usize| line.cells.get(index).map_or(0.0, |cell| cell.end);
        let word = line
            .cells
            .iter()
            .position(|cell| cell.text == " ")
            .unwrap_or(line.cells.len());
        let main = &self.glyphs[line.main()];
        let up = [-line.direction[1], line.direction[0]];
        // Upside-down letters still read from their own top.
        let up = if dot(main.above, up) < 0.0 {
            up.map(|value| -value)
        } else {
            up
        };
        let (mut bold, mut all) = (0, 0);
        let mut families = [0usize; 3];
        let mut size: f64 = 0.0;
        for glyph in line.cells.iter().filter_map(|cell| cell.glyph) {
            let glyph = &self.glyphs[glyph];
            let font = self.shows[glyph.show].state.font;
            all += 1;
            bold += usize::from(font.is_some_and(|font| self.fonts[font].bold));
            families[font.map_or(0, |font| self.fonts[font].family as usize)] += 1;
            size = size.max(length(glyph.above));
        }
        Extent {
            start: along + line.cells.first().map_or(0.0, |cell| cell.start),
            end: along + end_of(line.cells.len().wrapping_sub(1)),
            down: -dot(main.origin, up),
            size,
            first_word: end_of(word.wrapping_sub(1)),
            one_word: word == line.cells.len(),
            bold: bold * 2 > all,
            family: (0..3).max_by_key(|index| families[*index]).unwrap_or(0),
        }
    }

    /// Group lines into paragraphs. Every line belongs to exactly one.
    pub(super) fn blocks(&self, lines: &[Line]) -> Vec<Block> {
        let extents: Vec<Extent> = lines.iter().map(|line| self.extent(line)).collect();
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order.sort_by(|a, b| extents[*a].down.total_cmp(&extents[*b].down));
        let mut groups: Vec<Vec<usize>> = Vec::new();
        // Paragraphs whose last line is still close above, newest last.
        let mut open: Vec<usize> = Vec::new();
        for index in order {
            let extent = extents[index];
            open.retain(|group| {
                groups[*group]
                    .last()
                    .is_some_and(|last| extent.down - extents[*last].down < 400.0)
            });
            let found = open.iter().rev().copied().find(|group| {
                let members = &groups[*group];
                same_look(self, &lines[members[0]], &lines[index])
                    && continues(members, &extents, index)
                    && !starts_item(&lines[index].text())
            });
            if let Some(group) = found {
                groups[group].push(index);
            } else {
                open.push(groups.len());
                groups.push(vec![index]);
            }
        }
        groups.sort_by_key(|group| group.iter().min().copied());
        let mut blocks: Vec<Block> = groups
            .into_iter()
            .map(|lines| shape(lines, &extents))
            .collect();
        for block in &mut blocks {
            if let [line] = block.lines[..]
                && level(&lines[line])
            {
                self.place_alone(block, line, lines, &extents);
            }
        }
        blocks
    }

    /// The text around a lone line shows how it is aligned and how far it can grow.
    fn place_alone(&self, block: &mut Block, index: usize, lines: &[Line], extents: &[Extent]) {
        let line = extents[index];
        let others = || {
            extents
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index && level(&lines[*other]))
                .map(|(_, extent)| *extent)
        };
        let area = others().fold(line.start..line.end, |area, other| {
            area.start.min(other.start)..area.end.max(other.end)
        });
        let near = |a: f64, b: f64| (a - b).abs() < 1.0;
        let middle = line.start + line.end;
        let inset = line.start - area.start > line.size;
        block.alignment = if others().any(|other| near(other.start, line.start)) {
            Alignment::Left
        } else if inset
            && [area.start + area.end, self.page[0] + self.page[2]]
                .iter()
                .any(|whole| near(middle, *whole))
        {
            Alignment::Center
        } else if inset && others().any(|other| near(other.end, line.end)) {
            Alignment::Right
        } else if others().any(|other| near(other.start + other.end, middle)) {
            Alignment::Center
        } else {
            Alignment::Left
        };
        let gap = line.size * 0.5;
        let beside = |other: &Extent| (other.down - line.down).abs() < line.size * 0.7;
        let start = others()
            .filter(|other| beside(other) && other.end <= line.start + 1.0)
            .map(|other| other.end + gap)
            .fold(area.start, f64::max);
        let end = others()
            .filter(|other| beside(other) && other.start >= line.end - 1.0)
            .map(|other| other.start - gap)
            .fold(f64::INFINITY, f64::min);
        block.room = Some(start.min(line.start)..end.max(line.end));
    }

    pub(super) fn describe(&self, lines: &[Line], blocks: &[Block], digest: [u8; 32]) -> PageText {
        let blocks = blocks
            .iter()
            .enumerate()
            .map(|(id, block)| {
                let refusal = block
                    .lines
                    .iter()
                    .find_map(|line| self.refusal(&lines[*line]));
                let main = &lines[block.lines[0]];
                let glyph = &self.glyphs[main.main()];
                let state = &self.shows[glyph.show].state;
                let font = state.font.map(|font| &self.fonts[font]);
                TextBlock {
                    id: id as u32,
                    lines: block
                        .lines
                        .iter()
                        .map(|line| TextLine {
                            text: lines[*line].text(),
                            baseline: self.baseline(&lines[*line]),
                            quad: self.quad(&lines[*line]),
                        })
                        .collect(),
                    alignment: block.alignment,
                    size: length(glyph.above),
                    color: state.fill.rgb,
                    font: font.map(|font| font.name.clone()).unwrap_or_default(),
                    family: font.map_or_else(Default::default, |font| font.family),
                    bold: font.is_some_and(|font| font.bold),
                    italic: font.is_some_and(|font| font.italic),
                    editable: refusal.is_none(),
                    reason: refusal.map(str::to_owned),
                }
            })
            .collect();
        PageText { digest, blocks }
    }
}

/// Whether a line runs straight to the right.
pub(super) fn level(line: &Line) -> bool {
    line.direction[0] > 0.9999
}

fn same_look(content: &PageContent, a: &Line, b: &Line) -> bool {
    let layer = |line: &Line| content.shows[content.glyphs[line.main()].show].layer;
    dot(a.direction, b.direction) > 0.9995 && layer(a) == layer(b)
}

fn continues(members: &[usize], extents: &[Extent], next: usize) -> bool {
    let (Some(first), Some(last)) = (members.first(), members.last()) else {
        return false;
    };
    let (first, last, next) = (extents[*first], extents[*last], extents[next]);
    let size = last.size.max(next.size);
    let gap = next.down - last.down;
    if last.size.min(next.size) < size * 0.9
        || last.bold != next.bold
        || last.family != next.family
        // A list of numbers or names, not a sentence.
        || last.one_word && next.one_word
        || !(size * 0.8..size * 2.1).contains(&gap)
    {
        return false;
    }
    if members.len() > 1 {
        let leading = (last.down - first.down) / (members.len() - 1) as f64;
        if (gap - leading).abs() > leading * 0.08 {
            return false;
        }
    }
    let body: Vec<Extent> = members.iter().map(|index| extents[*index]).collect();
    let right = body.iter().map(|line| line.end).fold(next.end, f64::max);
    let near = |a: f64, b: f64| (a - b).abs() < size * 0.35;
    let left = near(last.start, next.start)
        // The first line of a paragraph may be set in, or stand out.
        || members.len() == 1 && (next.start - first.start).abs() < size * 4.0 && {
            // Only a full first line proves that the next one continues it.
            first.end > next.end - size * 0.5
        };
    let center = near(last.start + last.end, next.start + next.end);
    let flush = near(last.end, next.end);
    if !(left || center || flush) {
        return false;
    }
    // A line that had room for the next word ends its paragraph.
    let room = if left {
        right - last.end
    } else {
        (right
            - body
                .iter()
                .map(|line| line.start)
                .fold(next.start, f64::min))
            - (last.end - last.start)
    };
    room < next.first_word + size * 0.2
}

/// Bullets and numbers begin a new paragraph.
pub(super) fn starts_item(text: &str) -> bool {
    let word = text.split(' ').next().unwrap_or("");
    let mut characters = word.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    if word.chars().count() == 1 && !first.is_alphanumeric() && !matches!(first, '&' | '=' | '/') {
        return true;
    }
    let inner = word.trim_start_matches(['(', '[']);
    let label = inner.trim_end_matches([')', '.', ']', ':']);
    label.len() < inner.len()
        && inner.ends_with([')', '.', ']'])
        && (label.len() <= 3 && !label.is_empty() && label.chars().all(|c| c.is_ascii_digit())
            || label.len() == 1 && inner.ends_with(')'))
}

fn shape(lines: Vec<usize>, extents: &[Extent]) -> Block {
    let all: Vec<Extent> = lines.iter().map(|line| extents[*line]).collect();
    let first = all[0];
    let last = all[all.len() - 1];
    let size = first.size;
    let start = all.iter().map(|line| line.start).fold(f64::MAX, f64::min);
    let end = all.iter().map(|line| line.end).fold(f64::MIN, f64::max);
    let near = |a: f64, b: f64, tolerance: f64| (a - b).abs() < size * tolerance;
    let alignment = if all.len() == 1 {
        Alignment::Left
    } else {
        let left = all[1..]
            .iter()
            .all(|line| near(line.start, all[1].start, 0.3))
            && (all.len() > 2 || near(first.start, last.start, 0.3) || first.end > last.end);
        let right = all[..all.len() - 1]
            .iter()
            .all(|line| near(line.end, end, 0.12));
        let center = all
            .iter()
            .all(|line| near(line.start + line.end, first.start + first.end, 0.4));
        if left && right && all.len() > 2 {
            Alignment::Justify
        } else if left && near(first.start, last.start, 0.3) || !center && left {
            Alignment::Left
        } else if center {
            Alignment::Center
        } else if all.iter().all(|line| near(line.end, end, 0.3)) {
            Alignment::Right
        } else {
            Alignment::Left
        }
    };
    let leading = if all.len() > 1 {
        (last.down - first.down) / (all.len() - 1) as f64
    } else {
        size * 1.2
    };
    Block {
        lines,
        alignment,
        column: start..end,
        room: None,
        leading,
    }
}
