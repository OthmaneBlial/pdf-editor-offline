//! Change lines of text in place.
//!
//! Only the commands that draw a changed line are rewritten. Glyphs that stay
//! keep their code, font and spacing; new ones use the font of their neighbour
//! or, when it lacks a character, a built-in one. The page is then read again
//! and every glyph must be where the edit meant it to be.

use super::blocks::Block;
use super::flow::Flow;
use super::fonts::{CodeInfo, probe, resolve};
use super::lines::{Line, length};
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
pub(super) struct Item {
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

/// Start, end and glyph of new text. A space may have no glyph.
pub(super) type Typeset = (f64, f64, Option<Item>);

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
    /// Right edges shared by several lines of the page.
    pub edges: Vec<f64>,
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
            edges: edges(&content, &lines),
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

impl Look {
    fn enlarge(&mut self, factor: f64) {
        if factor != 1.0 {
            self.size *= factor;
            self.character_space *= factor;
            self.word_space *= factor;
            self.rise *= factor;
        }
    }
}

impl Item {
    pub fn shows(&self, text: &str) -> bool {
        self.text.as_deref() == Some(text)
    }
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
        Flow::new(self, block, lines, style, factor).apply(self, &edit.text, edit.offset)
    }

    pub fn remove(&mut self, glyph: usize) {
        self.plan.removed.insert(glyph);
        self.plan.shows.insert(self.content.glyphs[glyph].show);
    }

    /// Give a glyph of the page its place, size and color.
    pub fn keep(&mut self, glyph: usize, target: [f64; 2], color: Option<[f32; 3]>, factor: f64) {
        let info = &self.content.glyphs[glyph];
        let mut item = info.item(self.content.shows[info.show].state.look());
        item.target = target;
        item.look.enlarge(factor);
        item.look.color = color;
        self.plan.shows.insert(info.show);
        self.plan.moved.insert(glyph, item);
    }

    /// Write a new glyph after another one, or before it.
    pub fn add(
        &mut self,
        (host, before): (usize, bool),
        mut item: Item,
        target: [f64; 2],
        color: Option<[f32; 3]>,
        factor: f64,
    ) {
        item.target = target;
        item.look.enlarge(factor);
        item.look.color = color;
        self.plan.shows.insert(self.content.glyphs[host].show);
        let list = if before {
            &mut self.plan.before
        } else {
            &mut self.plan.after
        };
        list.entry(host).or_default().push(item);
    }

    /// Whether text beside one glyph would look the same beside the other.
    pub fn same_state(&self, a: usize, b: Option<usize>) -> bool {
        let Some(b) = b else { return false };
        let [a, b] = [a, b].map(|glyph| &self.content.shows[self.content.glyphs[glyph].show]);
        a.command == b.command && a.layer == b.layer
            || a.layer == b.layer
                && a.state.font == b.state.font
                && a.state.stretch == b.state.stretch
                && a.state.mode == b.state.mode
                && a.state.look() == b.state.look()
                && a.state.fill == b.state.fill
                && a.state.stroke == b.state.stroke
                && a.page_matrix == b.page_matrix
                && a.text_matrix[..4] == b.text_matrix[..4]
    }

    /// Whether two cells are drawn with the same font, size and color.
    pub fn alike(&self, a: (&Line, usize), b: (&Line, usize)) -> bool {
        let [Some(a), Some(b)] = [a, b].map(|(line, cell)| line.nearest(cell)) else {
            return false;
        };
        self.same_state(a, Some(b))
    }

    /// New text that looks like a cell: start, end and glyph, in page points.
    pub fn typeset(
        &mut self,
        text: &str,
        line: &Line,
        cell: usize,
        style: TextStyle,
        gap: Option<f64>,
    ) -> Result<Vec<Typeset>> {
        let host = line.nearest(cell).ok_or(UNEDITABLE)?;
        let glyph = &self.content.glyphs[host];
        let mut state = self.content.shows[glyph.show].state.clone();
        if !line.spaced {
            state.character_space = 0.0;
        }
        // Page points for one unit of text space.
        let unit = length(glyph.along) / (state.size * state.stretch);
        let restyled = style.bold.is_some() || style.italic.is_some() || style.family.is_some();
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
        let mut output = self.encoded(text, &state, face, gap.map(|gap| gap / unit))?;
        for (start, end, _) in &mut output {
            *start *= unit;
            *end *= unit;
        }
        Ok(output)
    }

    /// Codes for new text with their start and end in text space.
    fn encoded(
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

pub(super) fn built_in_has(text: &str) -> bool {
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

fn apply(matrix: Matrix, point: [f64; 2]) -> [f64; 2] {
    let [a, b, c, d, e, f] = matrix;
    [
        a * point[0] + c * point[1] + e,
        b * point[0] + d * point[1] + f,
    ]
}

/// Places where at least three upright lines end.
fn edges(content: &PageContent, lines: &[Line]) -> Vec<f64> {
    let mut ends: Vec<f64> = lines
        .iter()
        .filter(|line| line.direction[0] > 0.9999)
        .map(|line| content.extent(line).end)
        .collect();
    ends.sort_by(f64::total_cmp);
    ends.windows(3)
        .filter(|three| three[2] - three[0] < 1.0)
        .map(|three| three[2])
        .collect()
}

fn code_bytes(code: u32, length: u8) -> Vec<u8> {
    let bytes = code.to_be_bytes();
    bytes[4 - usize::from(length.clamp(1, 4))..].to_vec()
}
