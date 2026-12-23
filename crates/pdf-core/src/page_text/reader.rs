//! Follow a page's commands and record where each glyph comes from and lands.

use super::fonts::{self, CodeInfo, PageFont, resolve};
use super::matrix::{IDENTITY, Matrix, then, translate};
use super::tokens::{self, Command, Token};
use crate::{Error, MAX_STREAM_BYTES, PdfDocument, Result};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

const MAX_GLYPHS: usize = 200_000;
const MAX_LAYERS: usize = 2_000;
const MAX_FORM_DEPTH: usize = 12;
const MAX_STATES: usize = 4_096;

/// A content stream that draws text: the page itself or a form placed on it.
pub(crate) struct Layer {
    /// Layer and command that placed this form. The page has none.
    pub parent: Option<(usize, usize)>,
    pub object: Option<ObjectId>,
    pub bytes: Rc<Vec<u8>>,
    pub commands: Rc<Vec<Command>>,
    pub resources: Option<Rc<Dictionary>>,
}

/// Color as the bytes that select it, reusable inside the same layer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Paint {
    pub commands: Rc<Vec<u8>>,
    /// Layer whose resources name the color, when it needs one.
    pub named_in: Option<usize>,
    /// Color for the screen when it is a plain one.
    pub rgb: Option<[f32; 3]>,
}

impl Paint {
    fn new(commands: &[u8], rgb: Option<[f32; 3]>) -> Self {
        Self {
            commands: Rc::new(commands.to_vec()),
            named_in: None,
            rgb,
        }
    }
}

/// Text state in effect when a show command runs.
#[derive(Clone, Debug)]
pub(crate) struct TextState {
    pub font: Option<usize>,
    pub font_name: Vec<u8>,
    /// Layer whose resources name the font.
    pub font_layer: usize,
    pub size: f64,
    pub character_space: f64,
    pub word_space: f64,
    /// 1 is the normal width.
    pub stretch: f64,
    pub leading: f64,
    pub rise: f64,
    pub mode: i64,
    pub fill: Paint,
    pub stroke: Paint,
}

/// One text-showing command.
#[derive(Clone, Debug)]
pub(crate) struct Show {
    pub layer: usize,
    pub command: usize,
    pub state: TextState,
    pub line_matrix: Matrix,
    /// Matrix before the first glyph, after any implied line change.
    pub text_matrix: Matrix,
    pub page_matrix: Matrix,
    /// Innermost marked content with replacement text, as a command index.
    pub replaced_by: Option<usize>,
    /// Part of an optional layer that is switched off.
    pub hidden: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Glyph {
    pub show: usize,
    /// Position of its string in the command's array.
    pub item: usize,
    pub code: u32,
    pub length: u8,
    pub text: Option<String>,
    pub inked: bool,
    /// Width for one unit of font size.
    pub width: f64,
    /// Movement in text space, spacing and stretch included.
    pub advance: f64,
    /// Movement from the start of the command to this glyph, in text space.
    pub before: f64,
    /// Page position of the glyph origin.
    pub origin: [f64; 2],
    /// Page vectors of one em along and above the baseline.
    pub along: [f64; 2],
    pub above: [f64; 2],
}

/// A content stream and its commands, shared by every use on the page.
type Parsed = (Rc<Vec<u8>>, Rc<Vec<Command>>);

#[derive(Default)]
pub(crate) struct PageContent {
    pub layers: Vec<Layer>,
    pub fonts: Vec<PageFont>,
    pub shows: Vec<Show>,
    pub glyphs: Vec<Glyph>,
    /// Visible part of the page.
    pub page: [f64; 4],
}

#[derive(Clone)]
struct Graphics {
    matrix: Matrix,
    text: TextState,
}

/// Bytes shown by a command, in order, with the numbers between them.
enum Part {
    Text { item: usize, bytes: Vec<u8> },
    Move(f64),
}

/// A show command waiting for its fonts to be decoded.
struct Pending {
    show: Show,
    parts: Vec<Part>,
    /// Set when this command continues the matrix of the previous one.
    continues: bool,
}

struct Reader<'a> {
    document: &'a Document,
    content: PageContent,
    pending: Vec<Pending>,
    known_fonts: HashMap<(usize, Vec<u8>), Option<usize>>,
    font_objects: BTreeMap<ObjectId, usize>,
    streams: HashMap<ObjectId, Parsed>,
    bytes: usize,
    switched_off: HashSet<ObjectId>,
}

#[derive(Clone, Copy)]
struct Mark {
    replaced: Option<usize>,
    hidden: bool,
}

/// Join the content streams of a page, as a viewer does.
pub(crate) fn page_bytes(document: &Document, page: ObjectId) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    let Ok(contents) = document.get_dictionary(page)?.get(b"Contents") else {
        return Ok(output);
    };
    let mut pending = vec![(contents, 0)];
    let mut parts = 0;
    while let Some((object, depth)) = pending.pop() {
        parts += 1;
        if depth > 8 || parts > 100_000 {
            return Err(Error::Limit("the page has too many content parts"));
        }
        match resolve(document, object) {
            Some(Object::Array(items)) => {
                pending.extend(items.iter().rev().map(|item| (item, depth + 1)));
            }
            Some(Object::Stream(stream)) => {
                let remaining = MAX_STREAM_BYTES.saturating_sub(output.len());
                output.extend(stream.get_plain_content_with_limit(remaining)?);
                output.push(b'\n');
            }
            _ => {}
        }
    }
    Ok(output)
}

impl PageContent {
    pub fn read(document: &PdfDocument, page: u32) -> Result<Self> {
        document.validate_selection(&[page])?;
        let id = document.pages[page as usize - 1];
        let document = &document.document;
        let bytes = page_bytes(document, id)?;
        let resources = crate::structure::inherited(document, id, b"Resources")?
            .and_then(|value| value.as_dict().ok())
            .map(|dict| Rc::new(dict.clone()));
        let mut reader = Reader {
            document,
            content: Self {
                page: crate::structure::crop_box(document, id)?.map(f64::from),
                ..Self::default()
            },
            pending: Vec::new(),
            known_fonts: HashMap::new(),
            font_objects: BTreeMap::new(),
            streams: HashMap::new(),
            bytes: bytes.len(),
            switched_off: switched_off(document),
        };
        let commands = tokens::commands(&bytes)?;
        reader.content.layers.push(Layer {
            parent: None,
            object: None,
            bytes: Rc::new(bytes),
            commands: Rc::new(commands),
            resources,
        });
        let black = Paint::new(b"0 g", Some([0.0; 3]));
        let start = Graphics {
            matrix: IDENTITY,
            text: TextState {
                font: None,
                font_name: Vec::new(),
                font_layer: 0,
                size: 1.0,
                character_space: 0.0,
                word_space: 0.0,
                stretch: 1.0,
                leading: 0.0,
                rise: 0.0,
                mode: 0,
                fill: black.clone(),
                stroke: Paint::new(b"0 G", black.rgb),
            },
        };
        reader.layer(0, start, 0, false)?;
        reader.finish()
    }
}

impl Reader<'_> {
    fn layer(&mut self, layer: usize, start: Graphics, depth: usize, hidden: bool) -> Result<()> {
        let bytes = self.content.layers[layer].bytes.clone();
        let commands = self.content.layers[layer].commands.clone();
        let mut graphics = start;
        let mut stack: Vec<Graphics> = Vec::new();
        let mut line = IDENTITY;
        let mut moved = true;
        let mut marks: Vec<Mark> = Vec::new();
        let mut color_spaces = [Vec::new(), Vec::new()];
        for (index, command) in commands.iter().enumerate() {
            let operator = &bytes[command.name.clone()];
            match operator {
                b"q" => {
                    if stack.len() >= MAX_STATES {
                        return Err(Error::Limit("the page nests too many drawing states"));
                    }
                    stack.push(graphics.clone());
                }
                b"Q" => {
                    if let Some(previous) = stack.pop() {
                        graphics = previous;
                    }
                }
                b"cm" => {
                    if let Some(matrix) = command.numbers::<6>() {
                        graphics.matrix = then(matrix, graphics.matrix);
                    }
                }
                b"BT" => {
                    line = IDENTITY;
                    moved = true;
                }
                b"Tf" => {
                    if let [.., name, size] = command.operands.as_slice()
                        && let (Some(name), Some(size)) = (name.name(), size.number())
                    {
                        graphics.text.font = self.font(layer, name);
                        graphics.text.font_name = name.to_vec();
                        graphics.text.font_layer = layer;
                        graphics.text.size = size;
                    }
                }
                b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Ts" | b"Tr" => {
                    if let Some([value]) = command.numbers::<1>() {
                        let text = &mut graphics.text;
                        match operator {
                            b"Tc" => text.character_space = value,
                            b"Tw" => text.word_space = value,
                            b"Tz" => text.stretch = value / 100.0,
                            b"TL" => text.leading = value,
                            b"Ts" => text.rise = value,
                            _ => text.mode = value as i64,
                        }
                    }
                }
                b"Td" | b"TD" => {
                    if let Some([x, y]) = command.numbers::<2>() {
                        if operator == b"TD" {
                            graphics.text.leading = -y;
                        }
                        line = then(translate(x, y), line);
                        moved = true;
                    }
                }
                b"Tm" => {
                    if let Some(matrix) = command.numbers::<6>() {
                        line = matrix;
                        moved = true;
                    }
                }
                b"T*" => {
                    line = then(translate(0.0, -graphics.text.leading), line);
                    moved = true;
                }
                b"Tj" | b"TJ" | b"'" | b"\"" => {
                    if operator == b"\""
                        && let [.., word, character, _] = command.operands.as_slice()
                        && let (Some(word), Some(character)) = (word.number(), character.number())
                    {
                        graphics.text.word_space = word;
                        graphics.text.character_space = character;
                    }
                    if matches!(operator, b"'" | b"\"") {
                        line = then(translate(0.0, -graphics.text.leading), line);
                        moved = true;
                    }
                    self.pending.push(Pending {
                        show: Show {
                            layer,
                            command: index,
                            state: graphics.text.clone(),
                            line_matrix: line,
                            text_matrix: line,
                            page_matrix: graphics.matrix,
                            replaced_by: marks.iter().rev().find_map(|mark| mark.replaced),
                            hidden: hidden || marks.iter().any(|mark| mark.hidden),
                        },
                        parts: parts(command),
                        continues: !std::mem::take(&mut moved),
                    });
                }
                b"g" | b"rg" | b"k" | b"G" | b"RG" | b"K" => {
                    let raw = &bytes[command.range()];
                    let rgb = match command.operands.len() {
                        1 => command.numbers::<1>().map(|[gray]| [gray as f32; 3]),
                        3 => command
                            .numbers::<3>()
                            .map(|color| color.map(|value| value as f32)),
                        4 => command.numbers::<4>().map(|[c, m, y, k]| {
                            [c, m, y].map(|ink| ((1.0 - ink) * (1.0 - k)) as f32)
                        }),
                        _ => None,
                    };
                    let paint = Paint::new(raw, rgb);
                    if operator[0].is_ascii_lowercase() {
                        graphics.text.fill = paint;
                    } else {
                        graphics.text.stroke = paint;
                    }
                }
                b"cs" | b"CS" => {
                    let raw = bytes[command.range()].to_vec();
                    let stroke = operator == b"CS";
                    let mut paint = Paint::new(&raw, None);
                    paint.named_in = Some(layer);
                    color_spaces[usize::from(stroke)] = raw;
                    if stroke {
                        graphics.text.stroke = paint;
                    } else {
                        graphics.text.fill = paint;
                    }
                }
                b"sc" | b"scn" | b"SC" | b"SCN" => {
                    let stroke = operator[0] == b'S';
                    let mut raw = color_spaces[usize::from(stroke)].clone();
                    raw.push(b' ');
                    raw.extend_from_slice(&bytes[command.range()]);
                    // Calibrated and profiled spaces look close enough on screen.
                    let rgb = match command.operands.len() {
                        1 => command.numbers::<1>().map(|[gray]| [gray as f32; 3]),
                        3 => command
                            .numbers::<3>()
                            .map(|color| color.map(|value| value as f32)),
                        _ => None,
                    };
                    let mut paint = Paint::new(&raw, rgb);
                    paint.named_in = Some(layer);
                    if stroke {
                        graphics.text.stroke = paint;
                    } else {
                        graphics.text.fill = paint;
                    }
                }
                b"BMC" => marks.push(Mark {
                    replaced: None,
                    hidden: false,
                }),
                b"BDC" => {
                    let hidden = match command.operands.as_slice() {
                        [tag, name] if tag.name() == Some(b"OC") => name
                            .name()
                            .and_then(|name| self.resource(layer, b"Properties", name))
                            .is_some_and(|value| self.is_off(value)),
                        _ => false,
                    };
                    marks.push(Mark {
                        replaced: self.replacement_text(layer, command).then_some(index),
                        hidden,
                    });
                }
                b"EMC" => {
                    marks.pop();
                }
                b"Do" => {
                    if let Some(name) = command.operands.last().and_then(|piece| piece.name()) {
                        let hidden = hidden || marks.iter().any(|mark| mark.hidden);
                        self.form(layer, index, name, &graphics, (depth, hidden))?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn resource(&self, layer: usize, kind: &[u8], name: &[u8]) -> Option<&Object> {
        let resources = self.content.layers[layer].resources.as_ref()?;
        let group = resolve_owned(self.document, resources.get(kind).ok()?)?;
        group.as_dict().ok()?.get(name).ok()
    }

    /// Whether an optional group, or a rule about several, is switched off.
    fn is_off(&self, value: &Object) -> bool {
        if value
            .as_reference()
            .is_ok_and(|id| self.switched_off.contains(&id))
        {
            return true;
        }
        let Some(dict) = resolve(self.document, value).and_then(|value| value.as_dict().ok())
        else {
            return false;
        };
        let Ok(groups) = dict.get(b"OCGs") else {
            return false;
        };
        let groups = match resolve(self.document, groups) {
            Some(Object::Array(items)) => items.clone(),
            _ => vec![groups.clone()],
        };
        let mut off = groups
            .iter()
            .filter_map(|group| group.as_reference().ok())
            .map(|id| self.switched_off.contains(&id))
            .peekable();
        if off.peek().is_none() {
            return false;
        }
        match dict.get(b"P").and_then(Object::as_name) {
            Ok(b"AllOn") => off.any(|off| off),
            Ok(b"AnyOff") => !off.any(|off| off),
            Ok(b"AllOff") => !off.all(|off| off),
            _ => off.all(|off| off),
        }
    }

    /// Whether marked content declares text that stands for its glyphs.
    fn replacement_text(&self, layer: usize, command: &Command) -> bool {
        match command.operands.last().map(|piece| &piece.token) {
            Some(Token::Dictionary(items)) => items
                .iter()
                .step_by(2)
                .any(|key| key.name() == Some(b"ActualText")),
            Some(Token::Name(name)) => self
                .resource(layer, b"Properties", name)
                .and_then(|value| resolve(self.document, value))
                .and_then(|value| value.as_dict().ok())
                .is_some_and(|dict| dict.has(b"ActualText")),
            _ => false,
        }
    }

    fn font(&mut self, layer: usize, name: &[u8]) -> Option<usize> {
        if let Some(known) = self.known_fonts.get(&(layer, name.to_vec())) {
            return *known;
        }
        let object = self.resource(layer, b"Font", name).cloned();
        let index = object.and_then(|object| {
            let id = object.as_reference().ok();
            if let Some(index) = id.and_then(|id| self.font_objects.get(&id)) {
                return Some(*index);
            }
            let font = PageFont::new(self.document, &object)?;
            self.content.fonts.push(font);
            let index = self.content.fonts.len() - 1;
            if let Some(id) = id {
                self.font_objects.insert(id, index);
            }
            Some(index)
        });
        self.known_fonts.insert((layer, name.to_vec()), index);
        index
    }

    fn form(
        &mut self,
        layer: usize,
        command: usize,
        name: &[u8],
        graphics: &Graphics,
        (depth, hidden): (usize, bool),
    ) -> Result<()> {
        let Some(id) = self
            .resource(layer, b"XObject", name)
            .and_then(|value| value.as_reference().ok())
        else {
            return Ok(());
        };
        let Ok(stream) = self.document.get_object(id).and_then(Object::as_stream) else {
            return Ok(());
        };
        if stream.dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Form") {
            return Ok(());
        }
        let hidden = hidden || stream.dict.get(b"OC").is_ok_and(|value| self.is_off(value));
        // A form that places itself would never end.
        let mut above = Some(layer);
        while let Some(index) = above {
            if self.content.layers[index].object == Some(id) {
                return Ok(());
            }
            above = self.content.layers[index].parent.map(|(layer, _)| layer);
        }
        if depth >= MAX_FORM_DEPTH || self.content.layers.len() >= MAX_LAYERS {
            return Err(Error::Limit("the page uses too many nested drawings"));
        }
        let (bytes, commands) = if let Some(known) = self.streams.get(&id) {
            known.clone()
        } else {
            let remaining = MAX_STREAM_BYTES.saturating_sub(self.bytes);
            let bytes = stream.get_plain_content_with_limit(remaining)?;
            self.bytes += bytes.len();
            let commands = tokens::commands(&bytes)?;
            let pair = (Rc::new(bytes), Rc::new(commands));
            self.streams.insert(id, pair.clone());
            pair
        };
        let matrix = stream
            .dict
            .get(b"Matrix")
            .ok()
            .and_then(|value| resolve(self.document, value))
            .and_then(|value| value.as_array().ok())
            .and_then(|items| {
                let mut matrix = IDENTITY;
                (items.len() == 6).then_some(())?;
                for (slot, item) in matrix.iter_mut().zip(items) {
                    *slot = f64::from(resolve(self.document, item)?.as_float().ok()?);
                }
                Some(matrix)
            })
            .unwrap_or(IDENTITY);
        let resources = stream
            .dict
            .get(b"Resources")
            .ok()
            .and_then(|value| resolve(self.document, value))
            .and_then(|value| value.as_dict().ok())
            .map(|dict| Rc::new(dict.clone()))
            .or_else(|| self.content.layers[layer].resources.clone());
        self.content.layers.push(Layer {
            parent: Some((layer, command)),
            object: Some(id),
            bytes,
            commands,
            resources,
        });
        let mut inner = graphics.clone();
        inner.matrix = then(matrix, graphics.matrix);
        self.layer(self.content.layers.len() - 1, inner, depth + 1, hidden)
    }

    /// Decode every font once, then place the glyphs.
    fn finish(mut self) -> Result<PageContent> {
        let mut strings: BTreeMap<usize, Vec<Vec<u8>>> = BTreeMap::new();
        for pending in &self.pending {
            let Some(font) = pending.show.state.font else {
                continue;
            };
            let list = strings.entry(font).or_default();
            for part in &pending.parts {
                if let Part::Text { bytes, .. } = part {
                    list.push(bytes.clone());
                }
            }
        }
        let mut decoded: BTreeMap<usize, std::vec::IntoIter<Vec<CodeInfo>>> = BTreeMap::new();
        for (font, strings) in strings {
            let object = self.content.fonts[font].object.clone();
            // A font the renderer cannot read shows nothing; its text is left alone.
            if let Ok(list) = fonts::probe(self.document, &object, &strings) {
                let seen = &mut self.content.fonts[font].seen;
                for info in list.iter().flatten() {
                    if let Some(text) = &info.text {
                        seen.entry(text.clone()).or_insert_with(|| info.clone());
                    }
                }
                decoded.insert(font, list.into_iter());
            }
        }
        let mut previous_end = IDENTITY;
        for pending in self.pending {
            let mut show = pending.show;
            if pending.continues {
                show.text_matrix = previous_end;
            }
            let state = &show.state;
            let scale = state.size * state.stretch;
            let base = then(show.text_matrix, show.page_matrix);
            let mut position = 0.0;
            let mut vertical = false;
            let mut codes = state.font.and_then(|font| decoded.get_mut(&font));
            for part in pending.parts {
                match part {
                    Part::Move(value) => position -= value / 1000.0 * scale,
                    Part::Text { item, .. } => {
                        let Some(list) = codes.as_mut().and_then(|codes| codes.next()) else {
                            continue;
                        };
                        for info in list {
                            vertical |= info.vertical;
                            let mut space = state.character_space;
                            if info.code == 32 && info.length == 1 {
                                space += state.word_space;
                            }
                            let advance = info.width * scale + space * state.stretch;
                            if self.content.glyphs.len() >= MAX_GLYPHS {
                                return Err(Error::Limit("the page has too much text"));
                            }
                            let [a, b, c, d, _, _] = base;
                            let origin = then(translate(position, state.rise), base);
                            self.content.glyphs.push(Glyph {
                                show: self.content.shows.len(),
                                item,
                                code: info.code,
                                length: info.length,
                                text: info.text,
                                inked: info.inked,
                                width: info.width,
                                advance,
                                before: position,
                                origin: [origin[4], origin[5]],
                                along: [a * scale, b * scale],
                                above: [c * state.size, d * state.size],
                            });
                            position += advance;
                        }
                    }
                }
            }
            if vertical || show.hidden {
                // Vertical writing moves differently; leave it to the renderer.
                while self
                    .content
                    .glyphs
                    .last()
                    .is_some_and(|glyph| glyph.show == self.content.shows.len())
                {
                    self.content.glyphs.pop();
                }
            }
            previous_end = then(translate(position, 0.0), show.text_matrix);
            self.content.shows.push(show);
        }
        Ok(self.content)
    }
}

/// Optional groups that are off when the document opens.
fn switched_off(document: &Document) -> HashSet<ObjectId> {
    let list = |dict: &Dictionary, key: &[u8]| -> Vec<ObjectId> {
        dict.get(key)
            .ok()
            .and_then(|value| resolve(document, value))
            .and_then(|value| value.as_array().ok())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_reference().ok())
                    .collect()
            })
            .unwrap_or_default()
    };
    let read = || {
        let properties = resolve(
            document,
            document.catalog().ok()?.get(b"OCProperties").ok()?,
        )?
        .as_dict()
        .ok()?;
        let initial = resolve(document, properties.get(b"D").ok()?)?
            .as_dict()
            .ok()?;
        let mut off: HashSet<_> = list(initial, b"OFF").into_iter().collect();
        if initial.get(b"BaseState").and_then(Object::as_name).ok() == Some(b"OFF") {
            off.extend(list(properties, b"OCGs"));
            for id in list(initial, b"ON") {
                off.remove(&id);
            }
        }
        Some(off)
    };
    read().unwrap_or_default()
}

/// Like [`resolve`], for a value that does not borrow from the document.
fn resolve_owned<'a>(document: &'a Document, object: &'a Object) -> Option<&'a Object> {
    match object {
        Object::Reference(_) => resolve(document, object),
        other => Some(other),
    }
}

fn parts(command: &Command) -> Vec<Part> {
    let Some(last) = command.operands.last() else {
        return Vec::new();
    };
    match &last.token {
        Token::Text(bytes) => vec![Part::Text {
            item: 0,
            bytes: bytes.clone(),
        }],
        Token::Array(items) => items
            .iter()
            .enumerate()
            .filter_map(|(item, piece)| match &piece.token {
                Token::Text(bytes) => Some(Part::Text {
                    item,
                    bytes: bytes.clone(),
                }),
                Token::Number(value) => Some(Part::Move(*value)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}
