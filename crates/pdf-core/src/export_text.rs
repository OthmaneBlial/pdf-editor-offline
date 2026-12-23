//! The text of a document as a plain text or Markdown file.

use crate::page_text::{TextBlock, TextLine};
use crate::{Error, MAX_INPUT_BYTES, PdfDocument, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextFormat {
    Plain,
    Markdown,
}

enum Piece {
    Paragraph(TextBlock),
    /// Cells that stand side by side.
    Row(Vec<String>),
    /// Text of a page whose structure cannot be read.
    Raw(String),
}

const BULLETS: [char; 9] = ['•', '◦', '▪', '▫', '●', '○', '■', '‣', '\u{f0b7}'];

/// Lines of a paragraph, joined where the sentence runs on. A hyphen that splits a
/// word at the end of a line goes away.
fn paragraph(lines: &[TextLine]) -> String {
    let mut text = String::new();
    for (index, line) in lines.iter().enumerate() {
        let words = line.text.trim();
        if index > 0 && lines[index - 1].runs_on {
            let splits_word = words.chars().next().is_some_and(char::is_lowercase)
                && text
                    .strip_suffix(['-', '\u{ad}', '‐'])
                    .is_some_and(|before| before.ends_with(char::is_alphabetic));
            if splits_word {
                text.pop();
            } else if !text.ends_with('-') {
                text.push(' ');
            }
        } else if index > 0 {
            text.push('\n');
        }
        text.push_str(words);
    }
    text.replace('\u{ad}', "")
}

fn side_by_side(left: &TextBlock, right: &TextBlock) -> bool {
    let ([a], [b]) = (left.lines.as_slice(), right.lines.as_slice()) else {
        return false;
    };
    (a.baseline[1] - b.baseline[1]).abs() < 2.0 && b.quad[0][0] >= a.quad[1][0] - 1.0
}

fn pieces(blocks: Vec<TextBlock>) -> Vec<Piece> {
    let mut output = Vec::new();
    let mut row: Vec<TextBlock> = Vec::new();
    let mut flush = |row: &mut Vec<TextBlock>| match row.len() {
        0 => {}
        1 => output.extend(row.pop().map(Piece::Paragraph)),
        _ => output.push(Piece::Row(
            row.drain(..).map(|block| paragraph(&block.lines)).collect(),
        )),
    };
    for block in blocks {
        if block.lines.iter().all(|line| line.text.trim().is_empty()) {
            continue;
        }
        if !row.last().is_some_and(|last| side_by_side(last, &block)) {
            flush(&mut row);
        }
        row.push(block);
    }
    flush(&mut row);
    output
}

fn escaped(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            // Two spaces keep the line break.
            output.push_str("  \n");
        }
        if line.starts_with(['#', '>', '+', '-', '=']) {
            output.push('\\');
        }
        for c in line.chars() {
            if matches!(c, '\\' | '*' | '_' | '`' | '<' | '[' | ']' | '|') {
                output.push('\\');
            }
            output.push(c);
        }
    }
    output
}

/// Letter size of most of the text, in tenths of a point.
fn body_size(pages: &[Vec<Piece>]) -> i64 {
    let mut sizes = BTreeMap::<i64, usize>::new();
    for piece in pages.iter().flatten() {
        if let Piece::Paragraph(block) = piece {
            let letters: usize = block.lines.iter().map(|line| line.text.len()).sum();
            *sizes.entry(tenths(block.size)).or_default() += letters;
        }
    }
    sizes
        .into_iter()
        .max_by_key(|(_, letters)| *letters)
        .map_or(0, |(size, _)| size)
}

fn tenths(size: f64) -> i64 {
    (size * 10.0).round() as i64
}

fn is_title(block: &TextBlock, body: i64) -> bool {
    block.lines.len() <= 3 && tenths(block.size) * 100 >= body * 115
}

fn markdown_block(block: &TextBlock, body: i64, titles: &[i64], output: &mut String) {
    let text = paragraph(&block.lines);
    if is_title(block, body) {
        let level = titles
            .iter()
            .position(|size| *size == tenths(block.size))
            .unwrap_or(2)
            .min(2);
        output.push_str(&"#".repeat(level + 1));
        output.push(' ');
        output.push_str(&escaped(&text).replace("  \n", " "));
        return;
    }
    let mut items = false;
    for (index, line) in text.split('\n').enumerate() {
        if let Some(item) = line.strip_prefix(BULLETS) {
            if index > 0 {
                output.push('\n');
            }
            output.push_str("- ");
            output.push_str(&escaped(item.trim_start()));
            items = true;
        } else {
            if index > 0 {
                output.push_str(if items { "\n  " } else { "  \n" });
            }
            let line = escaped(line);
            if block.bold && !line.trim().is_empty() {
                output.push_str("**");
                output.push_str(&line);
                output.push_str("**");
            } else {
                output.push_str(&line);
            }
        }
    }
}

fn markdown(pages: &[Vec<Piece>]) -> String {
    let body = body_size(pages);
    let mut titles = pages
        .iter()
        .flatten()
        .filter_map(|piece| match piece {
            Piece::Paragraph(block) if is_title(block, body) => Some(tenths(block.size)),
            _ => None,
        })
        .collect::<Vec<_>>();
    titles.sort_unstable_by(|a, b| b.cmp(a));
    titles.dedup();
    let mut output = String::new();
    for page in pages {
        let mut index = 0;
        while index < page.len() {
            if !output.is_empty() {
                output.push_str("\n\n");
            }
            match &page[index] {
                Piece::Paragraph(block) => markdown_block(block, body, &titles, &mut output),
                Piece::Raw(text) => output.push_str(&escaped(text.trim())),
                Piece::Row(first) => {
                    let rows = page[index..]
                        .iter()
                        .map_while(|piece| match piece {
                            Piece::Row(cells) if cells.len() == first.len() => Some(cells),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    for (number, cells) in rows.iter().enumerate() {
                        if rows.len() == 1 {
                            // One row alone is no table.
                            let cells = cells.iter().map(|cell| escaped(cell));
                            output.push_str(&cells.collect::<Vec<_>>().join("   "));
                            break;
                        }
                        output.push('|');
                        for cell in *cells {
                            output.push(' ');
                            output.push_str(&escaped(cell).replace("  \n", " "));
                            output.push_str(" |");
                        }
                        if number == 0 {
                            output.push_str("\n|");
                            output.push_str(&" --- |".repeat(first.len()));
                        }
                        if number + 1 < rows.len() {
                            output.push('\n');
                        }
                    }
                    index += rows.len() - 1;
                }
            }
            index += 1;
        }
    }
    output.push('\n');
    output
}

fn plain(pages: &[Vec<Piece>]) -> String {
    let mut output = String::new();
    for page in pages {
        let mut row_before = false;
        for piece in page {
            let row = matches!(piece, Piece::Row(_));
            if !output.is_empty() {
                output.push_str(if row && row_before { "\n" } else { "\n\n" });
            }
            row_before = row;
            match piece {
                Piece::Paragraph(block) => output.push_str(&paragraph(&block.lines)),
                Piece::Raw(text) => output.push_str(text.trim()),
                Piece::Row(cells) => {
                    let cells = cells.iter().map(|cell| cell.replace('\n', " "));
                    output.push_str(&cells.collect::<Vec<_>>().join("\t"));
                }
            }
        }
    }
    output.push('\n');
    output
}

impl PdfDocument {
    /// The text of these pages with paragraphs joined. Markdown also gets titles from
    /// larger letters, lists from bullets and tables from cells side by side.
    pub fn export_text(&self, pages: &[u32], format: TextFormat) -> Result<String> {
        self.validate_selection(pages)?;
        let mut read = Vec::with_capacity(pages.len());
        let mut size = 0usize;
        for page in pages {
            let found = match self.page_text(*page) {
                Ok(text) => pieces(text.blocks),
                Err(_) => vec![Piece::Raw(self.extract_text(&[*page])?)],
            };
            for piece in &found {
                size += match piece {
                    Piece::Paragraph(block) => block.lines.iter().map(|line| line.text.len()).sum(),
                    Piece::Row(cells) => cells.iter().map(String::len).sum(),
                    Piece::Raw(text) => text.len(),
                };
            }
            if size > MAX_INPUT_BYTES / 4 {
                return Err(Error::Limit("the text exceeds 32 MiB"));
            }
            read.push(found);
        }
        Ok(match format {
            TextFormat::Plain => plain(&read),
            TextFormat::Markdown => markdown(&read),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::page_text::{Alignment, Family};

    fn block(size: f64, at: [f64; 2], lines: &[(&str, bool)]) -> TextBlock {
        TextBlock {
            id: 0,
            lines: lines
                .iter()
                .enumerate()
                .map(|(index, (text, runs_on))| {
                    let y = at[1] - index as f64 * size * 1.2;
                    let right = at[0] + text.len() as f64 * size / 2.0;
                    TextLine {
                        text: (*text).into(),
                        baseline: [at[0], y],
                        quad: [[at[0], y], [right, y], [right, y + size], [at[0], y + size]],
                        places: vec![],
                        runs_on: *runs_on,
                    }
                })
                .collect(),
            alignment: Alignment::Left,
            room: [0.0; 2],
            indent: 0.0,
            size,
            color: None,
            font: String::new(),
            family: Family::Sans,
            bold: false,
            italic: false,
            editable: true,
            reason: None,
        }
    }

    fn page() -> Vec<Vec<Piece>> {
        vec![pieces(vec![
            block(24.0, [50.0, 800.0], &[("Annual report", false)]),
            block(16.0, [50.0, 760.0], &[("First_part", false)]),
            block(
                11.0,
                [50.0, 730.0],
                &[
                    ("A long sentence with a docu-", true),
                    ("ment in it, by Jean-", true),
                    ("Paul, and * a star.", false),
                    ("New line", false),
                ],
            ),
            block(11.0, [50.0, 650.0], &[("• one", false), ("• two", false)]),
            block(11.0, [50.0, 600.0], &[("Name", false)]),
            block(11.0, [150.0, 600.0], &[("Price", false)]),
            block(11.0, [50.0, 585.0], &[("Tea", false)]),
            block(11.0, [150.0, 585.0], &[("3|4", false)]),
            block(11.0, [50.0, 550.0], &[("  ", false)]),
        ])]
    }

    #[test]
    fn markdown_has_titles_lists_and_tables() {
        assert_eq!(
            markdown(&page()),
            "# Annual report\n\n## First\\_part\n\n\
             A long sentence with a document in it, by Jean-Paul, and \\* a star.  \nNew line\n\n\
             - one\n- two\n\n\
             | Name | Price |\n| --- | --- |\n| Tea | 3\\|4 |\n"
        );
    }

    #[test]
    fn plain_text_keeps_rows_together() {
        assert_eq!(
            plain(&page()),
            "Annual report\n\nFirst_part\n\n\
             A long sentence with a document in it, by Jean-Paul, and * a star.\nNew line\n\n\
             • one\n• two\n\nName\tPrice\nTea\t3|4\n"
        );
    }

    #[test]
    fn a_line_that_looks_like_a_title_is_escaped() {
        assert_eq!(
            escaped("# not a title\n- nor a list"),
            "\\# not a title  \n\\- nor a list"
        );
    }
}
