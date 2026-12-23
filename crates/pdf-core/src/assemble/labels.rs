//! Page labels such as “iv” or “A-3”, which belong to positions in the file.

use super::{MAX_DEPTH, MAX_ENTRIES, catalog_mut, entry, resolve};
use crate::{Error, Result};
use lopdf::{Dictionary, Document, Object, dictionary};
use std::collections::BTreeMap;

/// How one page is labelled.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Label {
    style: Option<Vec<u8>>,
    prefix: Option<Object>,
    number: i64,
}

impl Label {
    pub(crate) fn plain(number: i64) -> Self {
        Self {
            style: Some(b"D".to_vec()),
            prefix: None,
            number,
        }
    }
}

/// The label of every page, or nothing when the document has none.
pub(crate) fn read(document: &Document, count: usize) -> Result<Option<Vec<Label>>> {
    let root = entry(document, document.catalog()?, b"PageLabels");
    if root.as_dict().is_err() {
        return Ok(None);
    }
    let mut ranges = BTreeMap::new();
    let mut pending = vec![(root, 0usize)];
    let mut visited = 0usize;
    while let Some((node, depth)) = pending.pop() {
        visited += 1;
        if depth > MAX_DEPTH || visited > MAX_ENTRIES {
            return Err(Error::Limit("page label tree is too large"));
        }
        let Ok(node) = node.as_dict() else { continue };
        if let Ok(kids) = entry(document, node, b"Kids").as_array() {
            pending.extend(kids.iter().map(|kid| (resolve(document, kid), depth + 1)));
        }
        if let Ok(numbers) = entry(document, node, b"Nums").as_array() {
            for pair in numbers.chunks_exact(2) {
                if let (Ok(start), Ok(label)) = (
                    resolve(document, &pair[0]).as_i64(),
                    resolve(document, &pair[1]).as_dict(),
                ) {
                    ranges.insert(start, label);
                }
            }
        }
    }
    let labels = (0..count as i64)
        .map(|index| {
            let Some((start, label)) = ranges.range(..=index).next_back() else {
                return Label::plain(index + 1);
            };
            let first = entry(document, label, b"St").as_i64().unwrap_or(1);
            Label {
                style: entry(document, label, b"S")
                    .as_name()
                    .ok()
                    .map(<[u8]>::to_vec),
                prefix: match entry(document, label, b"P") {
                    value @ Object::String(..) => Some(value.clone()),
                    _ => None,
                },
                number: first.saturating_add(index - start),
            }
        })
        .collect();
    Ok(Some(labels))
}

/// Replace the labels, one range for each run that counts on.
pub(crate) fn write(document: &mut Document, labels: &[Label]) -> Result<()> {
    let mut numbers = Vec::new();
    let mut previous: Option<&Label> = None;
    for (index, label) in labels.iter().enumerate() {
        let continues = previous.is_some_and(|old| {
            old.style == label.style
                && old.prefix == label.prefix
                && (label.style.is_none() || old.number.checked_add(1) == Some(label.number))
        });
        if !continues {
            let mut range = Dictionary::new();
            if let Some(style) = &label.style {
                range.set("S", Object::Name(style.clone()));
            }
            if let Some(prefix) = &label.prefix {
                range.set("P", prefix.clone());
            }
            if label.number != 1 && label.number > 0 {
                range.set("St", label.number);
            }
            numbers.extend([Object::Integer(index as i64), range.into()]);
        }
        previous = Some(label);
    }
    catalog_mut(document)?.set("PageLabels", dictionary! {"Nums" => numbers});
    Ok(())
}

/// Make room for one new page, which counts on like the pages around it.
pub(crate) fn open_gap(labels: &mut Vec<Label>, index: usize) {
    let new = match (labels.get(index), index.checked_sub(1)) {
        (Some(next), _) => next.clone(),
        (None, Some(last)) => {
            let mut new = labels[last].clone();
            new.number = new.number.saturating_add(1);
            new
        }
        (None, None) => Label::plain(1),
    };
    let mut expected = new.number;
    let (style, prefix) = (new.style.clone(), new.prefix.clone());
    for label in labels.iter_mut().skip(index) {
        if label.number != expected || label.style != style || label.prefix != prefix {
            break;
        }
        expected = expected.saturating_add(1);
        label.number = expected;
    }
    labels.insert(index.min(labels.len()), new);
}
