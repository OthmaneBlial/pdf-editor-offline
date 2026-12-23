//! The tag tree for screen readers, without the parts of removed pages.

use super::{MAX_DEPTH, MAX_ENTRIES, dictionary, entry, resolve};
use crate::{Error, Result};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::BTreeSet;

pub(super) fn prune(
    document: &mut Document,
    removed: &BTreeSet<ObjectId>,
    gone: &BTreeSet<ObjectId>,
) -> Result<()> {
    let Some(root) = document
        .catalog()?
        .get(b"StructTreeRoot")
        .and_then(Object::as_reference)
        .ok()
        .filter(|id| dictionary(document, *id).is_some())
    else {
        return Ok(());
    };
    let mut cleaner = Cleaner {
        removed,
        gone,
        seen: BTreeSet::from([root]),
    };
    cleaner.element(document, root, None, 0)?;
    Ok(())
}

struct Cleaner<'a> {
    removed: &'a BTreeSet<ObjectId>,
    gone: &'a BTreeSet<ObjectId>,
    seen: BTreeSet<ObjectId>,
}

impl Cleaner<'_> {
    /// Clean one element. Returns whether anything is left in it.
    fn element(
        &mut self,
        document: &mut Document,
        id: ObjectId,
        inherited: Option<ObjectId>,
        depth: usize,
    ) -> Result<bool> {
        if depth > MAX_DEPTH {
            return Err(Error::Limit("document tags exceed 128 levels"));
        }
        if self.seen.len() > MAX_ENTRIES * 2 {
            return Err(Error::Limit("too many document tags"));
        }
        let element = document.get_dictionary(id)?;
        let own = element.get(b"Pg").and_then(Object::as_reference).ok();
        let page = own.or(inherited);
        let Ok(kids) = element.get(b"K").cloned() else {
            return Ok(true);
        };
        let kids = match resolve(document, &kids) {
            Object::Array(kids) => kids.clone(),
            _ => vec![kids],
        };
        let before = kids.len();
        let mut left = Vec::with_capacity(before);
        for kid in kids {
            if self.keeps(document, &kid, page, depth)? {
                left.push(kid);
            }
        }
        let empty = left.is_empty() && before > 0;
        let element = document.get_dictionary_mut(id)?;
        if left.len() != before {
            element.set("K", left);
        }
        if own.is_some_and(|page| self.removed.contains(&page)) {
            element.remove(b"Pg");
        }
        Ok(!empty)
    }

    fn keeps(
        &mut self,
        document: &mut Document,
        kid: &Object,
        page: Option<ObjectId>,
        depth: usize,
    ) -> Result<bool> {
        let lost = |page: Option<ObjectId>| page.is_some_and(|page| self.removed.contains(&page));
        let owner: Option<&Dictionary> = match resolve(document, kid) {
            Object::Integer(_) => return Ok(!lost(page)),
            Object::Dictionary(owner) => Some(owner),
            _ => None,
        };
        let Some(owner) = owner else {
            return Ok(false);
        };
        let own = owner.get(b"Pg").and_then(Object::as_reference).ok();
        match entry(document, owner, b"Type").as_name().ok() {
            Some(b"MCR") => Ok(!lost(own.or(page))),
            Some(b"OBJR") => {
                let object = owner.get(b"Obj").and_then(Object::as_reference).ok();
                Ok(!lost(own.or(page)) && !object.is_some_and(|id| self.gone.contains(&id)))
            }
            _ => match kid.as_reference() {
                Ok(id) if self.seen.insert(id) => self.element(document, id, page, depth + 1),
                // A shared element was cleaned already; a direct one is rare and stays.
                _ => Ok(true),
            },
        }
    }
}
