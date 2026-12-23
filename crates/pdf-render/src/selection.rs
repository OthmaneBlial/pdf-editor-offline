//! Choosing, copying, finding and outlining the words of a page layout.

use crate::PageLayout;
use std::ops::Range;

/// Matches reported for one page.
pub const MAX_MATCHES: usize = 2_000;

type Quad = [[f32; 2]; 4];

fn minus(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}
fn unit(a: [f32; 2]) -> Option<[f32; 2]> {
    let length = a[0].hypot(a[1]);
    (length > 1.0e-4).then(|| [a[0] / length, a[1] / length])
}

/// Unit vectors along the text and towards its top.
fn axes(quad: &Quad) -> Option<([f32; 2], [f32; 2])> {
    let along = unit(minus(quad[1], quad[0]))?;
    let normal = [-along[1], along[0]];
    let up = if dot(minus(quad[3], quad[0]), normal) < 0.0 {
        [-normal[0], -normal[1]]
    } else {
        normal
    };
    Some((along, up))
}

fn extent(quads: &[Quad], origin: [f32; 2], axis: [f32; 2]) -> [f32; 2] {
    quads
        .iter()
        .flatten()
        .map(|corner| dot(minus(*corner, origin), axis))
        .fold([f32::MAX, f32::MIN], |[low, high], value| {
            [low.min(value), high.max(value)]
        })
}

impl PageLayout {
    /// The gap between two glyphs nearest to a point: 0 is before the first glyph.
    pub fn caret(&self, point: [f32; 2]) -> Option<usize> {
        let (index, along, _) = self.nearest(point)?;
        Some(index + usize::from(along > 0.5))
    }

    /// Whether a point lies on a glyph.
    pub fn touches(&self, point: [f32; 2]) -> bool {
        self.nearest(point)
            .is_some_and(|(_, _, distance)| distance <= 0.0)
    }

    /// Index, share of its width and weighted distance of the nearest glyph.
    fn nearest(&self, point: [f32; 2]) -> Option<(usize, f32, f32)> {
        let mut best: Option<(usize, f32, f32)> = None;
        for (index, glyph) in self.glyphs.iter().enumerate() {
            let Some((along, up)) = axes(&glyph.quad) else {
                continue;
            };
            let from = minus(point, glyph.quad[0]);
            let width = dot(minus(glyph.quad[1], glyph.quad[0]), along);
            let height = dot(minus(glyph.quad[3], glyph.quad[0]), up);
            let (x, y) = (dot(from, along), dot(from, up));
            let outside = |value: f32, size: f32| (value - size).max(-value).max(0.0);
            // A pointer beside a line means that line, not a nearer word above it.
            let distance = outside(x, width) + outside(y, height) * 12.0;
            if best.is_none_or(|(_, _, old)| distance < old) {
                best = Some((index, x / width, distance));
            }
        }
        best
    }

    /// The word around a glyph.
    pub fn word(&self, caret: usize) -> Range<usize> {
        let Some(last) = self.glyphs.len().checked_sub(1) else {
            return 0..0;
        };
        let part = |index: usize| {
            let glyph = &self.glyphs[index];
            let letter = glyph
                .text
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '\'' | '’' | '_'));
            (glyph.line, letter)
        };
        let mut start = caret.min(last);
        // Behind a word the pointer still means that word.
        if !part(start).1 && start > 0 && part(start - 1).1 {
            start -= 1;
        }
        let kind = part(start);
        let mut end = start + 1;
        if kind.1 {
            while start > 0 && part(start - 1) == kind {
                start -= 1;
            }
            while end <= last && part(end) == kind {
                end += 1;
            }
        }
        start..end
    }

    /// The line around a glyph.
    pub fn line(&self, caret: usize) -> Range<usize> {
        let Some(line) = self
            .glyphs
            .get(caret.min(self.glyphs.len().saturating_sub(1)))
            .map(|glyph| glyph.line)
        else {
            return 0..0;
        };
        // Lines are numbered in glyph order.
        self.glyphs.partition_point(|glyph| glyph.line < line)
            ..self.glyphs.partition_point(|glyph| glyph.line <= line)
    }

    /// The words of a range, with a newline between lines.
    pub fn words(&self, range: Range<usize>) -> String {
        let mut output = String::new();
        let mut line = None;
        for glyph in self.glyphs.get(range).unwrap_or_default() {
            if line.is_some_and(|line| line != glyph.line) {
                output.push('\n');
            }
            line = Some(glyph.line);
            output.push_str(&glyph.text);
        }
        output
    }

    /// The words whose middle lies in an upright rectangle, on one line.
    pub fn words_in(&self, [left, bottom, right, top]: [f32; 4]) -> String {
        let mut output = String::new();
        let mut line = None;
        for glyph in &self.glyphs {
            let middle = |axis: usize| (glyph.quad[0][axis] + glyph.quad[2][axis]) / 2.0;
            if (left..=right).contains(&middle(0)) && (bottom..=top).contains(&middle(1)) {
                if line.is_some_and(|line| line != glyph.line) {
                    output.push(' ');
                }
                line = Some(glyph.line);
                output.push_str(&glyph.text);
            }
        }
        output
    }

    /// One box for each line of a range, turned with its text.
    pub fn quads(&self, range: Range<usize>) -> Vec<Quad> {
        let glyphs = self.glyphs.get(range).unwrap_or_default();
        glyphs
            .chunk_by(|a, b| a.line == b.line)
            .filter_map(|line| {
                // Spaces at the ends of a line are not worth marking.
                let filled = |glyph: &crate::LayoutGlyph| !glyph.text.trim().is_empty();
                let first = line.iter().position(filled)?;
                let last = line.iter().rposition(filled)?;
                let quads = line[first..=last]
                    .iter()
                    .map(|glyph| glyph.quad)
                    .collect::<Vec<_>>();
                let (along, up) = quads.iter().find_map(axes)?;
                let origin = quads.first()?[0];
                let [left, right] = extent(&quads, origin, along);
                let [bottom, top] = extent(&quads, origin, up);
                let corner = |x: f32, y: f32| {
                    [
                        origin[0] + along[0] * x + up[0] * y,
                        origin[1] + along[1] * x + up[1] * y,
                    ]
                };
                Some([
                    corner(left, bottom),
                    corner(right, bottom),
                    corner(right, top),
                    corner(left, top),
                ])
            })
            .collect()
    }

    /// Glyph ranges which read like the query. A line end counts as a space.
    pub fn find(&self, query: &str, match_case: bool) -> Vec<Range<usize>> {
        let mut needle = Vec::new();
        for value in query.trim().chars() {
            push(&mut needle, value, 0, match_case);
        }
        let mut hay = Vec::with_capacity(self.glyphs.len());
        let mut line = None;
        for (index, glyph) in self.glyphs.iter().enumerate() {
            if line.is_some_and(|line| line != glyph.line) {
                push(&mut hay, ' ', index, match_case);
            }
            line = Some(glyph.line);
            for value in glyph.text.chars() {
                push(&mut hay, value, index, match_case);
            }
        }
        let mut found = Vec::new();
        let mut start = 0;
        while !needle.is_empty() && start + needle.len() <= hay.len() && found.len() < MAX_MATCHES {
            let part = &hay[start..start + needle.len()];
            if part.iter().zip(&needle).all(|(a, b)| a.0 == b.0) {
                found.push(part[0].1..part[part.len() - 1].1 + 1);
                start += needle.len();
            } else {
                start += 1;
            }
        }
        found
    }
}

/// Add a character in the form used for comparing; runs of spaces become one.
fn push(output: &mut Vec<(char, usize)>, value: char, index: usize, match_case: bool) {
    if value.is_whitespace() {
        if output.last().is_none_or(|last| last.0 != ' ') {
            output.push((' ', index));
        }
    } else if match_case {
        output.push((value, index));
    } else {
        output.extend(value.to_lowercase().map(|value| (value, index)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LayoutGlyph;

    /// Lines of 10 point text, 6 points for each letter, turned by quarter circles.
    fn layout(lines: &[&str], turns: u32) -> PageLayout {
        let turn = |[x, y]: [f32; 2]| (0..turns).fold([x, y], |[x, y], _| [-y, x]);
        PageLayout {
            glyphs: lines
                .iter()
                .enumerate()
                .flat_map(|(line, text)| {
                    text.chars().enumerate().map(move |(index, value)| {
                        let (x, y) = (index as f32 * 6.0, 100.0 - line as f32 * 12.0);
                        LayoutGlyph {
                            text: value.into(),
                            quad: [[x, y], [x + 6.0, y], [x + 6.0, y + 10.0], [x, y + 10.0]]
                                .map(turn),
                            line: line as u32,
                        }
                    })
                })
                .collect(),
            truncated: false,
        }
    }

    #[test]
    fn a_pointer_chooses_the_nearest_gap_in_each_direction() {
        for turns in 0..4 {
            let page = layout(&["Hello big world", "again"], turns);
            let turn = |[x, y]: [f32; 2]| (0..turns).fold([x, y], |[x, y], _| [-y, x]);
            assert_eq!(page.caret(turn([1.0, 105.0])), Some(0));
            assert_eq!(page.caret(turn([5.0, 105.0])), Some(1));
            assert_eq!(page.caret(turn([-40.0, 105.0])), Some(0));
            assert_eq!(page.caret(turn([400.0, 105.0])), Some(15));
            // Beside the short line, though the long one is nearer.
            assert_eq!(page.caret(turn([80.0, 93.0])), Some(20));
            assert!(page.touches(turn([20.0, 103.0])));
            assert!(!page.touches(turn([20.0, 140.0])));
        }
        assert_eq!(PageLayout::default().caret([0.0, 0.0]), None);
    }

    #[test]
    fn words_lines_and_copied_text_follow_the_page() {
        let page = layout(&["It’s big, world", "again"], 0);
        assert_eq!(page.words(page.word(1)), "It’s");
        assert_eq!(page.words(page.word(4)), "It’s");
        assert_eq!(page.words(page.word(6)), "big");
        assert_eq!(page.words(page.word(999)), "again");
        assert_eq!(page.words(page.line(3)), "It’s big, world");
        assert_eq!(page.words(10..20), "world\nagain");
        assert_eq!(page.words(5..900), "");
        assert_eq!(page.words_in([19.0, 80.0, 61.0, 115.0]), "s big,  in");
        assert_eq!(PageLayout::default().word(3), 0..0);
        assert_eq!(PageLayout::default().line(3), 0..0);
    }

    #[test]
    fn each_line_gets_one_box_without_its_outer_spaces() {
        let page = layout(&["one two ", "three"], 0);
        assert_eq!(
            page.quads(3..13),
            [
                [[24.0, 100.0], [42.0, 100.0], [42.0, 110.0], [24.0, 110.0]],
                [[0.0, 88.0], [30.0, 88.0], [30.0, 98.0], [0.0, 98.0]],
            ]
        );
        let turned = layout(&["one"], 1).quads(0..3);
        assert_eq!(turned.len(), 1);
        for (corner, wanted) in
            turned[0]
                .iter()
                .zip([[-100.0, 0.0], [-100.0, 18.0], [-110.0, 18.0], [-110.0, 0.0]])
        {
            assert!((corner[0] - wanted[0]).abs() < 0.01 && (corner[1] - wanted[1]).abs() < 0.01);
        }
        assert!(page.quads(3..4).is_empty());
    }

    #[test]
    fn search_crosses_lines_and_follows_the_case_setting() {
        let page = layout(&["Big  world, big", "World"], 0);
        assert_eq!(page.find("big world", false), [0..10, 12..20]);
        assert_eq!(page.find("Big world", true).len(), 1);
        assert_eq!(page.find("WORLD", false).len(), 2);
        assert!(page.find("  ", false).is_empty());
        assert!(page.find("worlds", false).is_empty());
        assert_eq!(layout(&["İstanbul"], 0).find("istanbul", false).len(), 0);
        assert_eq!(layout(&["aaaa"], 0).find("aa", false), [0..2, 2..4]);
    }
}
