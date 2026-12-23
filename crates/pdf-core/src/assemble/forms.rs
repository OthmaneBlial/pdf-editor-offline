//! Form fields whose boxes leave with their pages.

use super::{MAX_DEPTH, MAX_ENTRIES, catalog_id, dictionary, entry, references};
use crate::{Error, Result};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::BTreeSet;

/// Remove boxes on removed pages, and fields left without any box.
pub(super) fn prune(document: &mut Document, gone: &BTreeSet<ObjectId>) -> Result<()> {
    let Ok(form) = entry(document, document.catalog()?, b"AcroForm").as_dict() else {
        return Ok(());
    };
    let mut form = form.clone();
    let mut dropped = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let fields = keep(
        document,
        references(document, &form, b"Fields"),
        gone,
        &mut dropped,
        &mut seen,
        0,
    )?;
    if dropped.is_empty() {
        return Ok(());
    }
    form.set("Fields", as_array(&fields));
    // The XML form describes the old pages.
    form.remove(b"XFA");
    if form.has(b"CO") {
        let order = references(document, &form, b"CO")
            .into_iter()
            .filter(|id| !dropped.contains(id))
            .collect::<Vec<_>>();
        form.set("CO", as_array(&order));
    }
    store(document, form)
}

pub(super) fn as_array(ids: &[ObjectId]) -> Object {
    Object::Array(ids.iter().copied().map(Object::Reference).collect())
}

/// Write the form dictionary back where it was.
pub(super) fn store(document: &mut Document, form: Dictionary) -> Result<()> {
    let old = document
        .catalog()?
        .get(b"AcroForm")
        .and_then(Object::as_reference)
        .ok();
    match old.filter(|id| dictionary(document, *id).is_some()) {
        Some(id) => *document.get_dictionary_mut(id)? = form,
        None => {
            let id = document.add_object(form);
            let catalog = catalog_id(document)?;
            document.get_dictionary_mut(catalog)?.set("AcroForm", id);
        }
    }
    Ok(())
}

fn keep(
    document: &mut Document,
    fields: Vec<ObjectId>,
    gone: &BTreeSet<ObjectId>,
    dropped: &mut BTreeSet<ObjectId>,
    seen: &mut BTreeSet<ObjectId>,
    depth: usize,
) -> Result<Vec<ObjectId>> {
    if depth > MAX_DEPTH {
        return Err(Error::Limit("form fields exceed 128 levels"));
    }
    let mut kept = Vec::new();
    for id in fields {
        if !seen.insert(id) {
            continue;
        }
        if seen.len() > MAX_ENTRIES {
            return Err(Error::Limit("too many form fields"));
        }
        let Some(field) = dictionary(document, id) else {
            continue;
        };
        let kids = references(document, field, b"Kids");
        if kids.is_empty() {
            if gone.contains(&id) {
                dropped.insert(id);
            } else {
                kept.push(id);
            }
            continue;
        }
        let left = keep(document, kids.clone(), gone, dropped, seen, depth + 1)?;
        if left.is_empty() {
            dropped.insert(id);
            continue;
        }
        if left != kids {
            document
                .get_dictionary_mut(id)?
                .set("Kids", as_array(&left));
        }
        kept.push(id);
    }
    Ok(kept)
}

/// The look of a form box as a plain stamp.
pub(crate) fn picture(document: &Document, widget: &Dictionary) -> Option<Dictionary> {
    let looks = entry(document, widget, b"AP").as_dict().ok()?;
    let mut normal = looks.get(b"N").ok()?;
    if let Ok(states) = entry(document, looks, b"N").as_dict() {
        let state = entry(document, widget, b"AS").as_name().ok()?;
        normal = states.get(state).ok()?;
    }
    normal.as_reference().ok()?;
    let mut look = Dictionary::new();
    look.set("N", normal.clone());
    let mut stamp = Dictionary::new();
    stamp.set("Type", "Annot");
    stamp.set("Subtype", "Stamp");
    stamp.set("AP", look);
    for key in [b"Rect".as_slice(), b"F", b"P", b"OC"] {
        if let Ok(value) = widget.get(key) {
            stamp.set(key, value.clone());
        }
    }
    Some(stamp)
}
