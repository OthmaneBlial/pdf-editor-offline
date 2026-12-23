//! Match an edited text with the lines it comes from, word by word.

use std::ops::Range;

/// A character of the edited text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Atom {
    /// Still on the page: it keeps its glyph and look wherever it goes.
    Old { line: usize, cell: usize },
    /// New, and looks like this neighbour.
    New { c: char, line: usize, cell: usize },
}

/// A line of the paragraph after the edit.
#[derive(Debug, Clone)]
pub(super) struct Row {
    pub atoms: Vec<Atom>,
    pub changed: bool,
    /// Words may move between this row and the next.
    pub soft: bool,
}

impl Row {
    /// Line that most of the characters come from.
    pub fn main_line(&self) -> Option<usize> {
        let mut counts = std::collections::BTreeMap::new();
        for atom in &self.atoms {
            let (Atom::Old { line, .. } | Atom::New { line, .. }) = atom;
            *counts.entry(*line).or_insert(0usize) += 1;
        }
        let most = counts.values().copied().max()?;
        counts
            .into_iter()
            .find(|(_, count)| *count == most)
            .map(|(line, _)| line)
    }
}

/// A line before the edit.
pub(super) struct Source<'a> {
    /// One or more characters each, as the page draws them.
    pub cells: Vec<&'a str>,
    /// The line was full, and its sentence goes on in the next one.
    pub runs_on: bool,
}

/// One row for each line of the new text. Lines that did not change stay; the
/// others are matched word by word.
pub(super) fn rows(old: &[Source], new: &[&str]) -> Vec<Row> {
    let lines: Vec<String> = old.iter().map(|line| line.cells.concat()).collect();
    let mut rows = Vec::new();
    let (mut from_old, mut from_new) = (0, 0);
    let mut same = common(&lines, new);
    same.push((old.len(), new.len()));
    for (i, j) in same {
        if j > from_new {
            compare(old, from_old..i, &new[from_new..j], &mut rows);
        }
        if let Some(line) = old.get(i) {
            let cells = 0..line.cells.len();
            rows.push(Row {
                atoms: cells.map(|cell| Atom::Old { line: i, cell }).collect(),
                changed: false,
                soft: line.runs_on,
            });
        }
        (from_old, from_new) = (i + 1, j + 1);
    }
    rows
}

/// Find what stays in changed lines, so that untouched words keep their
/// glyphs even on another line.
fn compare(source: &[Source], lines: Range<usize>, new: &[&str], rows: &mut Vec<Row>) {
    const BREAK: &str = "\n";
    let mut places: Vec<(usize, Option<usize>)> = Vec::new();
    for line in lines.clone() {
        if line > lines.start {
            places.push((line, None));
        }
        places.extend((0..source[line].cells.len()).map(|cell| (line, Some(cell))));
    }
    let old: Vec<&str> = places
        .iter()
        .map(|(line, cell)| cell.map_or(BREAK, |cell| source[*line].cells[cell]))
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
                    // The place of a break is the line after it.
                    (line, None) => finish(&mut row, source[line - 1].runs_on, rows),
                },
                // The writer broke the line here.
                Part::New('\n', _) => finish(&mut row, false, rows),
                Part::New(c, like) => {
                    let (line, cell) = model(source, &places, like, lines.start);
                    row.atoms.push(Atom::New { c, line, cell });
                }
            }
        }
        if let (Some(word), Some(new_word)) = (old_words.get(i), new_words.get(j)) {
            for at in word.clone() {
                match places[at] {
                    (line, Some(cell)) => row.atoms.push(Atom::Old { line, cell }),
                    // The place of a break is the line after it.
                    (line, None) => finish(&mut row, source[line - 1].runs_on, rows),
                }
            }
            (old_at, new_at) = (word.end, new_word.end);
        }
    }
    // The last changed line runs on as before.
    let soft = !lines.is_empty() && source[lines.end - 1].runs_on;
    finish(&mut row, soft, rows);
}

/// Cell whose look new text takes.
fn model(
    source: &[Source],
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
            let line = first.saturating_sub(1).min(source.len() - 1);
            (line, source[line].cells.len() - 1)
        })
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
