//! Paragraphs: lines that belong together and share a column.

use super::lines::{Line, dot, length};
use super::reader::PageContent;
use super::{Alignment, PageText, TextBlock, TextLine};
use std::ops::Range;

/// Longer than any page.
const FAR: f64 = 100_000.0;

/// Lines of one paragraph, top to bottom, with the shape of their column.
#[derive(Debug, Clone)]
pub(super) struct Block {
    pub lines: Vec<usize>,
    pub alignment: Alignment,
    /// Edges of the column along the baseline.
    pub column: Range<f64>,
    /// Free space before and after the column that the text may take.
    pub room: [f64; 2],
    /// How much further than the first line the next ones start.
    pub indent: f64,
    /// For each line, whether its words may move to the next one and back.
    pub runs_on: Vec<bool>,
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
    /// All the letters are bold.
    bold: bool,
    /// Whether the first and the last letter are bold.
    bold_ends: [bool; 2],
    family: usize,
}

impl Extent {
    /// Whether the next line is as bold as this one. Some words of a line can be
    /// bold, and a bold sentence can end in the middle of a line.
    fn same_weight(&self, next: &Self) -> bool {
        self.bold == next.bold || self.bold_ends[1] == next.bold_ends[0]
    }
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
        let mut bold = Vec::with_capacity(line.cells.len());
        let mut families = [0usize; 3];
        let mut size: f64 = 0.0;
        for glyph in line.cells.iter().filter_map(|cell| cell.glyph) {
            let glyph = &self.glyphs[glyph];
            let font = self.shows[glyph.show].state.font;
            bold.push(font.is_some_and(|font| self.fonts[font].bold));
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
            bold: bold.iter().all(|bold| *bold) && !bold.is_empty(),
            bold_ends: [bold.first(), bold.last()].map(|bold| bold == Some(&true)),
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
            self.find_breaks(block, lines, &extents);
        }
        self.stack(blocks, lines, &extents)
    }

    /// Short lines right below each other, as in an address, are one text.
    fn stack(&self, blocks: Vec<Block>, lines: &[Line], extents: &[Extent]) -> Vec<Block> {
        let loose = |block: &Block| !block.runs_on.contains(&true);
        // Cells of a table have others on their left or right.
        let in_table = |index: usize| {
            let line = extents[index];
            extents.iter().enumerate().any(|(other, extent)| {
                other != index
                    && (extent.down - line.down).abs() < line.size * 0.5
                    && level(&lines[other])
            })
        };
        let mut blocks = blocks;
        blocks.sort_by(|a, b| {
            let down = |block: &Block| extents[block.lines[0]].down;
            down(a).total_cmp(&down(b))
        });
        let mut output: Vec<Block> = Vec::with_capacity(blocks.len());
        for block in blocks {
            let above = output.iter_mut().rev().find(|above| {
                let next = block.lines[0];
                loose(above)
                    && loose(&block)
                    && same_look(self, &lines[above.lines[0]], &lines[next])
                    && stacked(&above.lines, &block.lines, extents)
                    && !starts_item(&lines[next].text())
                    && !(above.lines.last().is_some_and(|last| in_table(*last)) && in_table(next))
            });
            if let Some(above) = above {
                above.lines.extend(&block.lines);
                *above = shape(std::mem::take(&mut above.lines), extents);
                self.find_breaks(above, lines, extents);
            } else {
                output.push(block);
            }
        }
        output.sort_by_key(|block| block.lines.iter().min().copied());
        output
    }

    /// Tell full lines, whose sentence goes on in the next one, from lines that end
    /// where the writer wanted, as in an address or a title. Text without any full
    /// line can grow until it meets other text or the margin.
    fn find_breaks(&self, block: &mut Block, lines: &[Line], extents: &[Extent]) {
        let own: Vec<Extent> = block.lines.iter().map(|line| extents[*line]).collect();
        let Range { start, end } = block.column;
        let width = end - start;
        let size = own[0].size;
        if !block.lines.iter().all(|line| level(&lines[*line])) {
            // Nothing is known about the space around turned text.
            block.runs_on = vec![true; own.len()];
            block.runs_on[own.len() - 1] = false;
            if own.len() == 1 {
                block.room = [0.0, FAR];
            }
            return;
        }
        let others: Vec<Extent> = (0..lines.len())
            .filter(|index| !block.lines.contains(index) && level(&lines[*index]))
            .map(|index| extents[index])
            .collect();
        if own.len() == 1 {
            block.alignment = self.lone_alignment(own[0], &others);
            let line = &lines[block.lines[0]];
            if starts_item(&line.text()) {
                block.indent = second_word(line);
            }
        }

        // The free space on both sides.
        let beside: Vec<Extent> = others
            .iter()
            .filter(|other| {
                own.iter()
                    .any(|line| (other.down - line.down).abs() < line.size * 0.7)
            })
            .copied()
            .collect();
        let gap = size * 0.5;
        let near_left = beside
            .iter()
            .filter(|other| other.end <= start + 1.0)
            .map(|other| other.end + gap)
            .fold(f64::MIN, f64::max);
        let near_right = beside
            .iter()
            .filter(|other| other.start >= end - 1.0)
            .map(|other| other.start - gap)
            .fold(f64::MAX, f64::min);
        let [page_left, _, page_right, _] = self.page;
        let margin = (start - page_left).max(0.0);
        let wide = page_right - margin.min(36.0);
        // Other lines that end at one place show the edge of the column.
        let far = start + (wide - start) * 0.4;
        let mut ends: Vec<f64> = others
            .iter()
            .chain(&own)
            .filter(|line| line.start < end && line.end > (end - 1.0).max(far))
            .map(|line| line.end)
            .collect();
        ends.sort_by(f64::total_cmp);
        let edge = ends
            .windows(3)
            .find(|three| three[2] - three[0] < 1.0)
            .map(|three| three[2])
            // Centered text has its own width.
            .filter(|_| block.alignment != Alignment::Center);
        let right = edge.unwrap_or(wide).min(wide).min(near_right).max(end);
        let left = others
            .iter()
            .map(|other| other.start)
            .fold(start, f64::min)
            .max(near_left)
            .min(start);
        // How wide a full line would be. The margins of a page are often alike.
        let column = if matches!(block.alignment, Alignment::Left | Alignment::Justify) {
            let margin = page_right - margin;
            edge.unwrap_or(margin).min(margin).min(near_right) - start
        } else {
            let whole = page_right - page_left;
            let from = if others.is_empty() {
                page_left + whole * 0.12
            } else {
                left
            };
            let to = others
                .iter()
                .map(|other| other.end)
                .reduce(f64::max)
                .unwrap_or(page_right - whole * 0.12)
                .min(near_right);
            match block.alignment {
                Alignment::Right => end - from,
                _ => (to - (start + end) / 2.0).min((start + end) / 2.0 - from) * 2.0,
            }
        };

        // Compare the space left in each line with the next word.
        let pairs = || own.iter().zip(&own[1..]);
        let spare: Vec<f64> = pairs()
            .map(|(line, next)| {
                let free = match block.alignment {
                    Alignment::Left | Alignment::Justify => end - line.end,
                    Alignment::Center | Alignment::Right => width - (line.end - line.start),
                };
                free - next.first_word - size * 0.2
            })
            .collect();
        let tolerance = size * 0.1;
        let goes_on: Vec<bool> = block
            .lines
            .windows(2)
            .map(|pair| goes_on(&lines[pair[0]].text(), &lines[pair[1]].text()))
            .collect();
        let count = |full: bool| {
            let breaks = spare.iter().zip(&goes_on);
            breaks
                .filter(|(spare, goes_on)| {
                    if full {
                        **spare <= tolerance && **goes_on
                    } else {
                        **spare > tolerance
                    }
                })
                .count()
        };
        let (full, short) = (count(true), count(false));
        let flowing = block.alignment == Alignment::Justify || full > short;
        block.runs_on = pairs()
            .zip(spare.iter().zip(&goes_on))
            .zip(&block.lines)
            .map(|(((line, next), (spare, goes_on)), index)| {
                if entry(&lines[*index].text()) {
                    return false;
                }
                if *spare > tolerance {
                    // Some programs break lines early to even them out.
                    return flowing && *goes_on && *spare < size * 2.0;
                }
                let taken = match block.alignment {
                    Alignment::Left | Alignment::Justify => line.end - start,
                    Alignment::Center | Alignment::Right => line.end - line.start,
                };
                *goes_on || flowing || taken + next.first_word + size * 0.2 > column
            })
            .chain([false])
            .collect();
        if block.runs_on.contains(&true) {
            return;
        }
        block.room = match block.alignment {
            Alignment::Left | Alignment::Justify => [0.0, right - end],
            Alignment::Right => [start - left, 0.0],
            Alignment::Center => {
                let half = (start - left).min(right - end);
                [half, half]
            }
        };
    }

    /// The text around a lone line shows how it is aligned.
    fn lone_alignment(&self, line: Extent, others: &[Extent]) -> Alignment {
        let area = others.iter().fold(line.start..line.end, |area, other| {
            area.start.min(other.start)..area.end.max(other.end)
        });
        let near = |a: f64, b: f64| (a - b).abs() < 1.0;
        let count = |shared: &dyn Fn(&Extent) -> bool| others.iter().filter(|o| shared(o)).count();
        let middle = line.start + line.end;
        let starts = count(&|other| near(other.start, line.start));
        let ends = count(&|other| near(other.end, line.end));
        let inset = line.start - area.start > line.size;
        // Numbers in a column can also have the same length.
        if starts > 0 && starts >= ends || !inset {
            return Alignment::Left;
        }
        let whole = [area.start + area.end, self.page[0] + self.page[2]];
        if whole.iter().any(|whole| near(middle, *whole)) {
            Alignment::Center
        } else if ends > 0 {
            Alignment::Right
        } else if count(&|other| near(other.start + other.end, middle)) > 0 {
            Alignment::Center
        } else {
            Alignment::Left
        }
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
                        .zip(&block.runs_on)
                        .map(|(line, runs_on)| TextLine {
                            text: lines[*line].text(),
                            baseline: self.baseline(&lines[*line]),
                            quad: self.quad(&lines[*line]),
                            places: self.places(&lines[*line]),
                            runs_on: *runs_on,
                        })
                        .collect(),
                    alignment: block.alignment,
                    room: block.room,
                    indent: block.indent,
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

/// Whether the words show that a sentence goes on in the next line. A capital or a
/// number can begin something new.
fn goes_on(line: &str, next: &str) -> bool {
    let first = next.chars().find(|c| c.is_alphanumeric());
    line.ends_with(['-', '\u{2010}', '\u{AD}'])
        || first.is_some_and(|first| !first.is_uppercase() && !first.is_numeric())
}

/// A line of a table of contents, with dots before the page number.
fn entry(line: &str) -> bool {
    line.contains(". . .") || line.contains("....")
}

/// Whether a line runs straight to the right.
fn level(line: &Line) -> bool {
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
        || !last.same_weight(&next)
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

/// Whether lines stand right below others and share an edge or the middle with them.
fn stacked(above: &[usize], below: &[usize], extents: &[Extent]) -> bool {
    let (Some(first), Some(last)) = (above.first(), above.last()) else {
        return false;
    };
    let (first, last, next) = (extents[*first], extents[*last], extents[below[0]]);
    let size = last.size.max(next.size);
    let gap = next.down - last.down;
    let steady = |lines: &[usize]| {
        let count = lines.len() - 1;
        let leading = extents[lines[count]].down - extents[lines[0]].down;
        count == 0 || (gap - leading / count as f64).abs() < gap * 0.08
    };
    if last.size.min(next.size) < size * 0.95
        || !last.same_weight(&next)
        || last.family != next.family
        || !(size * 0.8..size * 1.5).contains(&gap)
        || !steady(above)
        || !steady(below)
        || above
            .iter()
            .chain(below)
            .all(|line| extents[*line].one_word)
    {
        return false;
    }
    let near = |a: f64, b: f64| (a - b).abs() < size * 0.35;
    let shared = |edge: fn(&Extent) -> f64| {
        near(edge(&first), edge(&next)) && near(edge(&last), edge(&next))
    };
    shared(|line| line.start) || shared(|line| line.end) || shared(|line| line.start + line.end)
}

/// Where the text of a list item starts, after its bullet or number.
fn second_word(line: &Line) -> f64 {
    let mut cells = line.cells.iter().skip_while(|cell| cell.text != " ");
    cells
        .find(|cell| cell.text != " ")
        .map_or(0.0, |cell| cell.start)
}

/// Bullets and numbers begin a new paragraph.
fn starts_item(text: &str) -> bool {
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
        } else if left && (!center || near(first.start, last.start, 0.3)) {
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
        room: [0.0; 2],
        indent: all.get(1).map_or(0.0, |second| second.start - first.start),
        runs_on: Vec::new(),
        leading,
    }
}
