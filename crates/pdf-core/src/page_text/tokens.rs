//! Tolerant content-stream reader that remembers where every piece came from.
//!
//! Everyday files contain small mistakes that viewers accept. The reader skips
//! them the same way, and an edit replaces only the bytes it is about.

use crate::{Error, Result};
use std::ops::Range;

const MAX_COMMANDS: usize = 1_500_000;
const MAX_OPERANDS: usize = 512;
const MAX_NESTING: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Token {
    Number(f64),
    Text(Vec<u8>),
    Name(Vec<u8>),
    Array(Vec<Piece>),
    /// Alternating names and values.
    Dictionary(Vec<Piece>),
    /// `true`, `false` or `null`.
    Constant,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Piece {
    pub token: Token,
    pub range: Range<usize>,
}

impl Piece {
    pub fn number(&self) -> Option<f64> {
        match self.token {
            Token::Number(value) => Some(value),
            _ => None,
        }
    }
    pub fn name(&self) -> Option<&[u8]> {
        match &self.token {
            Token::Name(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Command {
    pub name: Range<usize>,
    pub operands: Vec<Piece>,
}

impl Command {
    /// From the first operand to the end of the operator.
    pub fn range(&self) -> Range<usize> {
        let start = self
            .operands
            .first()
            .map_or(self.name.start, |piece| piece.range.start);
        start..self.name.end
    }
    pub fn numbers<const N: usize>(&self) -> Option<[f64; N]> {
        let start = self.operands.len().checked_sub(N)?;
        let mut output = [0.0; N];
        for (slot, piece) in output.iter_mut().zip(&self.operands[start..]) {
            *slot = piece.number()?;
        }
        Some(output)
    }
}

pub(crate) fn commands(bytes: &[u8]) -> Result<Vec<Command>> {
    let mut reader = Reader { bytes, at: 0 };
    let mut output = Vec::new();
    let mut operands: Vec<Piece> = Vec::new();
    loop {
        reader.space();
        let Some(&byte) = bytes.get(reader.at) else {
            break;
        };
        if let Some(piece) = reader.operand(0)? {
            if operands.len() >= MAX_OPERANDS {
                operands.remove(0);
            }
            operands.push(piece);
            continue;
        }
        if special(byte) {
            // A stray delimiter: viewers ignore it.
            reader.at += 1;
            continue;
        }
        let start = reader.at;
        while bytes.get(reader.at).is_some_and(|byte| regular(*byte)) {
            reader.at += 1;
        }
        let name = start..reader.at;
        if &bytes[name.clone()] == b"BI" {
            operands.clear();
            reader.inline_image();
            continue;
        }
        if output.len() >= MAX_COMMANDS {
            return Err(Error::Limit("the page has too many drawing commands"));
        }
        output.push(Command {
            name,
            operands: std::mem::take(&mut operands),
        });
    }
    Ok(output)
}

fn white(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}
fn special(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}
fn regular(byte: u8) -> bool {
    !white(byte) && !special(byte)
}
fn hex(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|value| value as u8)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn space(&mut self) {
        while let Some(&byte) = self.bytes.get(self.at) {
            if white(byte) {
                self.at += 1;
            } else if byte == b'%' {
                while self
                    .bytes
                    .get(self.at)
                    .is_some_and(|byte| !matches!(byte, b'\r' | b'\n'))
                {
                    self.at += 1;
                }
            } else {
                break;
            }
        }
    }

    /// Read one operand, or nothing when an operator or a stray delimiter follows.
    fn operand(&mut self, depth: usize) -> Result<Option<Piece>> {
        if depth > MAX_NESTING {
            return Err(Error::Limit("page content is nested too deeply"));
        }
        let start = self.at;
        let Some(&byte) = self.bytes.get(start) else {
            return Ok(None);
        };
        let token = match byte {
            b'/' => {
                self.at += 1;
                Token::Name(self.name())
            }
            b'(' => {
                self.at += 1;
                Token::Text(self.literal())
            }
            b'<' if self.bytes.get(start + 1) == Some(&b'<') => {
                self.at += 2;
                Token::Dictionary(self.list(b'>', depth)?)
            }
            b'<' => {
                self.at += 1;
                Token::Text(self.hexadecimal())
            }
            b'[' => {
                self.at += 1;
                Token::Array(self.list(b']', depth)?)
            }
            b'+' | b'-' | b'.' | b'0'..=b'9' => {
                let mut end = start;
                while self.bytes.get(end).is_some_and(|byte| regular(*byte)) {
                    end += 1;
                }
                let Some((value, used)) = number(&self.bytes[start..end]) else {
                    return Ok(None);
                };
                self.at = start + used;
                Token::Number(value)
            }
            byte if regular(byte) => {
                let mut end = start;
                while self.bytes.get(end).is_some_and(|byte| regular(*byte)) {
                    end += 1;
                }
                if !matches!(&self.bytes[start..end], b"true" | b"false" | b"null") {
                    return Ok(None);
                }
                self.at = end;
                Token::Constant
            }
            _ => return Ok(None),
        };
        Ok(Some(Piece {
            token,
            range: start..self.at,
        }))
    }

    fn list(&mut self, close: u8, depth: usize) -> Result<Vec<Piece>> {
        let mut items = Vec::new();
        loop {
            self.space();
            let Some(&byte) = self.bytes.get(self.at) else {
                break;
            };
            if byte == close {
                self.at += 1;
                if close == b'>' && self.bytes.get(self.at) == Some(&b'>') {
                    self.at += 1;
                }
                break;
            }
            match self.operand(depth + 1)? {
                Some(piece) => items.push(piece),
                None if special(byte) => self.at += 1,
                // An operator inside means the bracket was never closed.
                None => break,
            }
        }
        Ok(items)
    }

    fn name(&mut self) -> Vec<u8> {
        let mut output = Vec::new();
        while let Some(&byte) = self.bytes.get(self.at) {
            if !regular(byte) {
                break;
            }
            self.at += 1;
            let escaped = (byte == b'#')
                .then(|| {
                    let high = hex(*self.bytes.get(self.at)?)?;
                    let low = hex(*self.bytes.get(self.at + 1)?)?;
                    Some(high * 16 + low)
                })
                .flatten();
            if let Some(value) = escaped {
                self.at += 2;
                output.push(value);
            } else {
                output.push(byte);
            }
        }
        output
    }

    fn literal(&mut self) -> Vec<u8> {
        let mut output = Vec::new();
        let mut nesting = 1;
        while let Some(&byte) = self.bytes.get(self.at) {
            self.at += 1;
            match byte {
                b'(' => nesting += 1,
                b')' => {
                    nesting -= 1;
                    if nesting == 0 {
                        break;
                    }
                }
                b'\r' => {
                    if self.bytes.get(self.at) == Some(&b'\n') {
                        self.at += 1;
                    }
                    output.push(b'\n');
                    continue;
                }
                b'\\' => {
                    let Some(&next) = self.bytes.get(self.at) else {
                        break;
                    };
                    self.at += 1;
                    match next {
                        b'n' => output.push(b'\n'),
                        b'r' => output.push(b'\r'),
                        b't' => output.push(b'\t'),
                        b'b' => output.push(8),
                        b'f' => output.push(12),
                        b'\n' => {}
                        b'\r' => {
                            if self.bytes.get(self.at) == Some(&b'\n') {
                                self.at += 1;
                            }
                        }
                        b'0'..=b'7' => {
                            let mut value = u32::from(next - b'0');
                            for _ in 0..2 {
                                match self.bytes.get(self.at) {
                                    Some(digit @ b'0'..=b'7') => {
                                        value = value * 8 + u32::from(digit - b'0');
                                        self.at += 1;
                                    }
                                    _ => break,
                                }
                            }
                            output.push(value as u8);
                        }
                        other => output.push(other),
                    }
                    continue;
                }
                _ => {}
            }
            output.push(byte);
        }
        output
    }

    fn hexadecimal(&mut self) -> Vec<u8> {
        let mut output = Vec::new();
        let mut high = None;
        while let Some(&byte) = self.bytes.get(self.at) {
            self.at += 1;
            if byte == b'>' {
                break;
            }
            let Some(value) = hex(byte) else { continue };
            match high.take() {
                None => high = Some(value),
                Some(first) => output.push(first * 16 + value),
            }
        }
        if let Some(first) = high {
            output.push(first * 16);
        }
        output
    }

    /// Skip `BI … ID data EI`. The data is binary, so its end is recognised by an
    /// `EI` standing alone and followed by something that reads as page content.
    fn inline_image(&mut self) {
        while self.at < self.bytes.len() {
            self.space();
            let start = self.at;
            match self.operand(1) {
                Ok(Some(_)) => continue,
                Ok(None) => {}
                Err(_) => return,
            }
            while self.bytes.get(self.at).is_some_and(|byte| regular(*byte)) {
                self.at += 1;
            }
            if &self.bytes[start..self.at] == b"ID" {
                break;
            }
            if self.at == start {
                self.at += 1;
            }
        }
        self.at += 1;
        let mut position = self.at;
        while position + 1 < self.bytes.len() {
            let alone = &self.bytes[position..position + 2] == b"EI"
                && (position == self.at || white(self.bytes[position - 1]))
                && self
                    .bytes
                    .get(position + 2)
                    .is_none_or(|byte| white(*byte) || special(*byte));
            if alone {
                let after = &self.bytes[position + 2..self.bytes.len().min(position + 34)];
                if after
                    .iter()
                    .all(|byte| white(*byte) && *byte != 0 || (32..127).contains(byte))
                {
                    self.at = position + 2;
                    return;
                }
            }
            position += 1;
        }
        self.at = self.bytes.len();
    }
}

/// Read a number at the start of an atom. Viewers accept `--5`, `5-3` and `1.2.3`.
fn number(atom: &[u8]) -> Option<(f64, usize)> {
    let mut at = 0;
    let mut negative = false;
    while let Some(sign @ (b'+' | b'-')) = atom.get(at) {
        negative |= *sign == b'-';
        at += 1;
    }
    let mut value = 0.0f64;
    let mut scale = 0.0f64;
    let mut digits = 0;
    while let Some(&byte) = atom.get(at) {
        match byte {
            b'0'..=b'9' => {
                digits += 1;
                // Digits beyond the precision of a number change nothing.
                if value < 1e15 {
                    value = value * 10.0 + f64::from(byte - b'0');
                    scale *= 10.0;
                } else if scale == 0.0 {
                    value *= 10.0;
                }
            }
            b'.' if scale == 0.0 => scale = 1.0,
            // A second point or sign ends the useful part.
            b'.' | b'-' => {
                at = atom.len();
                break;
            }
            _ => break,
        }
        at += 1;
    }
    if digits == 0 && scale == 0.0 || !value.is_finite() {
        return None;
    }
    if scale > 1.0 {
        value /= scale;
    }
    Some((if negative { -value } else { value }, at))
}

/// Write a number the way content streams expect it.
pub(crate) fn write_number(output: &mut Vec<u8>, value: f64) {
    let rounded = (value * 100_000.0).round() / 100_000.0;
    let text = if rounded == 0.0 {
        "0".to_owned()
    } else {
        format!("{rounded}")
    };
    output.extend_from_slice(text.as_bytes());
}

pub(crate) fn write_name(output: &mut Vec<u8>, name: &[u8]) {
    output.push(b'/');
    for &byte in name {
        if regular(byte) && byte != b'#' && (33..127).contains(&byte) {
            output.push(byte);
        } else {
            output.extend_from_slice(format!("#{byte:02X}").as_bytes());
        }
    }
}

pub(crate) fn write_text(output: &mut Vec<u8>, bytes: &[u8]) {
    if bytes.iter().all(|byte| (32..127).contains(byte)) {
        output.push(b'(');
        for &byte in bytes {
            if matches!(byte, b'(' | b')' | b'\\') {
                output.push(b'\\');
            }
            output.push(byte);
        }
        output.push(b')');
    } else {
        output.push(b'<');
        for byte in bytes {
            output.extend_from_slice(format!("{byte:02X}").as_bytes());
        }
        output.push(b'>');
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn names(bytes: &[u8]) -> Vec<String> {
        commands(bytes)
            .unwrap()
            .iter()
            .map(|command| String::from_utf8_lossy(&bytes[command.name.clone()]).into_owned())
            .collect()
    }

    #[test]
    fn reads_every_operand_kind_with_its_place() {
        let bytes = b"% note\nq 1 0 0 -1 .5 -.25 cm BT /F#31 12 Tf [(a\\)\\101) -20 <4 2>] TJ \
            /Span <</MCID 3/ActualText(x)>> BDC (l\\\nm) ' EMC ET Q";
        let list = commands(bytes).unwrap();
        assert_eq!(
            names(bytes),
            ["q", "cm", "BT", "Tf", "TJ", "BDC", "'", "EMC", "ET", "Q"]
        );
        assert_eq!(
            list[1].numbers::<6>().unwrap(),
            [1.0, 0.0, 0.0, -1.0, 0.5, -0.25]
        );
        assert_eq!(list[3].operands[0].name(), Some(b"F1".as_slice()));
        let Token::Array(items) = &list[4].operands[0].token else {
            panic!("array");
        };
        assert_eq!(items[0].token, Token::Text(b"a)A".to_vec()));
        assert_eq!(&bytes[items[1].range.clone()], b"-20");
        assert_eq!(items[2].token, Token::Text(b"B".to_vec()));
        assert_eq!(list[6].operands[0].token, Token::Text(b"lm".to_vec()));
        assert_eq!(&bytes[list[3].range()], b"/F#31 12 Tf");
    }

    #[test]
    fn everyday_mistakes_do_not_stop_reading() {
        assert_eq!(names(b"1 0 0 RG ) ] > } q 5-3 w Q"), ["RG", "q", "w", "Q"]);
        assert_eq!(names(b"[(a) 3 TJ ET"), ["TJ", "ET"]);
        assert_eq!(names(b"(never closed"), Vec::<String>::new());
        assert_eq!(number(b"--5"), Some((-5.0, 3)));
        assert_eq!(number(b"0.5.2"), Some((0.5, 5)));
        assert_eq!(number(b"."), Some((0.0, 1)));
        assert_eq!(number(b"-"), None);
        assert_eq!(number(b"12Tf"), Some((12.0, 2)));
    }

    #[test]
    fn picture_data_is_not_read_as_commands() {
        let bytes = b"q BI /W 2 /H 1 /BPC 8 /CS /G ID \x00EI\xff EI \x01\xfe BT\nEI Q BT ET";
        assert_eq!(names(bytes), ["q", "Q", "BT", "ET"]);
        assert_eq!(names(b"BI /W 1 ID abc"), Vec::<String>::new());
    }

    #[test]
    fn written_pieces_read_back_unchanged() {
        let mut bytes = Vec::new();
        write_name(&mut bytes, b"A b#/");
        bytes.push(b' ');
        write_text(&mut bytes, b"a(b)\\c");
        bytes.push(b' ');
        write_text(&mut bytes, &[0, 200, 40]);
        bytes.push(b' ');
        write_number(&mut bytes, -0.123_456_78);
        bytes.extend_from_slice(b" x");
        let list = commands(&bytes).unwrap();
        assert_eq!(list[0].operands[0].name(), Some(b"A b#/".as_slice()));
        assert_eq!(list[0].operands[1].token, Token::Text(b"a(b)\\c".to_vec()));
        assert_eq!(list[0].operands[2].token, Token::Text(vec![0, 200, 40]));
        assert_eq!(list[0].operands[3].number(), Some(-0.12346));
    }

    #[test]
    fn any_bytes_end_without_panicking() {
        let seeds: [&[u8]; 6] = [
            b"[[[[(((<<<</A",
            b"BI ID EI",
            b"<</K [1 2 <</Z (]>>",
            b"\\)(\\",
            b"/#4",
            b"%",
        ];
        for seed in seeds {
            for start in 0..seed.len() {
                let _ = commands(&seed[start..]);
            }
        }
        assert!(commands(&vec![b'['; 100]).is_err());
    }
}
