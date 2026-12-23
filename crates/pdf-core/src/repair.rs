//! Second chance for damaged files: find the objects themselves when the table that
//! should list them is wrong or missing. Nothing is invented: a file whose pages are
//! gone is still refused.

use crate::{Error, MAX_OBJECTS, Result};
use lopdf::{Document, Object, ObjectId};
use std::collections::BTreeMap;

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\r' | b'\t' | 0 | 12)
}

fn find(bytes: &[u8], from: usize, word: &[u8]) -> Option<usize> {
    let start = bytes.get(from..)?;
    start
        .windows(word.len())
        .position(|part| part == word)
        .map(|at| from + at)
}

/// The number that ends right before `end`, and where it starts.
fn number_before(bytes: &[u8], end: usize) -> Option<(u32, usize)> {
    let digits = bytes[..end]
        .iter()
        .rev()
        .take(10)
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let text = std::str::from_utf8(&bytes[end - digits..end]).ok()?;
    Some((text.parse().ok()?, end - digits))
}

fn spaces_before(bytes: &[u8], end: usize) -> usize {
    let spaces = bytes[..end].iter().rev().take_while(|b| is_space(**b));
    end - spaces.count()
}

/// `7 0 obj` whose keyword is at `at`: the object's number and place.
fn heading(bytes: &[u8], at: usize) -> Option<(ObjectId, usize)> {
    let end = spaces_before(bytes, at);
    let (generation, start) = number_before(bytes, end)?;
    let end = spaces_before(bytes, start);
    if end == start {
        return None;
    }
    let (number, start) = number_before(bytes, end)?;
    Some(((number, u16::try_from(generation).ok()?), start))
}

/// Generation and place of each object, by number.
type Objects = BTreeMap<u32, (u16, usize)>;

/// Every object outside streams, the last one of each number, and the parts of the file
/// that can name the document's root.
fn scan(bytes: &[u8]) -> Result<(Objects, Vec<usize>)> {
    let mut objects = BTreeMap::new();
    let mut roots = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        if rest.starts_with(b"obj") {
            if let Some(((number, generation), start)) = heading(bytes, at)
                && (number as usize) < MAX_OBJECTS
            {
                objects.insert(number, (generation, start));
            }
            at += 3;
        } else if rest.starts_with(b"stream")
            && matches!(rest.get(6), Some(b'\r' | b'\n'))
            && bytes[..spaces_before(bytes, at)].ends_with(b">>")
        {
            // Data can contain anything, even other documents.
            at = find(bytes, at, b"endstream").map_or(bytes.len(), |end| end + 9);
        } else if rest.starts_with(b"/Root") {
            roots.push(at + 5);
            at += 5;
        } else {
            at += 1;
        }
    }
    if objects.len() > MAX_OBJECTS {
        return Err(Error::Limit("too many objects"));
    }
    Ok((objects, roots))
}

/// Read `7 0 R` after some blanks.
fn reference(bytes: &[u8], at: usize) -> Option<ObjectId> {
    let text = bytes.get(at..bytes.len().min(at + 40))?;
    let mut parts = text
        .split(|byte| is_space(*byte) || matches!(byte, b'/' | b'>'))
        .filter(|part| !part.is_empty())
        .map(|part| std::str::from_utf8(part).ok());
    let number = parts.next()??.parse().ok()?;
    let generation = parts.next()??.parse().ok()?;
    (parts.next()?? == "R").then_some((number, generation))
}

/// The same file followed by a new table of its objects, or nothing when it has no
/// document root or is protected by a password.
pub(crate) fn with_new_table(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    if find(bytes, 0, b"/Encrypt").is_some() {
        return Ok(None);
    }
    let (objects, roots) = scan(bytes)?;
    // The root can be inside a compressed object, so it need not be in the table.
    let root = roots.iter().rev().find_map(|at| reference(bytes, *at));
    let root = root.or_else(|| {
        objects.iter().find_map(|(number, (generation, start))| {
            let body = &bytes[*start..bytes.len().min(start + 4096)];
            let body = &body[..find(body, 0, b"endobj").unwrap_or(body.len())];
            let catalog = [&b"/Type/Catalog"[..], b"/Type /Catalog"]
                .iter()
                .any(|name| find(body, 0, name).is_some());
            catalog.then_some((*number, *generation))
        })
    });
    let Some(root) = root else { return Ok(None) };
    let Some(last) = objects.keys().next_back() else {
        return Ok(None);
    };
    let mut repaired = bytes.to_vec();
    repaired.extend_from_slice(b"\nendstream endobj\n");
    let table = repaired.len();
    let mut text = String::from("xref\n0 1\n0000000000 65535 f \n");
    for (number, (generation, start)) in &objects {
        if *number > 0 {
            text.push_str(&format!("{number} 1\n{start:010} {generation:05} n \n"));
        }
    }
    text.push_str(&format!(
        "trailer\n<</Size {} /Root {} {} R>>\nstartxref\n{table}\n%%EOF\n",
        last + 1,
        root.0,
        root.1
    ));
    repaired.extend_from_slice(text.as_bytes());
    Ok(Some(repaired))
}

/// A reference to an object the file does not have means "nothing" (ISO 32000, 7.3.10).
pub(crate) fn drop_missing(document: &mut Document) -> usize {
    fn clean(value: &mut Object, known: &impl Fn(ObjectId) -> bool, count: &mut usize) {
        let gone = |value: &Object| matches!(value, Object::Reference(id) if !known(*id));
        match value {
            Object::Array(values) => {
                for value in values {
                    if gone(value) {
                        *value = Object::Null;
                        *count += 1;
                    } else {
                        clean(value, known, count);
                    }
                }
            }
            Object::Dictionary(dictionary) => clean_entries(dictionary, known, count),
            Object::Stream(stream) => clean_entries(&mut stream.dict, known, count),
            _ => {}
        }
    }
    fn clean_entries(
        dictionary: &mut lopdf::Dictionary,
        known: &impl Fn(ObjectId) -> bool,
        count: &mut usize,
    ) {
        let missing: Vec<Vec<u8>> = dictionary
            .iter()
            .filter(|(_, value)| matches!(value, Object::Reference(id) if !known(*id)))
            .map(|(key, _)| key.clone())
            .collect();
        for key in missing {
            dictionary.remove(&key);
            *count += 1;
        }
        for (_, value) in dictionary.iter_mut() {
            clean(value, known, count);
        }
    }
    let ids: std::collections::HashSet<ObjectId> = document.objects.keys().copied().collect();
    let known = |id: ObjectId| ids.contains(&id);
    let mut count = 0;
    for object in document.objects.values_mut() {
        clean(object, &known, &mut count);
    }
    clean_entries(&mut document.trailer, &known, &mut count);
    count
}
