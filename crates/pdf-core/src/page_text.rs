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
mod matrix;
mod reader;
mod replace;
mod tokens;

pub use fonts::Family;
pub use replace::{SkippedText, TextReplacement, TextReplacementReport};
use serde::{Deserialize, Serialize};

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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextLine {
    pub text: String,
    /// Where the line starts, at the foot of the letters.
    pub baseline: [f64; 2],
    /// Page corners: start and end of the bottom, then end and start of the top.
    pub quad: [[f64; 2]; 4],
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
