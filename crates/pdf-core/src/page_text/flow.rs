//! Fit edited text into the lines of its paragraph.

use super::blocks::{Block, Extent};
use super::edit::{Editor, Layout, Piece, compare};
use super::lines::{Line, dot};
use super::{Alignment, TextStyle};
use crate::{Error, Result};

const MAX_ROWS: usize = 2_000;

/// A line of the paragraph after the edit.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    /// Line it comes from, if any.
    old: Option<usize>,
    /// Line whose look new text takes.
    like: usize,
    text: String,
    changed: bool,
    /// The paragraph goes on: words may move between this row and the next.
    soft: bool,
}

pub(super) struct Flow<'a> {
    lines: &'a [&'a Line],
    extents: Vec<Extent>,
    alignment: Alignment,
    left: f64,
    right: f64,
    leading: f64,
    style: TextStyle,
    factor: f64,
    /// Words may move from one line to another.
    flows: bool,
    /// Width of a space before justification.
    space: Option<f64>,
}

impl<'a> Flow<'a> {
    pub fn new(
        editor: &Editor,
        block: &Block,
        lines: &'a [&'a Line],
        style: TextStyle,
        factor: f64,
    ) -> Self {
        let extents: Vec<Extent> = lines
            .iter()
            .map(|line| editor.content.extent(line))
            .collect();
        let mut right = block.column.end;
        if lines.len() == 1 && lines[0].direction[0] > 0.9999 {
            // A lone line may grow up to a margin like the one on its left.
            let [left, _, edge, _] = editor.page;
            let margin = (block.column.start - left).clamp(0.0, 36.0);
            right = right.max(edge - margin);
        } else if lines.len() == 1 {
            right = f64::INFINITY;
        }
        // Letters the file does not name cannot be typed on another line.
        let unnamed = lines
            .iter()
            .flat_map(|line| &line.cells)
            .any(|cell| cell.text.contains(char::REPLACEMENT_CHARACTER));
        let gaps = || {
            lines
                .iter()
                .flat_map(|line| &line.cells)
                .filter(|cell| cell.text == " ")
                .map(|cell| cell.end - cell.start)
        };
        let space = (block.alignment == Alignment::Justify)
            .then(|| gaps().reduce(f64::min))
            .flatten()
            .map(|gap| gap.max(extents[0].size * 0.2));
        Self {
            left: extents.get(1).unwrap_or(&extents[0]).start,
            right,
            extents,
            alignment: block.alignment,
            leading: block.leading,
            lines,
            style,
            factor,
            flows: !unnamed,
            space,
        }
    }

    /// Start of a row's column.
    fn start(&self, row: usize) -> f64 {
        if row == 0 {
            self.extents[0].start
        } else {
            self.left
        }
    }

    fn available(&self, row: usize) -> f64 {
        match self.alignment {
            Alignment::Left | Alignment::Justify => self.right - self.start(row),
            Alignment::Center | Alignment::Right => {
                let start = self
                    .extents
                    .iter()
                    .map(|line| line.start)
                    .fold(f64::MAX, f64::min);
                self.right - start
            }
        }
    }

    fn restyled(&self) -> bool {
        self.style.bold.is_some()
            || self.style.italic.is_some()
            || self.style.family.is_some()
            || self.factor != 1.0
    }

    fn lay_out(&self, editor: &mut Editor, row: &Row, space: Option<f64>) -> Result<Layout> {
        let line = self.lines[row.old.unwrap_or(row.like)];
        let pieces = if row.old.is_some() {
            compare(line, &row.text)
        } else {
            vec![Piece::Insert {
                text: row.text.clone(),
                replaces: line.cells.len()..line.cells.len(),
                like: line.cells.len() - 1,
            }]
        };
        let mut layout = editor.lay_out(line, pieces, self.style, space)?;
        if row.old.is_none() {
            // Laid out after its model; start from the edge instead.
            let first = layout.placed.first().map_or(0.0, |placed| placed.start);
            for placed in &mut layout.placed {
                placed.start -= first;
                placed.end -= first;
            }
        }
        Ok(layout)
    }

    /// Width on the page, new size included.
    fn width(&self, editor: &mut Editor, row: &Row) -> Result<f64> {
        Ok(self.lay_out(editor, row, self.space)?.width() * self.factor)
    }

    /// Match the new lines with the old ones, then move words where they fit.
    pub fn rows(&self, editor: &mut Editor, text: &str) -> Result<Vec<Row>> {
        let old: Vec<String> = self.lines.iter().map(|line| line.text()).collect();
        // Blanks at the ends of a line show nothing.
        let new: Vec<&str> = text.split('\n').map(str::trim).collect();
        if new.len() > MAX_ROWS {
            return Err(Error::Limit("the new text has too many lines"));
        }
        if new.iter().all(|line| line.is_empty()) {
            return Ok(Vec::new());
        }
        let mut rows = pair(&old, &new);
        if self.restyled() {
            for row in &mut rows {
                row.changed = true;
            }
        }
        let mut index = 0;
        while index < rows.len() {
            if rows[index].changed {
                self.fit(editor, &mut rows, index)?;
            }
            index += 1;
            if rows.len() > MAX_ROWS {
                return Err(Error::Limit("the new text has too many lines"));
            }
        }
        Ok(rows)
    }

    /// Send words that do not fit to the next row, or take some back from it.
    fn fit(&self, editor: &mut Editor, rows: &mut Vec<Row>, index: usize) -> Result<()> {
        let limit = self.available(index) + self.extents[0].size * 0.05;
        if self.flows && self.width(editor, &rows[index])? > limit {
            let words: Vec<String> = rows[index].text.split(' ').map(str::to_owned).collect();
            // Longest beginning that fits, found by halving.
            let (mut fits, mut over) = (1, words.len());
            while over - fits > 1 {
                let middle = (fits + over) / 2;
                let part = Row {
                    text: words[..middle].join(" "),
                    ..rows[index].clone()
                };
                if self.width(editor, &part)? > limit {
                    over = middle;
                } else {
                    fits = middle;
                }
            }
            if fits < words.len() {
                let rest = words[fits..].join(" ");
                rows[index].text = words[..fits].join(" ");
                if rows[index].soft && index + 1 < rows.len() {
                    let next = &mut rows[index + 1];
                    next.text = join(&rest, &next.text);
                    next.changed = true;
                } else {
                    let row = &mut rows[index];
                    let added = Row {
                        old: None,
                        like: row.old.unwrap_or(row.like),
                        text: rest,
                        changed: true,
                        soft: row.soft,
                    };
                    row.soft = true;
                    rows.insert(index + 1, added);
                }
            }
            return Ok(());
        }
        // Room left: take words from the rest of the paragraph.
        while self.flows && rows[index].soft && index + 1 < rows.len() {
            let next = &rows[index + 1];
            let (word, rest) = match next.text.split_once(' ') {
                Some((word, rest)) => (word.to_owned(), rest.to_owned()),
                None => (next.text.clone(), String::new()),
            };
            let longer = Row {
                text: join(&rows[index].text, &word),
                ..rows[index].clone()
            };
            if self.width(editor, &longer)? > limit {
                break;
            }
            rows[index].text = longer.text;
            if rest.is_empty() {
                rows[index].soft = rows[index + 1].soft;
                rows.remove(index + 1);
            } else {
                rows[index + 1].text = rest;
                rows[index + 1].changed = true;
            }
        }
        Ok(())
    }

    /// Give every row its place and hand it to the editor.
    pub fn place(&self, editor: &mut Editor, rows: &[Row], offset: [f64; 2]) -> Result<()> {
        let count = self.lines.len();
        let top = self.extents[0].down;
        for line in 0..count {
            if !rows.iter().any(|row| row.old == Some(line)) {
                for line in std::iter::once(self.lines[line]).chain(&self.lines[line].copies) {
                    let nothing = Layout { placed: Vec::new() };
                    editor.record(line, nothing, None, 1.0, [0.0; 2]);
                }
            }
        }
        for (index, row) in rows.iter().enumerate() {
            let model = row.old.unwrap_or(row.like);
            let extent = self.extents[model];
            let down = match self.extents.get(index) {
                Some(slot) => slot.down,
                None => self.extents[count - 1].down + self.leading * (index + 1 - count) as f64,
            };
            let down = top + (down - top) * self.factor;
            let still = !row.changed && row.old == Some(index);
            if still && offset == [0.0; 2] && self.style.color.is_none() {
                continue;
            }
            let (start, stretch) = if still {
                (extent.start, None)
            } else {
                let width = self.width(editor, row)?;
                let available = self.available(index);
                match self.alignment {
                    Alignment::Left => (self.start(index), None),
                    Alignment::Justify if row.soft && index + 1 < rows.len() => {
                        (self.start(index), Some(available))
                    }
                    Alignment::Justify => (self.start(index), None),
                    Alignment::Right => (self.right - width, None),
                    Alignment::Center => (self.right - (available + width) / 2.0, None),
                }
            };
            let line = self.lines[model];
            let twins = std::iter::once(line).chain(&line.copies);
            for twin in twins {
                let single = Flow {
                    lines: &[twin],
                    extents: self.extents.clone(),
                    ..*self
                };
                let row = Row {
                    old: row.old.map(|_| 0),
                    like: 0,
                    ..row.clone()
                };
                let space = if still { None } else { self.space };
                let mut layout = single.lay_out(editor, &row, space)?;
                if let Some(available) = stretch {
                    let width = layout.width();
                    let spaces = layout.placed.iter().filter(|placed| placed.space).count();
                    let target = available / self.factor;
                    // Never tear a line apart that is much too short.
                    if (target - width) / spaces.max(1) as f64 <= extent.size * 1.2 {
                        layout.stretch(target);
                    }
                }
                let along = start - extent.start;
                let up = extent.down - down;
                let [u, v] = line.direction;
                let sign = if self.upright(editor, line) {
                    1.0
                } else {
                    -1.0
                };
                let shift = [
                    offset[0] + u * along - v * up * sign,
                    offset[1] + v * along + u * up * sign,
                ];
                if row.old.is_none() {
                    // The model stays; only the new text is written beside it.
                    editor.record_beside(twin, layout, self.style.color, self.factor, shift);
                } else {
                    editor.record(twin, layout, self.style.color, self.factor, shift);
                }
            }
        }
        Ok(())
    }

    fn upright(&self, editor: &Editor, line: &Line) -> bool {
        let above = editor.content.glyphs[line.main()].above;
        dot(above, [-line.direction[1], line.direction[0]]) >= 0.0
    }
}

/// Join text broken over two lines, without the hyphen of a broken word.
fn join(first: &str, second: &str) -> String {
    let broken = first
        .strip_suffix(['-', '\u{2010}', '\u{AD}'])
        .filter(|word| {
            word.chars().last().is_some_and(char::is_lowercase)
                && second.chars().next().is_some_and(char::is_lowercase)
        });
    match broken {
        Some(word) => format!("{word}{second}"),
        None if first.is_empty() => second.to_owned(),
        None if second.is_empty() => first.to_owned(),
        None => format!("{first} {second}"),
    }
}

/// Lines that did not change keep their place in the list; the others are
/// matched in order.
fn pair(old: &[String], new: &[&str]) -> Vec<Row> {
    let width = new.len() + 1;
    let mut table = vec![0u32; (old.len() + 1) * width];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            table[i * width + j] = if old[i] == new[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut rows = Vec::new();
    let (mut i, mut j) = (0, 0);
    loop {
        let (from_old, from_new) = (i, j);
        while i < old.len() || j < new.len() {
            if i < old.len() && j < new.len() && old[i] == new[j] {
                break;
            }
            if j == new.len()
                || i < old.len() && table[(i + 1) * width + j] >= table[i * width + j + 1]
            {
                i += 1;
            } else {
                j += 1;
            }
        }
        let same_count = i - from_old == j - from_new;
        for index in from_new..j {
            let line = from_old + index - from_new;
            let known = line < i;
            rows.push(Row {
                old: known.then_some(line),
                like: if known {
                    line
                } else {
                    i.saturating_sub(1).min(old.len() - 1)
                },
                text: new[index].to_owned(),
                changed: true,
                // The last changed line runs on as before; added breaks stay.
                soft: (same_count || index + 1 == j) && i > from_old && {
                    let end = if same_count { line + 1 } else { i };
                    end < old.len()
                },
            });
        }
        if i == old.len() && j == new.len() {
            return rows;
        }
        rows.push(Row {
            old: Some(i),
            like: i,
            text: old[i].clone(),
            changed: false,
            soft: i + 1 < old.len(),
        });
        i += 1;
        j += 1;
    }
}
