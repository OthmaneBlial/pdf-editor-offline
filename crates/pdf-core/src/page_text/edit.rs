//! Change lines of text in place.
//!
//! Only the commands that draw a changed line are rewritten. Glyphs that stay
//! keep their code, font and spacing; new ones use the font of their neighbour
//! or, when it lacks a character, a built-in one. The page is then read again
//! and every glyph must be where the edit meant it to be.

use super::blocks::Block;
use super::flow::Flow;
use super::fonts::{CodeInfo, probe, resolve};
use super::lines::{Line, dot, length, minus};
use super::matrix::{Matrix, invert, then, translate};
use super::reader::{Glyph, PageContent, Paint, Show, TextState};
use super::tokens::{Token, write_name, write_number, write_text};
use super::{PageTextEdit, TextEdit, TextStyle};
use crate::forms::FontPlan;
use crate::{Error, PdfDocument, Result};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use pdf_fonts::Face;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

const MAX_TEXT: usize = 256 * 1024;
const UNEDITABLE: Error = Error::Refused("this text cannot be edited");
/// Largest accepted difference between the planned and the saved place, in points.
const TOLERANCE: f64 = 0.05;

/// Which font draws a glyph.
#[derive(Clone, Copy, PartialEq, Debug)]
enum FontChoice {
    /// The font its command already uses.
    Own,
    /// A font found elsewhere on the page.
    Page(usize),
    BuiltIn(Face),
}

/// Text state of a glyph to write.
#[derive(Clone, PartialEq, Debug)]
struct Look {
    font: FontChoice,
    size: f64,
    character_space: f64,
    word_space: f64,
    rise: f64,
    color: Option<[f32; 3]>,
}

#[derive(Clone, Debug)]
struct Item {
    bytes: Vec<u8>,
    text: Option<String>,
    /// Width for one unit of size.
    width: f64,
    look: Look,
    /// Page position of the origin.
    target: [f64; 2],
    /// Whether word spacing applies.
    space: bool,
}

/// What becomes of a line: a list of kept cells and inserted text.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Piece {
    Keep(usize),
    /// New text, with the cells it stands for and the cell whose look it takes.
    Insert {
        text: String,
        replaces: Range<usize>,
        like: usize,
    },
}

/// A line after an edit, before it is moved or enlarged.
pub(super) struct Layout {
    pub placed: Vec<Placed>,
}

pub(super) struct Placed {
    what: What,
    /// Place along the line, in points from its origin.
    pub start: f64,
    pub end: f64,
    pub space: bool,
}

enum What {
    /// A space without a glyph.
    Gap,
    Kept(usize),
    /// A new glyph, written beside an existing one.
    New {
        item: Item,
        host: usize,
        before: bool,
    },
}

impl Layout {
    pub fn width(&self) -> f64 {
        self.placed.last().map_or(0.0, |placed| placed.end)
    }

    /// Spread the words so that the line is as wide as its column.
    pub fn stretch(&mut self, width: f64) {
        let spaces = self.placed.iter().filter(|placed| placed.space).count();
        if spaces == 0 {
            return;
        }
        let extra = (width - self.width()) / spaces as f64;
        let mut shift = 0.0;
        for placed in &mut self.placed {
            placed.start += shift;
            if placed.space {
                shift += extra;
            }
            placed.end += shift;
        }
    }
}

/// Start, end and glyph of new text. A space may have no glyph.
type Typeset = (f64, f64, Option<Item>);

/// Rewritten commands of a page.
#[derive(Default)]
struct Plan {
    /// New text beside a glyph.
    before: BTreeMap<usize, Vec<Item>>,
    after: BTreeMap<usize, Vec<Item>>,
    /// Kept in place, or moved: the glyph's new look and target.
    moved: HashMap<usize, Item>,
    removed: BTreeSet<usize>,
    shows: BTreeSet<usize>,
}

pub(super) struct Editor<'a> {
    document: &'a Document,
    pub content: &'a PageContent,
    /// Visible page area.
    pub page: [f64; 4],
    built_in: BTreeMap<Face, FontPlan<'static>>,
    /// Codes found for characters a font has not shown yet.
    codes: HashMap<(usize, char), Option<CodeInfo>>,
    simple: BTreeMap<usize, HashMap<String, CodeInfo>>,
    plan: Plan,
}

/// Resources a layer gains.
#[derive(Default)]
struct Additions {
    fonts: Vec<(FontChoice, Vec<u8>)>,
    forms: Vec<(ObjectId, Vec<u8>)>,
}

impl PdfDocument {
    /// Paragraphs, titles and other pieces of text on a page, in drawing order.
    pub fn page_text(&self, page: u32) -> Result<super::PageText> {
        let content = PageContent::read(self, page)?;
        let lines = content.lines();
        Ok(content.describe(&lines, &content.blocks(&lines), content.digest()))
    }

    /// Change, restyle, move or delete text of a page.
    pub fn edit_page_text(&mut self, request: &PageTextEdit) -> Result<()> {
        self.ensure_editable()?;
        let content = PageContent::read(self, request.page)?;
        if content.digest() != request.digest {
            return Err(Error::Refused("the page changed since its text was read"));
        }
        let lines = content.lines();
        let blocks = content.blocks(&lines);
        let crop = self.info()?.pages[request.page as usize - 1].crop_box;
        let mut seen = BTreeSet::new();
        let mut editor = Editor {
            document: &self.document,
            content: &content,
            page: crop.map(f64::from),
            built_in: BTreeMap::new(),
            codes: HashMap::new(),
            simple: BTreeMap::new(),
            plan: Plan::default(),
        };
        for edit in &request.edits {
            let block = blocks
                .get(edit.block as usize)
                .ok_or(Error::Refused("the text was not found on the page"))?;
            let members: Vec<&Line> = block.lines.iter().map(|line| &lines[*line]).collect();
            let text: Vec<String> = members.iter().map(|line| line.text()).collect();
            if text.join("\n") != edit.expected {
                return Err(Error::Refused("the text was not found on the page"));
            }
            if !seen.insert(edit.block) {
                return Err(Error::Refused("a text can only be edited once at a time"));
            }
            if members.iter().any(|line| content.refusal(line).is_some()) {
                return Err(Error::Refused("this text cannot be edited"));
            }
            editor.block(block, &members, edit)?;
        }
        if editor.plan.shows.is_empty() {
            return Err(Error::Refused("the text is unchanged"));
        }
        let (document, expected) = editor.write(self.pages[request.page as usize - 1])?;
        let edited = Self::from_document(document, self.encrypted_input)?;
        verify(&PageContent::read(&edited, request.page)?, &expected)?;
        *self = edited;
        Ok(())
    }
}

fn verify(content: &PageContent, expected: &[([f64; 2], Option<String>)]) -> Result<()> {
    const MISPLACED: Error = Error::Verification("the edited text is not where it should be");
    if content.glyphs.len() != expected.len() {
        return Err(MISPLACED);
    }
    for (glyph, (target, text)) in content.glyphs.iter().zip(expected) {
        if glyph.text != *text
            || (glyph.origin[0] - target[0]).abs() > TOLERANCE
            || (glyph.origin[1] - target[1]).abs() > TOLERANCE
        {
            return Err(MISPLACED);
        }
    }
    Ok(())
}

impl Glyph {
    /// The glyph as it is, ready to be written again.
    fn item(&self, look: Look) -> Item {
        Item {
            bytes: code_bytes(self.code, self.length),
            text: self.text.clone(),
            width: self.width,
            space: self.code == 32 && self.length == 1,
            look,
            target: self.origin,
        }
    }
}

impl TextState {
    fn look(&self) -> Look {
        Look {
            font: FontChoice::Own,
            size: self.size,
            character_space: self.character_space,
            word_space: self.word_space,
            rise: self.rise,
            color: None,
        }
    }
}

impl Editor<'_> {
    /// Find what becomes of each line of a block, then write the lines.
    fn block(&mut self, block: &Block, lines: &[&Line], edit: &TextEdit) -> Result<()> {
        if edit.text.len() > MAX_TEXT {
            return Err(Error::Limit("the new text is too long"));
        }
        if edit.text.chars().any(|c| c.is_control() && c != '\n') {
            return Err(Error::Refused("text cannot contain control characters"));
        }
        if edit.text.chars().any(super::lines::right_to_left) {
            return Err(Error::Refused(
                "text written from right to left cannot be typed here yet",
            ));
        }
        let style = edit.style;
        if style
            .color
            .is_some_and(|color| color.iter().any(|value| !(0.0..=1.0).contains(value)))
            || style
                .size
                .is_some_and(|size| !(0.5..=1000.0).contains(&size))
            || edit
                .offset
                .iter()
                .any(|value| value.is_nan() || value.abs() > 100_000.0)
        {
            return Err(Error::Refused("the text style is out of range"));
        }
        if edit.text == edit.expected && style == TextStyle::default() && edit.offset == [0.0; 2] {
            return Ok(());
        }
        let old_size = length(self.content.glyphs[lines[0].main()].above);
        let factor = style
            .size
            .filter(|size| (size / old_size - 1.0).abs() > 1e-3)
            .map_or(1.0, |size| size / old_size);
        let flow = Flow::new(self, block, lines, style, factor);
        let rows = flow.rows(self, &edit.text)?;
        flow.place(self, &rows, edit.offset)
    }

    /// Put the cells and new text of a line one after another, at its own size.
    pub fn lay_out(
        &mut self,
        line: &Line,
        pieces: Vec<Piece>,
        style: TextStyle,
        space: Option<f64>,
    ) -> Result<Layout> {
        let restyled = style.bold.is_some() || style.italic.is_some() || style.family.is_some();
        let pieces = if restyled {
            self.retyped(line, pieces)
        } else {
            pieces
        };
        let mut placed = Vec::new();
        let mut shift = 0.0;
        let mut previous: Option<usize> = None;
        for piece in pieces {
            match piece {
                Piece::Keep(index) => {
                    let cell = &line.cells[index];
                    previous = Some(index);
                    let start = cell.start + shift;
                    if let Some(space) = space
                        && cell.text == " "
                    {
                        shift += space - (cell.end - cell.start);
                    }
                    placed.push(Placed {
                        what: cell.glyph.map_or(What::Gap, What::Kept),
                        start,
                        end: cell.end + shift,
                        space: cell.text == " ",
                    });
                }
                Piece::Insert {
                    text,
                    replaces,
                    like,
                } => {
                    let start = match (line.cells.get(replaces.start), previous) {
                        (Some(cell), _) if !replaces.is_empty() => cell.start,
                        (_, Some(previous)) => line.cells[previous].end,
                        _ => 0.0,
                    } + shift;
                    let (host_cell, host) = nearest(line, like).ok_or(UNEDITABLE)?;
                    let glyph = &self.content.glyphs[host];
                    let state = self.content.shows[glyph.show].state.clone();
                    // Page points for one unit of text space.
                    let unit = length(glyph.along) / (state.size * state.stretch);
                    let face = restyled.then(|| {
                        let font = state.font.map(|font| &self.content.fonts[font]);
                        Face {
                            family: style
                                .family
                                .unwrap_or(font.map_or_else(Default::default, |font| font.family)),
                            bold: style.bold.unwrap_or(font.is_some_and(|font| font.bold)),
                            italic: style.italic.unwrap_or(font.is_some_and(|font| font.italic)),
                        }
                    });
                    let gap = space.or_else(|| {
                        line.cells
                            .iter()
                            .filter(|cell| cell.text == " ")
                            .map(|cell| cell.end - cell.start)
                            .reduce(f64::min)
                    });
                    let before = replaces.is_empty() && host_cell >= replaces.end;
                    let glyphs = self.typeset(&text, &state, face, gap.map(|gap| gap / unit))?;
                    let mut end = start;
                    for (from, to, item) in glyphs {
                        end = start + to * unit;
                        let blank = item.is_none()
                            || item.as_ref().and_then(|item| item.text.as_deref()) == Some(" ");
                        placed.push(Placed {
                            what: item.map_or(What::Gap, |item| What::New { item, host, before }),
                            start: start + from * unit,
                            end,
                            space: blank,
                        });
                    }
                    // What follows keeps its distance from the end of the replaced text.
                    let old_end = match replaces.end.checked_sub(1) {
                        Some(last) => line.cells[last].end,
                        None => 0.0,
                    };
                    shift = end - old_end;
                    if !replaces.is_empty() {
                        previous = Some(replaces.end - 1);
                    }
                }
            }
        }
        Ok(Layout { placed })
    }

    /// Record a laid out line. The line grows from its origin, then moves.
    pub fn record(
        &mut self,
        line: &Line,
        layout: Layout,
        color: Option<[f32; 3]>,
        factor: f64,
        offset: [f64; 2],
    ) {
        let kept = self.record_beside(line, layout, color, factor, offset);
        for glyph in line.cells.iter().filter_map(|cell| cell.glyph) {
            if !kept.contains(&glyph) {
                self.plan.removed.insert(glyph);
                self.plan.shows.insert(self.content.glyphs[glyph].show);
            }
        }
    }

    /// Like [`Self::record`], leaving the rest of the line in place.
    pub fn record_beside(
        &mut self,
        line: &Line,
        layout: Layout,
        color: Option<[f32; 3]>,
        factor: f64,
        offset: [f64; 2],
    ) -> BTreeSet<usize> {
        let mut kept = BTreeSet::new();
        for placed in layout.placed {
            let (glyph, mut item, side) = match placed.what {
                What::Gap => continue,
                What::Kept(glyph) => {
                    kept.insert(glyph);
                    let info = &self.content.glyphs[glyph];
                    let look = self.content.shows[info.show].state.look();
                    (glyph, info.item(look), None)
                }
                What::New { item, host, before } => (host, item, Some(before)),
            };
            let info = &self.content.glyphs[glyph];
            // Follow the baseline of the neighbour, whatever its height.
            let from = dot(minus(info.origin, line.origin), line.direction);
            for axis in 0..2 {
                let point = info.origin[axis] + line.direction[axis] * (placed.start - from)
                    - line.origin[axis];
                item.target[axis] = line.origin[axis] + point * factor + offset[axis];
            }
            scale(&mut item.look, factor);
            item.look.color = color;
            self.plan.shows.insert(info.show);
            match side {
                None => {
                    self.plan.moved.insert(glyph, item);
                }
                Some(true) => self.plan.before.entry(glyph).or_default().push(item),
                Some(false) => self.plan.after.entry(glyph).or_default().push(item),
            }
        }
        kept
    }

    /// Turn kept cells into text to type again, one piece per look.
    fn retyped(&self, line: &Line, pieces: Vec<Piece>) -> Vec<Piece> {
        let show =
            |cell: usize| nearest(line, cell).map(|(_, glyph)| self.content.glyphs[glyph].show);
        let same = |a: usize, b: usize| {
            let (Some(a), Some(b)) = (show(a), show(b)) else {
                return false;
            };
            let [a, b] = [a, b].map(|show| &self.content.shows[show].state);
            a.font == b.font && a.look() == b.look() && a.fill == b.fill
        };
        let mut output: Vec<Piece> = Vec::new();
        for piece in pieces {
            let (new_text, new_range, new_like) = match piece {
                // A symbol the built-in fonts lack stays as it is.
                Piece::Keep(index) if !built_in_has(&line.cells[index].text) => {
                    output.push(piece);
                    continue;
                }
                Piece::Keep(index) => (line.cells[index].text.clone(), index..index + 1, index),
                Piece::Insert {
                    text,
                    replaces,
                    like,
                } => (text, replaces, like),
            };
            if let Some(Piece::Insert {
                text,
                replaces,
                like,
            }) = output.last_mut()
                && (same(*like, new_like) || new_text == " ")
                && replaces.end == new_range.start
            {
                text.push_str(&new_text);
                replaces.end = new_range.end;
            } else {
                output.push(Piece::Insert {
                    text: new_text,
                    replaces: new_range,
                    like: new_like,
                });
            }
        }
        output
    }

    /// Codes for new text with their start and end in text space.
    fn typeset(
        &mut self,
        text: &str,
        state: &TextState,
        face: Option<Face>,
        gap: Option<f64>,
    ) -> Result<Vec<Typeset>> {
        let look = state.look();
        let scale = state.size * state.stretch;
        if scale == 0.0 {
            return Err(UNEDITABLE);
        }
        let font = state.font.ok_or(UNEDITABLE)?;
        if face.is_none() {
            let mut choices = vec![FontChoice::Own];
            // A file often splits one typeface over several partial fonts.
            choices.extend(
                (0..self.content.fonts.len())
                    .filter(|other| *other != font && self.siblings(font, *other))
                    .map(FontChoice::Page),
            );
            for choice in choices {
                let index = match choice {
                    FontChoice::Page(index) => index,
                    _ => font,
                };
                let Some(codes) = self.encode(index, text)? else {
                    continue;
                };
                let mut position = 0.0;
                let mut output = Vec::new();
                for (c, info) in text.chars().zip(codes) {
                    let Some(info) = info else {
                        let start = position;
                        position += gap.unwrap_or(0.25 * scale);
                        output.push((start, position, None));
                        continue;
                    };
                    let space = info.code == 32 && info.length == 1;
                    let start = position;
                    let extra = if space { state.word_space } else { 0.0 };
                    let width =
                        info.width * scale + (state.character_space + extra) * state.stretch;
                    // Justified text sets its own spaces.
                    position += match gap {
                        Some(gap) if c == ' ' => gap,
                        _ => width,
                    };
                    output.push((
                        start,
                        position,
                        Some(Item {
                            bytes: code_bytes(info.code, info.length),
                            text: info.text.clone().or(Some(c.to_string())),
                            width: info.width,
                            space,
                            look: Look {
                                font: choice,
                                ..look.clone()
                            },
                            target: [0.0; 2],
                        }),
                    ));
                }
                return Ok(output);
            }
        }
        let original = &self.content.fonts[font];
        let face = face.unwrap_or(Face {
            family: original.family,
            bold: original.bold,
            italic: original.italic,
        });
        // Symbols the built-in fonts lack may still be on this page.
        let mut output = Vec::new();
        let mut position = 0.0;
        for (symbol, part) in split_symbols(text) {
            let start = output.len();
            if symbol {
                self.symbol(part, state, &mut output)?;
            } else {
                self.built_in(part, state, face, gap, &mut output)?;
            }
            for (from, to, _) in &mut output[start..] {
                *from += position;
                *to += position;
            }
            position = output.last().map_or(0.0, |(_, end, _)| *end);
        }
        Ok(output)
    }

    /// Show one character with whichever font of the page has it.
    fn symbol(&self, text: &str, state: &TextState, output: &mut Vec<Typeset>) -> Result<()> {
        let (font, info) = self
            .content
            .fonts
            .iter()
            .enumerate()
            .find_map(|(index, font)| Some((index, font.seen.get(text)?)))
            .ok_or(Error::Refused(
                "the built-in fonts do not have all of these characters",
            ))?;
        let width = (info.width * state.size + state.character_space) * state.stretch;
        output.push((
            0.0,
            width,
            Some(Item {
                bytes: code_bytes(info.code, info.length),
                text: info.text.clone(),
                width: info.width,
                space: false,
                look: Look {
                    font: FontChoice::Page(font),
                    ..state.look()
                },
                target: [0.0; 2],
            }),
        ));
        Ok(())
    }

    /// Shape text with a built-in font.
    fn built_in(
        &mut self,
        text: &str,
        state: &TextState,
        face: Face,
        gap: Option<f64>,
        output: &mut Vec<Typeset>,
    ) -> Result<()> {
        let look = state.look();
        let scale = state.size * state.stretch;
        let plan = match self.built_in.entry(face) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let mut plan = FontPlan::new(face.bytes())?;
                plan.subset = true;
                entry.insert(plan)
            }
        };
        let shaped = plan.shape(text)?;
        let mut spacing = 0.0;
        for (index, glyph) in shaped.glyphs.iter().enumerate() {
            let (width, unicode) = plan.shown(glyph.cid)?;
            let start = glyph.x * scale + spacing;
            spacing += state.character_space * state.stretch;
            let next = shaped.glyphs.get(index + 1);
            let mut end = next.map_or(shaped.advance, |next| next.x) * scale + spacing;
            if let Some(gap) = gap.filter(|_| unicode == " ") {
                spacing += start + gap - end;
                end = start + gap;
            }
            output.push((
                start,
                end,
                Some(Item {
                    bytes: glyph.cid.to_be_bytes().to_vec(),
                    text: Some(unicode.to_owned()),
                    width,
                    space: false,
                    look: Look {
                        font: FontChoice::BuiltIn(face),
                        rise: look.rise + glyph.y * state.size,
                        ..look.clone()
                    },
                    target: [0.0; 2],
                }),
            ));
        }
        Ok(())
    }

    fn siblings(&self, a: usize, b: usize) -> bool {
        let [a, b] = [a, b].map(|index| &self.content.fonts[index]);
        !a.name.is_empty() && a.name == b.name && a.bold == b.bold && a.italic == b.italic
    }

    /// One code per character, `None` for a space the font lacks. Nothing when
    /// another character is missing.
    fn encode(&mut self, font: usize, text: &str) -> Result<Option<Vec<Option<CodeInfo>>>> {
        let page_font = &self.content.fonts[font];
        let known = |editor: &Self, c: char| -> Option<Option<CodeInfo>> {
            let text = c.to_string();
            page_font
                .seen
                .get(&text)
                .filter(|info| info.inked || c == ' ')
                .cloned()
                .map(Some)
                .or_else(|| editor.codes.get(&(font, c)).cloned())
        };
        let missing: BTreeSet<char> = text.chars().filter(|c| known(self, *c).is_none()).collect();
        if !missing.is_empty() && !page_font.composite && !self.simple.contains_key(&font) {
            // Few enough codes to try them all.
            let strings: Vec<Vec<u8>> = (0..=255u8).map(|code| vec![code]).collect();
            let mut map = HashMap::new();
            for info in probe(self.document, &page_font.object, &strings)?
                .into_iter()
                .flatten()
            {
                if let Some(text) = &info.text
                    && info.width > 0.0
                {
                    let better = |old: &CodeInfo| !old.inked && info.inked;
                    if map.get(text).is_none_or(better) {
                        map.insert(text.clone(), info);
                    }
                }
            }
            self.simple.insert(font, map);
        }
        for c in missing {
            let found = if page_font.composite {
                let strings = page_font.candidates(self.document, &c.to_string());
                if strings.is_empty() {
                    None
                } else {
                    probe(self.document, &page_font.object, &strings)?
                        .into_iter()
                        .filter_map(|list| <[CodeInfo; 1]>::try_from(list).ok())
                        .map(|[info]| info)
                        .find(|info| info.width > 0.0 && (info.inked || c == ' '))
                }
            } else {
                self.simple[&font].get(&c.to_string()).cloned()
            };
            let found = found.filter(|info| {
                (info.inked || c == ' ') && info.text.as_deref() == Some(c.to_string().as_str())
            });
            self.codes.insert((font, c), found);
        }
        Ok(text
            .chars()
            .map(|c| match known(self, c).flatten() {
                Some(info) => Some(Some(info)),
                None => (c == ' ').then_some(None),
            })
            .collect())
    }

    /// Write the changed layers into a copy of the document. Also returns what
    /// the page must show afterwards.
    #[allow(clippy::type_complexity)]
    fn write(mut self, page: ObjectId) -> Result<(Document, Vec<([f64; 2], Option<String>)>)> {
        let content = self.content;
        let mut document = self.document.clone();
        let mut by_show: Vec<Vec<usize>> = vec![Vec::new(); content.shows.len()];
        for (index, glyph) in content.glyphs.iter().enumerate() {
            by_show[glyph.show].push(index);
        }
        let mut splices: BTreeMap<usize, Vec<(Range<usize>, Vec<u8>)>> = BTreeMap::new();
        let mut additions: BTreeMap<usize, Additions> = BTreeMap::new();
        let mut expected = Vec::new();
        let mut marks = BTreeSet::new();
        for (index, show) in content.shows.iter().enumerate() {
            if !self.plan.shows.contains(&index) {
                expected.extend(by_show[index].iter().map(|glyph| {
                    let glyph = &content.glyphs[*glyph];
                    (glyph.origin, glyph.text.clone())
                }));
                continue;
            }
            let mut items = Vec::new();
            for glyph in &by_show[index] {
                items.extend(self.plan.before.remove(glyph).unwrap_or_default());
                if let Some(item) = self.plan.moved.remove(glyph) {
                    items.push(item);
                } else if !self.plan.removed.contains(glyph) {
                    let info = &content.glyphs[*glyph];
                    items.push(info.item(show.state.look()));
                }
                items.extend(self.plan.after.remove(glyph).unwrap_or_default());
            }
            let last = by_show[index].last().map(|glyph| &content.glyphs[*glyph]);
            let end = self.end_of(show, last)?;
            let bytes = self.command(show, &items, end, &mut additions)?;
            let range = content.layers[show.layer].commands[show.command].range();
            splices.entry(show.layer).or_default().push((range, bytes));
            expected.extend(items.into_iter().map(|item| (item.target, item.text)));
            if let Some(mark) = show.replaced_by
                && marks.insert((show.layer, mark))
            {
                splices
                    .entry(show.layer)
                    .or_default()
                    .push(self.unmark(show.layer, mark));
            }
        }
        self.store(&mut document, page, splices, additions)?;
        Ok((document, expected))
    }

    /// Movement of the whole original command, trailing adjustments included.
    fn end_of(&self, show: &Show, last: Option<&Glyph>) -> Result<f64> {
        let state = &show.state;
        let command = &self.content.layers[show.layer].commands[show.command];
        let mut position = last.map_or(0.0, |glyph| glyph.before + glyph.advance);
        if let (Some(glyph), Some(piece)) = (last, command.operands.last())
            && let Token::Array(items) = &piece.token
        {
            position -= items[glyph.item + 1..]
                .iter()
                .filter_map(|piece| piece.number())
                .sum::<f64>()
                / 1000.0
                * state.size
                * state.stretch;
        }
        Ok(position)
    }

    /// Commands that draw the items and leave the text state as it was.
    fn command(
        &mut self,
        show: &Show,
        items: &[Item],
        end: f64,
        additions: &mut BTreeMap<usize, Additions>,
    ) -> Result<Vec<u8>> {
        let layer = &self.content.layers[show.layer];
        let command = &layer.commands[show.command];
        let state = &show.state;
        let base = then(show.text_matrix, show.page_matrix);
        let inverse = invert(base).ok_or(UNEDITABLE)?;
        let mut output = Vec::new();
        match &layer.bytes[command.name.clone()] {
            b"'" => output.extend_from_slice(b"T* "),
            b"\"" => {
                write_number(&mut output, state.word_space);
                output.extend_from_slice(b" Tw ");
                write_number(&mut output, state.character_space);
                output.extend_from_slice(b" Tc T* ");
            }
            _ => {}
        }
        let own = state.look();
        let mut writer = Writer {
            output,
            array: Vec::new(),
            pen: 0.0,
        };
        let mut current = own.clone();
        let mut frame = 0.0;
        let mut framed = false;
        for item in items {
            let [x, y] = apply(inverse, item.target);
            let baseline = y - item.look.rise;
            let unit = length([base[2], base[3]]);
            if (baseline - frame).abs() * unit > 0.002 {
                writer.flush();
                frame = baseline;
                let matrix = then(translate(0.0, frame), show.text_matrix);
                for value in matrix {
                    write_number(&mut writer.output, value);
                    writer.output.push(b' ');
                }
                writer.output.extend_from_slice(b"Tm ");
                framed = true;
                writer.pen = 0.0;
            }
            if item.look != current {
                writer.flush();
                self.change(show, &mut writer.output, &current, &item.look, additions)?;
                current = item.look.clone();
            }
            let scale = current.size * state.stretch;
            writer.go(x, scale, 0.0005 / length([base[0], base[1]]))?;
            writer.array.push(Element::Text(item.bytes.clone()));
            let space = if item.space { current.word_space } else { 0.0 };
            writer.pen += item.width * scale + (current.character_space + space) * state.stretch;
        }
        if current != own {
            writer.flush();
            self.change(show, &mut writer.output, &current, &own, additions)?;
        }
        if framed {
            writer.flush();
            for value in show.line_matrix {
                write_number(&mut writer.output, value);
                writer.output.push(b' ');
            }
            writer.output.extend_from_slice(b"Tm ");
            let start = then(
                show.text_matrix,
                invert(show.line_matrix).ok_or(UNEDITABLE)?,
            );
            writer.pen = -start[4];
        }
        let scale = own.size * state.stretch;
        if scale != 0.0 {
            writer.go(end, scale, 1e-5)?;
        }
        writer.flush();
        while writer.output.last() == Some(&b' ') {
            writer.output.pop();
        }
        Ok(writer.output)
    }

    fn change(
        &self,
        show: &Show,
        output: &mut Vec<u8>,
        from: &Look,
        to: &Look,
        additions: &mut BTreeMap<usize, Additions>,
    ) -> Result<()> {
        if from.font != to.font || from.size != to.size {
            let choice = match to.font {
                // The name may only exist where the form is placed.
                FontChoice::Own if show.state.font_layer != show.layer => {
                    FontChoice::Page(show.state.font.unwrap_or_default())
                }
                other => other,
            };
            let name = if choice == FontChoice::Own {
                show.state.font_name.clone()
            } else {
                self.font_name(additions.entry(show.layer).or_default(), show.layer, choice)
            };
            write_name(output, &name);
            output.push(b' ');
            write_number(output, to.size);
            output.extend_from_slice(b" Tf ");
        }
        for (old, new, operator) in [
            (from.character_space, to.character_space, b"Tc"),
            (from.word_space, to.word_space, b"Tw"),
            (from.rise, to.rise, b"Ts"),
        ] {
            if old != new {
                write_number(output, new);
                output.push(b' ');
                output.extend_from_slice(operator);
                output.push(b' ');
            }
        }
        if from.color != to.color {
            let stroked = matches!(show.state.mode, 1 | 2);
            for (paint, operator, used) in [
                (&show.state.fill, "rg", true),
                (&show.state.stroke, "RG", stroked),
            ] {
                if used {
                    set_color(output, paint, to.color, operator, show.layer)?;
                }
            }
        }
        Ok(())
    }

    /// Name of an added font in a layer.
    fn font_name(&self, additions: &mut Additions, layer: usize, choice: FontChoice) -> Vec<u8> {
        if let Some((_, name)) = additions.fonts.iter().find(|(known, _)| *known == choice) {
            return name.clone();
        }
        let taken = |name: &[u8]| {
            self.content.layers[layer]
                .resources
                .as_ref()
                .and_then(|resources| resources.get(b"Font").ok())
                .and_then(|fonts| resolve(self.document, fonts))
                .and_then(|fonts| fonts.as_dict().ok())
                .is_some_and(|fonts| fonts.has(name))
                || additions.fonts.iter().any(|(_, known)| known == name)
        };
        let name = free_name("TextFont", taken);
        additions.fonts.push((choice, name.clone()));
        name
    }

    /// Drop the text that used to stand for changed glyphs.
    fn unmark(&self, layer: usize, command: usize) -> (Range<usize>, Vec<u8>) {
        let layer = &self.content.layers[layer];
        let properties = &layer.commands[command].operands;
        let Some(piece) = properties.last() else {
            return (0..0, Vec::new());
        };
        let mut output = b"<<".to_vec();
        match &piece.token {
            Token::Dictionary(items) => {
                for pair in items.chunks(2) {
                    if let [key, value] = pair
                        && key.name() != Some(b"ActualText")
                    {
                        output.push(b' ');
                        output.extend_from_slice(&layer.bytes[key.range.clone()]);
                        output.push(b' ');
                        output.extend_from_slice(&layer.bytes[value.range.clone()]);
                    }
                }
            }
            Token::Name(name) => {
                let identifier = layer
                    .resources
                    .as_ref()
                    .and_then(|resources| {
                        resolve(self.document, resources.get(b"Properties").ok()?)
                    })
                    .and_then(|group| resolve(self.document, group.as_dict().ok()?.get(name).ok()?))
                    .and_then(|value| value.as_dict().ok()?.get(b"MCID").ok()?.as_i64().ok());
                if let Some(identifier) = identifier {
                    output.extend_from_slice(format!(" /MCID {identifier}").as_bytes());
                }
            }
            _ => {}
        }
        output.extend_from_slice(b" >>");
        (piece.range.clone(), output)
    }

    /// Replace the page content and every form on the way to a changed line.
    fn store(
        &mut self,
        document: &mut Document,
        page: ObjectId,
        mut splices: BTreeMap<usize, Vec<(Range<usize>, Vec<u8>)>>,
        mut additions: BTreeMap<usize, Additions>,
    ) -> Result<()> {
        let mut built_in = BTreeMap::new();
        for list in additions.values() {
            for (choice, _) in &list.fonts {
                if let FontChoice::BuiltIn(face) = choice
                    && !built_in.contains_key(face)
                    && let Some(plan) = self.built_in.get(face)
                {
                    built_in.insert(*face, Object::Reference(plan.embed(document, None)?));
                }
            }
        }
        let mut replaced = Vec::new();
        while let Some((index, mut list)) = splices.pop_last() {
            let layer = &self.content.layers[index];
            list.sort_by_key(|(range, _)| range.start);
            let mut bytes = Vec::with_capacity(layer.bytes.len() + 256);
            let mut at = 0;
            for (range, new) in &list {
                bytes.extend_from_slice(&layer.bytes[at..range.start]);
                // The original may rely on a bracket to end the word before it.
                bytes.push(b'\n');
                bytes.extend_from_slice(new);
                bytes.push(b'\n');
                at = range.end;
            }
            bytes.extend_from_slice(&layer.bytes[at..]);
            if bytes.len() > crate::MAX_STREAM_BYTES {
                return Err(Error::Limit("the page content is too large"));
            }
            let added = additions.remove(&index).unwrap_or_default();
            let resources = if added.fonts.is_empty() && added.forms.is_empty() {
                None
            } else {
                let mut resources = layer
                    .resources
                    .as_deref()
                    .cloned()
                    .unwrap_or_else(Dictionary::new);
                let fonts = added.fonts.into_iter().map(|(choice, name)| {
                    let object = match choice {
                        FontChoice::BuiltIn(face) => built_in.get(&face).cloned(),
                        FontChoice::Page(index) => Some(self.content.fonts[index].object.clone()),
                        FontChoice::Own => None,
                    };
                    (name, object.unwrap_or(Object::Null))
                });
                extend(self.document, &mut resources, b"Font", fonts)?;
                let forms = added
                    .forms
                    .into_iter()
                    .map(|(id, name)| (name, Object::Reference(id)));
                extend(self.document, &mut resources, b"XObject", forms)?;
                Some(resources)
            };
            let Some((parent, command)) = layer.parent else {
                let mut stream = Stream::new(Dictionary::new(), bytes);
                stream.compress()?;
                let stream = document.add_object(stream);
                let dict = document.get_object_mut(page)?.as_dict_mut()?;
                if let Ok(old) = dict.get(b"Contents") {
                    replaced.push(old.clone());
                }
                dict.set("Contents", stream);
                if let Some(resources) = resources {
                    dict.set("Resources", resources);
                }
                continue;
            };
            let old = layer
                .object
                .ok_or(Error::Invalid("a drawing has no object"))?;
            let mut dict = self.document.get_object(old)?.as_stream()?.dict.clone();
            for key in [b"Filter".as_slice(), b"DecodeParms", b"Length", b"F"] {
                dict.remove(key);
            }
            if let Some(resources) = resources {
                dict.set("Resources", resources);
            }
            let mut stream = Stream::new(dict, bytes);
            stream.compress()?;
            let new = document.add_object(stream);
            replaced.push(Object::Reference(old));
            let above = &self.content.layers[parent];
            let list = additions.entry(parent).or_default();
            let name = free_name("TextForm", |name| {
                above
                    .resources
                    .as_ref()
                    .and_then(|resources| resources.get(b"XObject").ok())
                    .and_then(|forms| resolve(self.document, forms))
                    .and_then(|forms| forms.as_dict().ok())
                    .is_some_and(|forms| forms.has(name))
                    || list.forms.iter().any(|(_, known)| known == name)
            });
            let mut operand = Vec::new();
            write_name(&mut operand, &name);
            list.forms.push((new, name));
            let range = above.commands[command]
                .operands
                .last()
                .map(|piece| piece.range.clone())
                .ok_or(Error::Invalid("a drawing has no name"))?;
            splices.entry(parent).or_default().push((range, operand));
        }
        forget(document, replaced);
        Ok(())
    }
}

/// Remove replaced streams that nothing uses any more: they hold the old text.
fn forget(document: &mut Document, replaced: Vec<Object>) {
    let mut candidates = BTreeSet::new();
    let mut pending = replaced;
    while let Some(object) = pending.pop() {
        match object {
            Object::Array(items) => pending.extend(items),
            Object::Reference(id) => {
                if candidates.insert(id)
                    && let Ok(array @ Object::Array(_)) = document.get_object(id)
                {
                    pending.push(array.clone());
                }
            }
            _ => {}
        }
    }
    loop {
        let mut used = BTreeSet::new();
        let mut values: Vec<&Object> = document.trailer.iter().map(|(_, value)| value).collect();
        values.extend(document.objects.values());
        while let Some(value) = values.pop() {
            match value {
                Object::Reference(id) if candidates.contains(id) => {
                    used.insert(*id);
                }
                Object::Array(items) => values.extend(items),
                Object::Dictionary(dict) => values.extend(dict.iter().map(|(_, value)| value)),
                Object::Stream(stream) => {
                    values.extend(stream.dict.iter().map(|(_, value)| value));
                }
                _ => {}
            }
        }
        let unused: Vec<ObjectId> = candidates.difference(&used).copied().collect();
        if unused.is_empty() {
            break;
        }
        for id in unused {
            candidates.remove(&id);
            document.objects.remove(&id);
        }
    }
}

fn extend(
    document: &Document,
    resources: &mut Dictionary,
    kind: &[u8],
    entries: impl Iterator<Item = (Vec<u8>, Object)>,
) -> Result<()> {
    let mut group = match resources.get(kind) {
        Ok(value) => resolve(document, value)
            .and_then(|value| value.as_dict().ok())
            .cloned()
            .unwrap_or_default(),
        Err(_) => Dictionary::new(),
    };
    let before = group.len();
    for (name, object) in entries {
        group.set(name, object);
    }
    if group.len() > before {
        resources.set(kind.to_vec(), group);
    }
    Ok(())
}

fn free_name(prefix: &str, taken: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    let mut number = 1;
    loop {
        let name = format!("{prefix}{number}").into_bytes();
        if !taken(&name) {
            return name;
        }
        number += 1;
    }
}

fn set_color(
    output: &mut Vec<u8>,
    original: &Paint,
    color: Option<[f32; 3]>,
    operator: &str,
    layer: usize,
) -> Result<()> {
    if original.named_in.is_some_and(|named| named != layer) {
        return Err(Error::Refused("the color of this text cannot be changed"));
    }
    match color {
        Some(color) => {
            for value in color {
                write_number(output, f64::from(value));
                output.push(b' ');
            }
            output.extend_from_slice(operator.as_bytes());
        }
        None => output.extend_from_slice(&original.commands),
    }
    output.push(b' ');
    Ok(())
}

enum Element {
    Text(Vec<u8>),
    Move(f64),
}

struct Writer {
    output: Vec<u8>,
    array: Vec<Element>,
    /// Position in text space from the start of the command.
    pen: f64,
}

impl Writer {
    fn go(&mut self, x: f64, scale: f64, tolerance: f64) -> Result<()> {
        if (x - self.pen).abs() <= tolerance {
            return Ok(());
        }
        let value = (self.pen - x) * 1000.0 / scale;
        if !value.is_finite() || value.abs() > 1e9 {
            return Err(UNEDITABLE);
        }
        let value = (value * 1000.0).round() / 1000.0;
        self.pen -= value / 1000.0 * scale;
        self.array.push(Element::Move(value));
        Ok(())
    }

    fn flush(&mut self) {
        if self.array.is_empty() {
            return;
        }
        let mut run: Vec<u8> = Vec::new();
        let array = std::mem::take(&mut self.array);
        let simple = array
            .iter()
            .all(|element| matches!(element, Element::Text(_)));
        if !simple {
            self.output.push(b'[');
        }
        for element in array {
            match element {
                Element::Text(bytes) => run.extend(bytes),
                Element::Move(value) => {
                    if !run.is_empty() {
                        write_text(&mut self.output, &std::mem::take(&mut run));
                    }
                    self.output.push(b' ');
                    write_number(&mut self.output, value);
                    self.output.push(b' ');
                }
            }
        }
        if !run.is_empty() {
            write_text(&mut self.output, &run);
        }
        self.output
            .extend_from_slice(if simple { b" Tj " } else { b"] TJ " });
    }
}

fn built_in_has(text: &str) -> bool {
    use skrifa::MetadataProvider;
    skrifa::FontRef::new(Face::default().bytes())
        .is_ok_and(|font| text.chars().all(|c| font.charmap().map(c).is_some()))
}

/// Separate characters the built-in fonts lack, one by one, from the rest.
fn split_symbols(text: &str) -> Vec<(bool, &str)> {
    let mut output: Vec<(bool, &str)> = Vec::new();
    let mut start = 0;
    for (index, c) in text.char_indices() {
        let end = index + c.len_utf8();
        if !built_in_has(&text[index..end]) {
            if start < index {
                output.push((false, &text[start..index]));
            }
            output.push((true, &text[index..end]));
            start = end;
        }
    }
    if start < text.len() {
        output.push((false, &text[start..]));
    }
    output
}

fn scale(look: &mut Look, factor: f64) {
    if factor != 1.0 {
        look.size *= factor;
        look.character_space *= factor;
        look.word_space *= factor;
        look.rise *= factor;
    }
}

fn apply(matrix: Matrix, point: [f64; 2]) -> [f64; 2] {
    let [a, b, c, d, e, f] = matrix;
    [
        a * point[0] + c * point[1] + e,
        b * point[0] + d * point[1] + f,
    ]
}

fn code_bytes(code: u32, length: u8) -> Vec<u8> {
    let bytes = code.to_be_bytes();
    bytes[4 - usize::from(length.clamp(1, 4))..].to_vec()
}

/// The closest cell drawn by a glyph, earlier ones first.
fn nearest(line: &Line, cell: usize) -> Option<(usize, usize)> {
    let cell = cell.min(line.cells.len().saturating_sub(1));
    (0..=cell)
        .rev()
        .chain(cell + 1..line.cells.len())
        .find_map(|index| Some((index, line.cells[index].glyph?)))
}

/// Split cells or text into words and the spaces between them.
fn words<'a>(cells: impl Iterator<Item = &'a str>) -> Vec<Range<usize>> {
    let mut output: Vec<Range<usize>> = Vec::new();
    let mut blank = true;
    for (index, cell) in cells.enumerate() {
        let space = cell == " ";
        match output.last_mut() {
            Some(last) if !space && !blank => last.end = index + 1,
            _ => output.push(index..index + 1),
        }
        blank = space;
    }
    output
}

/// Find what stays, so that untouched words keep their glyphs.
pub(super) fn compare(line: &Line, new: &str) -> Vec<Piece> {
    let old: Vec<&str> = line.cells.iter().map(|cell| cell.text.as_str()).collect();
    let characters: Vec<String> = new.chars().map(String::from).collect();
    let characters: Vec<&str> = characters.iter().map(String::as_str).collect();
    let old_words = words(old.iter().copied());
    let new_words = words(characters.iter().copied());
    let old_text: Vec<String> = old_words.iter().map(|r| old[r.clone()].concat()).collect();
    let new_text: Vec<String> = new_words
        .iter()
        .map(|r| characters[r.clone()].concat())
        .collect();
    // Longest common list of words, preferring the start of the line.
    let width = new_text.len() + 1;
    let mut table = vec![0u32; (old_text.len() + 1) * width];
    for i in (0..old_text.len()).rev() {
        for j in (0..new_text.len()).rev() {
            table[i * width + j] = if old_text[i] == new_text[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut output = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut old_at, mut new_at) = (0, 0);
    loop {
        let same = i < old_text.len() && j < new_text.len() && old_text[i] == new_text[j];
        let done = i == old_text.len() && j == new_text.len();
        if same || done {
            let old_end = old_words.get(i).map_or(old.len(), |word| word.start);
            let new_end = new_words.get(j).map_or(characters.len(), |word| word.start);
            change(
                &old,
                old_at..old_end,
                &characters[new_at..new_end],
                &mut output,
            );
            if done {
                return output;
            }
            output.extend(old_words[i].clone().map(Piece::Keep));
            old_at = old_words[i].end;
            new_at = new_words[j].end;
            i += 1;
            j += 1;
        } else if j == new_text.len()
            || i < old_text.len() && table[(i + 1) * width + j] >= table[i * width + j + 1]
        {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// Replace cells by characters, keeping what both ends share.
fn change(old: &[&str], range: Range<usize>, new: &[&str], output: &mut Vec<Piece>) {
    let (mut start, mut end) = (range.start, range.end);
    let (mut from, mut to) = (0, new.len());
    // A cell can hold several characters, such as a joined "fi".
    while start < end {
        let count = old[start].chars().count();
        if from + count > to || new[from..from + count].concat() != old[start] {
            break;
        }
        output.push(Piece::Keep(start));
        start += 1;
        from += count;
    }
    let mut tail = Vec::new();
    while start < end {
        let count = old[end - 1].chars().count();
        if from + count > to || new[to - count..to].concat() != old[end - 1] {
            break;
        }
        end -= 1;
        to -= count;
        tail.push(Piece::Keep(end));
    }
    if start < end || from < to {
        output.push(Piece::Insert {
            text: new[from..to].concat(),
            replaces: start..end,
            like: if start < end {
                start
            } else {
                start.saturating_sub(1)
            },
        });
    }
    output.extend(tail.into_iter().rev());
}
