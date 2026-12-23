//! Fit edited text into the lines of its paragraph.
//!
//! Text is handled as atoms: characters already on the page, which keep their
//! glyph and look wherever they go, and new ones, which look like a neighbour.

use super::blocks::{Block, Extent};
use super::edit::{Editor, Item, built_in_has};
use super::lines::{Line, dot};
use super::matching::{self, Atom, Row};
use super::{Alignment, TextStyle};
use crate::{Error, Result};
use std::ops::Range;

const MAX_ROWS: usize = 2_000;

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
    /// Widest line that fits.
    width: f64,
    runs_on: Vec<bool>,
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
        let space = (block.alignment == Alignment::Justify)
            .then(|| lines.iter().flat_map(|line| line.blanks()).reduce(f64::min))
            .flatten()
            .map(|gap| gap.max(extents[0].size * 0.2));
        Self {
            left: extents[0].start + block.indent * if lines.len() == 1 { factor } else { 1.0 },
            right: block.column.end + block.room[1],
            width: block.column.end - block.column.start + block.room[0] + block.room[1],
            runs_on: block.runs_on.clone(),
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
        match self.alignment {
            Alignment::Left | Alignment::Justify => self.right - self.start(row),
            Alignment::Center | Alignment::Right => self.width,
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
                    let blank = info.text == " ";
                    // What stretched the blanks of a full line can stand beside them.
                    let stretched = space.is_some()
                        && (blank || cell.checked_sub(1).is_some_and(|at| cells[at].text == " "));
                    let start = pen
                        + if follows && !stretched {
                            info.start - cells[cell - 1].end
                        } else {
                            0.0
                        };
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
                    let gap = space.or_else(|| self.lines[line].blanks().reduce(f64::min));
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
        let old: Vec<matching::Source> = self
            .lines
            .iter()
            .zip(&self.runs_on)
            .map(|(line, runs_on)| matching::Source {
                cells: line.cells.iter().map(|cell| cell.text.as_str()).collect(),
                runs_on: *runs_on,
            })
            .collect();
        // Blanks at the ends of a line show nothing.
        let new: Vec<&str> = text.split('\n').map(str::trim).collect();
        if new.len() > MAX_ROWS {
            return Err(Error::Limit("the new text has too many lines"));
        }
        let mut rows = if new.iter().all(|line| line.is_empty()) {
            Vec::new()
        } else {
            matching::rows(&old, &new)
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
