//! Edit the text a page already shows.
//!
//! The renderer decodes the fonts, so what can be edited is what can be read on
//! screen. Lines are found from the places of the glyphs, whatever the order and
//! grouping in the file.

mod blocks;
mod edit;
mod flow;
mod fonts;
mod lines;
mod matching;
mod matrix;
mod reader;
mod replace;
mod tokens;

pub use fonts::Family;
pub use replace::{SkippedText, TextReplacement, TextReplacementReport};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Text of one page, with a digest that ties edits to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageText {
    pub digest: [u8; 32],
    pub blocks: Vec<TextBlock>,
}

/// A paragraph, title, table cell or any other text that stands alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextBlock {
    pub id: u32,
    pub lines: Vec<TextLine>,
    pub alignment: Alignment,
    /// Free space in points before and after the text. Longer lines wrap.
    #[serde(default)]
    pub room: [f64; 2],
    /// How much further than the first line the next ones start.
    #[serde(default)]
    pub indent: f64,
    /// Letter size in points.
    pub size: f64,
    /// Red, green and blue from 0 to 1, when the color is a plain one.
    pub color: Option<[f32; 3]>,
    pub font: String,
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
    pub editable: bool,
    /// Why the text cannot be edited.
    pub reason: Option<String>,
}

impl TextBlock {
    /// The text as edited: one line of text per line of the page.
    pub fn text(&self) -> String {
        let lines: Vec<&str> = self.lines.iter().map(|line| line.text.as_str()).collect();
        lines.join("\n")
    }

    /// Compare an edited text with the page. Returns one entry per line of the text.
    pub fn compare(&self, text: &str) -> Vec<EditedLine> {
        let letters = |line: &str| -> Vec<Range<usize>> {
            line.char_indices()
                .map(|(at, c)| at..at + c.len_utf8())
                .collect()
        };
        let old: Vec<matching::Source> = self
            .lines
            .iter()
            .map(|line| matching::Source {
                cells: letters(&line.text)
                    .into_iter()
                    .map(|range| &line.text[range])
                    .collect(),
                runs_on: line.runs_on,
            })
            .collect();
        let new: Vec<&str> = text.split('\n').map(str::trim).collect();
        let mut from = 0;
        matching::rows(&old, &new)
            .into_iter()
            .map(|row| {
                if let Some(line) = row.main_line() {
                    from = line;
                }
                let letters = row.atoms.iter().map(|atom| match *atom {
                    matching::Atom::Old { line, cell } => Some([line, cell]),
                    matching::Atom::New { .. } => None,
                });
                EditedLine {
                    from,
                    changed: row.changed,
                    runs_on: row.soft,
                    letters: letters.collect(),
                }
            })
            .collect()
    }
}

/// A line of an edited text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditedLine {
    /// Line of the page it resembles most.
    pub from: usize,
    pub changed: bool,
    /// Words may move between this line and the next one.
    pub runs_on: bool,
    /// Line and place on the page of each character, except for new ones. Blanks at
    /// both ends of the line are left out.
    pub letters: Vec<Option<[usize; 2]>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextLine {
    pub text: String,
    /// Where the line starts, at the foot of the letters.
    pub baseline: [f64; 2],
    /// Page corners: start and end of the bottom, then end and start of the top.
    pub quad: [[f64; 2]; 4],
    /// Points from the start of the line to each character, and to the end of the
    /// last one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<f32>,
    /// The line is full and its sentence goes on: words move to the next line and
    /// back when the text changes.
    #[serde(default)]
    pub runs_on: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageTextEdit {
    pub page: u32,
    pub digest: [u8; 32],
    pub edits: Vec<TextEdit>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TextEdit {
    pub block: u32,
    /// Text of the block before the edit, see [`TextBlock::text`].
    pub expected: String,
    /// New text. Lines that no longer fit flow into the next ones. Empty
    /// deletes the block.
    pub text: String,
    #[serde(default)]
    pub style: TextStyle,
    /// Movement in page points.
    #[serde(default)]
    pub offset: [f64; 2],
}

/// Changes to the look of a block. What is not given stays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextStyle {
    pub color: Option<[f32; 3]>,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub family: Option<Family>,
}

#[cfg(test)]
mod tests;
