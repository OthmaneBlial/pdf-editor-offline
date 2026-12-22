//! Fit edited text into the lines of its paragraph.
//!
//! Text is handled as atoms: characters already on the page, which keep their
//! glyph and look wherever they go, and new ones, which look like a neighbour.

use super::blocks::{Block, Extent, starts_item};
use super::edit::{Editor, Item, built_in_has};
use super::lines::{Line, dot};
use super::{Alignment, TextStyle};
use crate::{Error, Result};
use std::ops::Range;

const MAX_ROWS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Atom {
    Old { line: usize, cell: usize },
    New { c: char, line: usize, cell: usize },
}

/// A line of the paragraph after the edit.
#[derive(Debug, Clone)]
struct Row {
    atoms: Vec<Atom>,
    changed: bool,
    /// The paragraph goes on: words may move between this row and the next.
    soft: bool,
}

/// An atom with its place along the row, before enlargement.
struct Placed {
    what: What,
    start: f64,
    end: f64,
    space: bool,
}

enum What {
    /// A space without a glyph.
    Gap,
    Old {
        line: usize,
        cell: usize,
    },
    New {
        item: Item,
        line: usize,
        cell: usize,
    },
}

pub(super) struct Flow<'a> {
    lines: &'a [&'a Line],
    extents: Vec<Extent>,
    alignment: Alignment,
    left: f64,
    right: f64,
    /// Width of the column of a lone line that does not start at the left.
    wide: Option<f64>,
    leading: f64,
    style: TextStyle,
    factor: f64,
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
        let mut wide = None;
        if let Some(room) = &block.room {
            // A lone line may grow up to a margin like the one on its left.
            let [left, _, edge, _] = editor.content.page;
            let margin = (block.column.start - left).clamp(0.0, 36.0);
            let margin = edge - margin;
            // Better, up to the edge of the text around it.
            let far = block.column.start + (margin - block.column.start) * 0.4;
            let shared = editor
                .edges
                .iter()
                .copied()
                .find(|edge| *edge > right - 1.0 && *edge > far);
            let limit = shared.unwrap_or(margin).min(margin).min(room.end);
            match block.alignment {
                Alignment::Left | Alignment::Justify => right = right.max(limit),
                Alignment::Right => wide = Some(right - room.start),
                Alignment::Center => {
                    let middle = (block.column.start + right) / 2.0;
                    let half = (middle - room.start)
                        .min(limit - middle)
                        .max(right - middle);
                    right = middle + half;
                    wide = Some(half * 2.0);
                }
            }
        } else if lines.len() == 1 {
            right = f64::INFINITY;
        }
        let space = (block.alignment == Alignment::Justify)
            .then(|| {
                lines
                    .iter()
                    .flat_map(|line| &line.cells)
                    .filter(|cell| cell.text == " ")
                    .map(|cell| cell.end - cell.start)
                    .reduce(f64::min)
            })
            .flatten()
            .map(|gap| gap.max(extents[0].size * 0.2));
        Self {
            left: extents.get(1).map_or_else(
                || {
                    let hang = if starts_item(&lines[0].text()) {
                        second_word(lines[0])
                    } else {
                        0.0
                    };
                    extents[0].start + hang * factor
                },
                |second| second.start,
            ),
            right,
            wide,
            extents,
            alignment: block.alignment,
            leading: block.leading,
            lines,
            style,
            factor,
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
        if let Some(wide) = self.wide {
            return wide;
        }
        match self.alignment {
            Alignment::Left | Alignment::Justify => self.right - self.start(row),
            Alignment::Center | Alignment::Right => {
                let starts = self.extents.iter().map(|line| line.start);
                self.right - starts.fold(f64::MAX, f64::min)
            }
        }
    }

    fn blank(&self, atom: &Atom) -> bool {
        match atom {
            Atom::Old { line, cell } => self.lines[*line].cells[*cell].text == " ",
            Atom::New { c, .. } => *c == ' ',
        }
    }

    /// Put atoms one after another. Neighbours of the page keep their distance.
    fn lay_out(
        &self,
        editor: &mut Editor,
        atoms: &[Atom],
        space: Option<f64>,
        lines: &[Option<&Line>],
    ) -> Result<Vec<Placed>> {
        let mut placed: Vec<Placed> = Vec::with_capacity(atoms.len());
        let mut pen = 0.0;
        let mut index = 0;
        while let Some(atom) = atoms.get(index) {
            match *atom {
                Atom::Old { line, cell } => {
                    let cells = &self.lines[line].cells;
                    let info = &cells[cell];
                    let follows = index
                        .checked_sub(1)
                        .and_then(|before| atoms.get(before))
                        .is_some_and(|before| {
                            matches!(before, Atom::Old { line: l, cell: c }
                                if *l == line && *c + 1 == cell)
                        });
                    let start = pen
                        + if follows {
                            info.start - cells[cell - 1].end
                        } else {
                            0.0
                        };
                    let blank = info.text == " ";
                    let width = space.filter(|_| blank).unwrap_or(info.end - info.start);
                    pen = start + width;
                    placed.push(Placed {
                        what: if info.glyph.is_some() {
                            What::Old { line, cell }
                        } else {
                            What::Gap
                        },
                        start,
                        end: pen,
                        space: blank,
                    });
                    index += 1;
                }
                Atom::New { line, cell, .. } => {
                    // Shape neighbours that look alike together.
                    let mut text = String::new();
                    while let Some(Atom::New {
                        c,
                        line: l,
                        cell: k,
                    }) = atoms.get(index)
                    {
                        if (*l, *k) != (line, cell) && !self.alike(editor, (*l, *k), (line, cell)) {
                            break;
                        }
                        text.push(*c);
                        index += 1;
                    }
                    let gaps = self.lines[line].cells.iter();
                    let gap = space.or_else(|| {
                        gaps.filter(|cell| cell.text == " ")
                            .map(|cell| cell.end - cell.start)
                            .reduce(f64::min)
                    });
                    let Some(host) = lines[line] else {
                        continue;
                    };
                    let start = pen;
                    for (from, to, item) in editor.typeset(&text, host, cell, self.style, gap)? {
                        pen = start + to;
                        let blank = item.as_ref().is_none_or(|item| item.shows(" "));
                        placed.push(Placed {
                            what: item.map_or(What::Gap, |item| What::New { item, line, cell }),
                            start: start + from,
                            end: pen,
                            space: blank,
                        });
                    }
                }
            }
        }
        Ok(placed)
    }

    fn alike(&self, editor: &Editor, a: (usize, usize), b: (usize, usize)) -> bool {
        editor.alike((self.lines[a.0], a.1), (self.lines[b.0], b.1))
    }

    /// Width on the page, new size included.
    fn width(&self, editor: &mut Editor, atoms: &[Atom]) -> Result<f64> {
        let lines: Vec<Option<&Line>> = self.lines.iter().map(|line| Some(*line)).collect();
        let placed = self.lay_out(editor, atoms, self.space, &lines)?;
        Ok(placed.last().map_or(0.0, |placed| placed.end) * self.factor)
    }

    /// Apply new text: match it with the old lines, let words flow, and record
    /// where every glyph goes.
    pub fn apply(&self, editor: &mut Editor, text: &str, offset: [f64; 2]) -> Result<()> {
        let old: Vec<String> = self.lines.iter().map(|line| line.text()).collect();
        // Blanks at the ends of a line show nothing.
        let new: Vec<&str> = text.split('\n').map(str::trim).collect();
        if new.len() > MAX_ROWS {
            return Err(Error::Limit("the new text has too many lines"));
        }
        let mut rows = if new.iter().all(|line| line.is_empty()) {
            Vec::new()
        } else {
            self.pair(&old, &new)
        };
        let new_face =
            self.style.bold.is_some() || self.style.italic.is_some() || self.style.family.is_some();
        if new_face {
            for row in &mut rows {
                self.type_again(&mut row.atoms);
            }
        }
        if new_face || self.factor != 1.0 {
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
        self.place(editor, &rows, offset)
    }

    /// Turn characters into new ones, to draw them with another font. Symbols
    /// the built-in fonts lack stay as they are.
    fn type_again(&self, atoms: &mut Vec<Atom>) {
        let old = std::mem::take(atoms);
        for atom in old {
            match atom {
                Atom::Old { line, cell } if built_in_has(&self.lines[line].cells[cell].text) => {
                    let text = &self.lines[line].cells[cell].text;
                    atoms.extend(text.chars().map(|c| Atom::New { c, line, cell }));
                }
                other => atoms.push(other),
            }
        }
    }

    /// Send words that do not fit to the next row, or take some back from it.
    fn fit(&self, editor: &mut Editor, rows: &mut Vec<Row>, index: usize) -> Result<()> {
        let limit = self.available(index) + self.extents[0].size * 0.05;
        if self.width(editor, &rows[index].atoms)? > limit {
            let words = self.words(&rows[index].atoms);
            // Longest beginning that fits, found by halving.
            let (mut fits, mut over) = (1, words.len());
            while over - fits > 1 {
                let middle = (fits + over) / 2;
                let part = &rows[index].atoms[..words[middle - 1].end];
                if self.width(editor, part)? > limit {
                    over = middle;
                } else {
                    fits = middle;
                }
            }
            if fits < words.len() {
                let rest = rows[index].atoms[words[fits].start..].to_vec();
                rows[index].atoms.truncate(words[fits - 1].end);
                if rows[index].soft && index + 1 < rows.len() {
                    let next = &mut rows[index + 1];
                    next.atoms = self.join(rest, &next.atoms);
                    next.changed = true;
                } else {
                    let row = &mut rows[index];
                    let added = Row {
                        atoms: rest,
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
        while rows[index].soft && index + 1 < rows.len() {
            let next = &rows[index + 1].atoms;
            let words = self.words(next);
            let Some(first) = words.first() else {
                rows[index].soft = rows[index + 1].soft;
                rows.remove(index + 1);
                continue;
            };
            let longer = self.join(rows[index].atoms.clone(), &next[first.clone()]);
            if self.width(editor, &longer)? > limit {
                break;
            }
            let start = words.get(1).map_or(next.len(), |word| word.start);
            rows[index].atoms = longer;
            rows[index + 1].atoms.drain(..start);
            rows[index + 1].changed = true;
        }
        Ok(())
    }

    fn words(&self, atoms: &[Atom]) -> Vec<Range<usize>> {
        let mut output: Vec<Range<usize>> = Vec::new();
        for (index, atom) in atoms.iter().enumerate() {
            if self.blank(atom) {
                continue;
            }
            match output.last_mut() {
                Some(last) if last.end == index => last.end += 1,
                _ => output.push(index..index + 1),
            }
        }
        output
    }

    fn letter(&self, atom: Option<&Atom>, last: bool) -> Option<char> {
        match *atom? {
            Atom::New { c, .. } => Some(c),
            Atom::Old { line, cell } => {
                let text = &self.lines[line].cells[cell].text;
                if last {
                    text.chars().next_back()
                } else {
                    text.chars().next()
                }
            }
        }
    }

    /// Join text broken over two lines, without the hyphen of a broken word.
    fn join(&self, mut first: Vec<Atom>, second: &[Atom]) -> Vec<Atom> {
        if let Some(like) = first.last().copied().filter(|_| !second.is_empty()) {
            let before = first.len().checked_sub(2).and_then(|at| first.get(at));
            let broken = matches!(
                self.letter(Some(&like), true),
                Some('-' | '\u{2010}' | '\u{AD}')
            ) && self.letter(before, true).is_some_and(char::is_lowercase)
                && self
                    .letter(second.first(), false)
                    .is_some_and(char::is_lowercase);
            if broken {
                first.pop();
            } else {
                let (Atom::Old { line, cell } | Atom::New { line, cell, .. }) = like;
                first.push(Atom::New { c: ' ', line, cell });
            }
        }
        first.extend_from_slice(second);
        first
    }

    /// Page point for a place along the lines and a distance below the corner.
    fn point(&self, up: [f64; 2], along: f64, down: f64) -> [f64; 2] {
        let direction = self.lines[0].direction;
        [0, 1].map(|axis| direction[axis] * along - up[axis] * down)
    }

    /// Give every row its place and hand its glyphs to the editor.
    fn place(&self, editor: &mut Editor, rows: &[Row], offset: [f64; 2]) -> Result<()> {
        let count = self.lines.len();
        let [u, v] = self.lines[0].direction;
        let above = editor.content.glyphs[self.lines[0].main()].above;
        let up = if dot(above, [-v, u]) < 0.0 {
            [v, -u]
        } else {
            [-v, u]
        };
        let mut used = std::collections::BTreeSet::new();
        for row in rows {
            used.extend(row.atoms.iter().filter_map(|atom| match atom {
                Atom::Old { line, cell } => Some((*line, *cell)),
                Atom::New { .. } => None,
            }));
        }
        // The same text may be drawn several times to look bold or shadowed.
        let copies = self.lines.iter().map(|line| line.copies.len()).max();
        for layer in 0..=copies.unwrap_or(0) {
            let lines: Vec<Option<&Line>> = self
                .lines
                .iter()
                .map(|line| match layer.checked_sub(1) {
                    None => Some(*line),
                    Some(copy) => line.copies.get(copy),
                })
                .collect();
            for (index, line) in lines.iter().enumerate() {
                for (at, cell) in line.iter().flat_map(|line| line.cells.iter().enumerate()) {
                    if let Some(glyph) = cell.glyph
                        && !used.contains(&(index, at))
                    {
                        editor.remove(glyph);
                    }
                }
            }
            for (index, row) in rows.iter().enumerate() {
                let same = !row.changed
                    && matches!(row.atoms.first(), Some(Atom::Old { line, .. }) if *line == index);
                if same && offset == [0.0; 2] && self.style.color.is_none() {
                    continue;
                }
                let slot = match self.extents.get(index) {
                    Some(slot) => slot.down,
                    None => {
                        self.extents[count - 1].down + self.leading * (index + 1 - count) as f64
                    }
                };
                let top = self.extents[0].down;
                let down = top + (slot - top) * self.factor;
                let space = if same { None } else { self.space };
                let mut placed = self.lay_out(editor, &row.atoms, space, &lines)?;
                let width = placed.last().map_or(0.0, |placed| placed.end) * self.factor;
                let available = self.available(index);
                let start = match self.alignment {
                    _ if same => self.extents[index].start,
                    Alignment::Left | Alignment::Justify => self.start(index),
                    Alignment::Right => self.right - width,
                    Alignment::Center => self.right - (available + width) / 2.0,
                };
                if self.alignment == Alignment::Justify
                    && !same
                    && row.soft
                    && index + 1 < rows.len()
                {
                    stretch(
                        &mut placed,
                        available / self.factor,
                        self.extents[0].size * 1.2,
                    );
                }
                self.record(editor, &lines, placed, (up, start, down), offset);
            }
        }
        Ok(())
    }

    fn record(
        &self,
        editor: &mut Editor,
        lines: &[Option<&Line>],
        placed: Vec<Placed>,
        (up, start, down): ([f64; 2], f64, f64),
        offset: [f64; 2],
    ) {
        let next = |from: usize| {
            placed[from..].iter().find_map(|placed| match placed.what {
                What::Old { line, cell } => lines[line]?.cells[cell].glyph,
                _ => None,
            })
        };
        let after: Vec<Option<usize>> = (0..placed.len()).map(next).collect();
        let mut previous = None;
        for (index, placed) in placed.into_iter().enumerate() {
            let (line, cell, item) = match placed.what {
                What::Gap => continue,
                What::Old { line, cell } => (line, cell, None),
                What::New { item, line, cell } => (line, cell, Some(item)),
            };
            let Some(drawn) = lines[line] else { continue };
            let Some(host) = drawn.nearest(cell) else {
                continue;
            };
            let glyph = &editor.content.glyphs[host];
            // Raised characters and shadows keep their distance.
            let main = &editor.content.glyphs[self.lines[line].main()];
            let height = dot(glyph.origin, up) - dot(main.origin, up);
            let aside = dot(drawn.origin, drawn.direction)
                - dot(self.lines[line].origin, self.lines[line].direction);
            let mut target = self.point(
                up,
                start + (placed.start + aside) * self.factor,
                down - height * self.factor,
            );
            target[0] += offset[0];
            target[1] += offset[1];
            match item {
                None => {
                    editor.keep(host, target, self.style.color, self.factor);
                    previous = Some(host);
                }
                Some(item) => {
                    // Write new text next to what it follows, for readers that
                    // take the order of the file.
                    let (host, before) = match (previous, after[index]) {
                        (Some(glyph), _) => (glyph, false),
                        (None, Some(glyph)) => (glyph, true),
                        (None, None) => (host, false),
                    };
                    let host = if editor.same_state(host, drawn.nearest(cell)) {
                        (host, before)
                    } else {
                        (drawn.nearest(cell).unwrap_or(host), false)
                    };
                    editor.add(host, item, target, self.style.color, self.factor);
                }
            }
        }
    }

    /// Lines that did not change stay; the others are matched word by word.
    fn pair(&self, old: &[String], new: &[&str]) -> Vec<Row> {
        let mut rows = Vec::new();
        let (mut from_old, mut from_new) = (0, 0);
        let mut same = common(old, new);
        same.push((old.len(), new.len()));
        for (i, j) in same {
            if j > from_new {
                self.compare(from_old..i, &new[from_new..j], &mut rows);
            }
            if i < old.len() {
                let cells = 0..self.lines[i].cells.len();
                rows.push(Row {
                    atoms: cells.map(|cell| Atom::Old { line: i, cell }).collect(),
                    changed: false,
                    soft: i + 1 < old.len(),
                });
            }
            (from_old, from_new) = (i + 1, j + 1);
        }
        rows
    }

    /// Find what stays in changed lines, so that untouched words keep their
    /// glyphs even on another line.
    fn compare(&self, lines: Range<usize>, new: &[&str], rows: &mut Vec<Row>) {
        const BREAK: &str = "\n";
        let mut places: Vec<(usize, Option<usize>)> = Vec::new();
        for line in lines.clone() {
            if line > lines.start {
                places.push((line, None));
            }
            places.extend((0..self.lines[line].cells.len()).map(|cell| (line, Some(cell))));
        }
        let old: Vec<&str> = places
            .iter()
            .map(|(line, cell)| {
                cell.map_or(BREAK, |cell| self.lines[*line].cells[cell].text.as_str())
            })
            .collect();
        let new: Vec<char> = new.join(BREAK).chars().collect();
        let old_words = tokens(old.iter().map(|text| matches!(*text, " " | BREAK)));
        let new_words = tokens(new.iter().map(|c| matches!(c, ' ' | '\n')));
        let old_text: Vec<String> = old_words.iter().map(|r| old[r.clone()].concat()).collect();
        let new_text: Vec<String> = new_words
            .iter()
            .map(|r| new[r.clone()].iter().collect())
            .collect();
        let mut same = common(&old_text, &new_text);
        same.push((old_text.len(), new_text.len()));

        let mut row = Row {
            atoms: Vec::new(),
            changed: true,
            soft: false,
        };
        let finish = |row: &mut Row, soft: bool, rows: &mut Vec<Row>| {
            let next = Row {
                atoms: Vec::new(),
                ..*row
            };
            let mut done = std::mem::replace(row, next);
            done.soft = soft;
            rows.push(done);
        };
        let (mut old_at, mut new_at) = (0, 0);
        for (i, j) in same {
            let old_end = old_words.get(i).map_or(old.len(), |word| word.start);
            let new_end = new_words.get(j).map_or(new.len(), |word| word.start);
            for part in replace(&old, old_at..old_end, &new[new_at..new_end]) {
                match part {
                    Part::Old(at) => match places[at] {
                        (line, Some(cell)) => row.atoms.push(Atom::Old { line, cell }),
                        (_, None) => finish(&mut row, true, rows),
                    },
                    // The writer broke the line here.
                    Part::New('\n', _) => finish(&mut row, false, rows),
                    Part::New(c, like) => {
                        let (line, cell) = self.model(&places, like, lines.start);
                        row.atoms.push(Atom::New { c, line, cell });
                    }
                }
            }
            if let (Some(word), Some(new_word)) = (old_words.get(i), new_words.get(j)) {
                for at in word.clone() {
                    match places[at] {
                        (line, Some(cell)) => row.atoms.push(Atom::Old { line, cell }),
                        (_, None) => finish(&mut row, true, rows),
                    }
                }
                (old_at, new_at) = (word.end, new_word.end);
            }
        }
        // The last changed line runs on as before.
        let soft = !lines.is_empty() && lines.end < self.lines.len();
        finish(&mut row, soft, rows);
    }

    /// Cell whose look new text takes.
    fn model(
        &self,
        places: &[(usize, Option<usize>)],
        like: usize,
        first: usize,
    ) -> (usize, usize) {
        let near = like.min(places.len().saturating_sub(1));
        (0..=near)
            .rev()
            .chain(near + 1..places.len())
            .find_map(|at| {
                let (line, cell) = *places.get(at)?;
                Some((line, cell?))
            })
            .unwrap_or_else(|| {
                // Lines added between others look like the one before them.
                let line = first.saturating_sub(1).min(self.lines.len() - 1);
                (line, self.lines[line].cells.len() - 1)
            })
    }
}

/// Where the text of a list item starts, after its bullet or number.
fn second_word(line: &Line) -> f64 {
    let mut cells = line.cells.iter().skip_while(|cell| cell.text != " ");
    cells
        .find(|cell| cell.text != " ")
        .map_or(0.0, |cell| cell.start)
}

/// Spread the words so that a line is as wide as its column. A line much too
/// short is left alone.
fn stretch(placed: &mut [Placed], width: f64, largest: f64) {
    let spaces = placed.iter().filter(|placed| placed.space).count();
    let end = placed.last().map_or(0.0, |placed| placed.end);
    let extra = (width - end) / spaces.max(1) as f64;
    if spaces == 0 || extra > largest {
        return;
    }
    let mut shift = 0.0;
    for placed in placed {
        placed.start += shift;
        if placed.space {
            shift += extra;
        }
        placed.end += shift;
    }
}

/// Split into words and the single spaces between them.
fn tokens(blanks: impl Iterator<Item = bool>) -> Vec<Range<usize>> {
    let mut output: Vec<Range<usize>> = Vec::new();
    let mut after_blank = true;
    for (index, blank) in blanks.enumerate() {
        match output.last_mut() {
            Some(last) if !blank && !after_blank => last.end = index + 1,
            _ => output.push(index..index + 1),
        }
        after_blank = blank;
    }
    output
}

/// Longest common list, as pairs of places, preferring the beginning.
fn common<A: AsRef<str>, B: AsRef<str>>(old: &[A], new: &[B]) -> Vec<(usize, usize)> {
    const LARGEST: usize = 4_000_000;
    let equal = |i: usize, j: usize| old[i].as_ref() == new[j].as_ref();
    let shorter = old.len().min(new.len());
    let head = (0..shorter).take_while(|at| equal(*at, *at)).count();
    let tail = (0..shorter - head)
        .take_while(|at| equal(old.len() - 1 - at, new.len() - 1 - at))
        .count();
    let (rows, width) = (old.len() - head - tail, new.len() - head - tail + 1);
    let mut output: Vec<(usize, usize)> = (0..head).map(|at| (at, at)).collect();
    if (rows + 1) * width <= LARGEST {
        let mut table = vec![0u32; (rows + 1) * width];
        for i in (0..rows).rev() {
            for j in (0..width - 1).rev() {
                table[i * width + j] = if equal(head + i, head + j) {
                    table[(i + 1) * width + j + 1] + 1
                } else {
                    table[(i + 1) * width + j].max(table[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < rows && j + 1 < width {
            if equal(head + i, head + j) {
                output.push((head + i, head + j));
                i += 1;
                j += 1;
            } else if table[(i + 1) * width + j] >= table[i * width + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    output.extend(
        (0..tail)
            .rev()
            .map(|at| (old.len() - 1 - at, new.len() - 1 - at)),
    );
    output
}

enum Part {
    Old(usize),
    /// A new character and the old place it resembles.
    New(char, usize),
}

/// Replace a range by characters, keeping what both ends share.
fn replace(old: &[&str], range: Range<usize>, new: &[char]) -> Vec<Part> {
    let matches = |at: usize, new: &[char]| old[at].chars().eq(new.iter().copied());
    let count = |at: usize| old[at].chars().count();
    let (mut start, mut end) = (range.start, range.end);
    let (mut from, mut to) = (0, new.len());
    let mut parts = Vec::new();
    // A cell can hold several characters, such as a joined "fi".
    while start < end
        && from + count(start) <= to
        && matches(start, &new[from..from + count(start)])
    {
        from += count(start);
        parts.push(Part::Old(start));
        start += 1;
    }
    let mut tail = Vec::new();
    while start < end
        && from + count(end - 1) <= to
        && matches(end - 1, &new[to - count(end - 1)..to])
    {
        end -= 1;
        to -= count(end);
        tail.push(Part::Old(end));
    }
    let like = if start < end {
        start
    } else {
        start.saturating_sub(1)
    };
    parts.extend(new[from..to].iter().map(|c| Part::New(*c, like)));
    parts.extend(tail.into_iter().rev());
    parts
}
