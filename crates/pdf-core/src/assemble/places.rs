//! Links, bookmarks and named places that lead to pages.

use super::{MAX_DEPTH, MAX_ENTRIES, annotations, catalog_mut, dictionary, entry, resolve};
use crate::{Error, Result};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{BTreeMap, BTreeSet};

/// Named places of a document with the explicit place behind each name.
pub(super) struct Places {
    names: BTreeMap<Vec<u8>, Object>,
}

impl Places {
    pub(super) fn read(document: &Document) -> Result<Self> {
        let mut names = BTreeMap::new();
        let catalog = document.catalog()?;
        if let Ok(old) = entry(document, catalog, b"Dests").as_dict() {
            for (name, place) in old {
                names.insert(name.clone(), explicit(document, place));
            }
        }
        if let Ok(tree) = entry(document, catalog, b"Names").as_dict()
            && let Ok(root) = tree.get(b"Dests")
        {
            for leaf in name_nodes(document, root)? {
                let pairs = entry(document, leaf, b"Names");
                for pair in pairs
                    .as_array()
                    .map_or(&[][..], Vec::as_slice)
                    .chunks_exact(2)
                {
                    if let Object::String(name, _) = resolve(document, &pair[0]) {
                        names.insert(name.clone(), explicit(document, &pair[1]));
                    }
                }
            }
        }
        if names.len() > MAX_ENTRIES {
            return Err(Error::Limit("too many named places"));
        }
        Ok(Self { names })
    }

    /// The explicit place behind a name.
    pub(super) fn named(&self, value: &Object) -> Option<&Object> {
        match value {
            Object::Name(name) | Object::String(name, _) => self.names.get(name),
            _ => None,
        }
    }

    fn page(&self, document: &Document, place: &Object) -> Option<ObjectId> {
        let place = resolve(document, place);
        let place = self.named(place).unwrap_or(place);
        let array = match place {
            Object::Array(array) => array,
            Object::Dictionary(owner) => entry(document, owner, b"D").as_array().ok()?,
            _ => return None,
        };
        array.first()?.as_reference().ok()
    }

    /// The page a link, bookmark or action leads to in this file.
    pub(super) fn target(&self, document: &Document, owner: &Dictionary) -> Option<ObjectId> {
        if let Ok(place) = owner.get(b"Dest") {
            return self.page(document, place);
        }
        let action = entry(document, owner, b"A").as_dict().ok()?;
        self.action(document, action)
    }

    fn action(&self, document: &Document, action: &Dictionary) -> Option<ObjectId> {
        (entry(document, action, b"S").as_name().ok()? == b"GoTo")
            .then(|| self.page(document, action.get(b"D").ok()?))
            .flatten()
    }

    /// Links to removed pages go; other annotations only lose such an action.
    pub(super) fn prune_links(
        &self,
        document: &mut Document,
        kept: &[ObjectId],
        removed: &BTreeSet<ObjectId>,
    ) -> Result<()> {
        for page in kept {
            let old = annotations(document, *page);
            let mut entries = Vec::with_capacity(old.len());
            for value in &old {
                let dead = resolve(document, value)
                    .as_dict()
                    .ok()
                    .and_then(|annotation| {
                        let target = self.target(document, annotation)?;
                        removed.contains(&target).then(|| {
                            entry(document, annotation, b"Subtype")
                                .as_name()
                                .is_ok_and(|name| name == b"Link")
                        })
                    });
                match dead {
                    Some(true) => continue,
                    Some(false) => {
                        if let Ok(id) = value.as_reference()
                            && let Ok(annotation) = document.get_dictionary_mut(id)
                        {
                            annotation.remove(b"A");
                        }
                    }
                    None => {}
                }
                entries.push(value.clone());
            }
            if entries.len() != old.len() {
                document.get_dictionary_mut(*page)?.set("Annots", entries);
            }
        }
        let open = document
            .catalog()?
            .get(b"OpenAction")
            .ok()
            .and_then(|value| match resolve(document, value) {
                Object::Dictionary(action) => self.action(document, action),
                place => self.page(document, place),
            });
        if open.is_some_and(|page| removed.contains(&page)) {
            catalog_mut(document)?.remove(b"OpenAction");
        }
        Ok(())
    }

    /// Bookmarks to removed pages go, unless others below them stay.
    pub(super) fn prune_outline(
        &self,
        document: &mut Document,
        removed: &BTreeSet<ObjectId>,
    ) -> Result<()> {
        let Some(root) = document
            .catalog()?
            .get(b"Outlines")
            .and_then(Object::as_reference)
            .ok()
            .filter(|id| dictionary(document, *id).is_some())
        else {
            catalog_mut(document)?.remove(b"Outlines");
            return Ok(());
        };
        let mut seen = BTreeSet::from([root]);
        let (left, _) = self.prune_items(document, root, removed, &mut seen, 0)?;
        if left == 0 {
            catalog_mut(document)?.remove(b"Outlines");
        }
        Ok(())
    }

    /// Returns the direct children left and the bookmarks shown when this one is open.
    fn prune_items(
        &self,
        document: &mut Document,
        parent: ObjectId,
        removed: &BTreeSet<ObjectId>,
        seen: &mut BTreeSet<ObjectId>,
        depth: usize,
    ) -> Result<(usize, i64)> {
        if depth > MAX_DEPTH {
            return Err(Error::Limit("bookmarks exceed 128 levels"));
        }
        let mut left = Vec::new();
        let mut shown = 0;
        for id in items(document, parent, seen)? {
            let (children, below) = self.prune_items(document, id, removed, seen, depth + 1)?;
            let item = document.get_dictionary(id)?;
            let dead = self
                .target(document, item)
                .is_some_and(|page| removed.contains(&page));
            if dead && children == 0 {
                continue;
            }
            let open = entry(document, item, b"Count").as_i64().unwrap_or(0) > 0;
            let item = document.get_dictionary_mut(id)?;
            if dead {
                item.remove(b"Dest");
                item.remove(b"A");
            }
            if children == 0 {
                item.remove(b"Count");
            } else {
                item.set("Count", if open { below } else { -below });
            }
            shown += 1 + if open { below } else { 0 };
            left.push(id);
        }
        chain(document, parent, &left)?;
        if depth == 0 {
            document.get_dictionary_mut(parent)?.set("Count", shown);
        }
        Ok((left.len(), shown))
    }

    /// Names for places on removed pages go.
    pub(super) fn prune_names(
        &self,
        document: &mut Document,
        removed: &BTreeSet<ObjectId>,
    ) -> Result<()> {
        let dead = self
            .names
            .iter()
            .filter(|(_, place)| {
                self.page(document, place)
                    .is_some_and(|page| removed.contains(&page))
            })
            .map(|(name, _)| name.clone())
            .collect::<BTreeSet<_>>();
        if dead.is_empty() {
            return Ok(());
        }
        let catalog = document.catalog()?.clone();
        if let Ok(old) = entry(document, &catalog, b"Dests").as_dict() {
            let mut old = old.clone();
            for name in &dead {
                old.remove(name);
            }
            catalog_mut(document)?.set("Dests", old);
        }
        let Ok(tree) = entry(document, &catalog, b"Names").as_dict().cloned() else {
            return Ok(());
        };
        if !tree.has(b"Dests") {
            return Ok(());
        }
        // A single sorted list is a valid tree and needs no limits.
        let mut pairs = BTreeMap::new();
        for leaf in tree
            .get(b"Dests")
            .map_err(Error::from)
            .and_then(|root| name_nodes(document, root))?
        {
            let list = entry(document, leaf, b"Names");
            for pair in list
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .chunks_exact(2)
            {
                if let Object::String(name, _) = resolve(document, &pair[0])
                    && !dead.contains(name)
                {
                    pairs.insert(name.clone(), (pair[0].clone(), pair[1].clone()));
                }
            }
        }
        let list = pairs
            .into_values()
            .flat_map(|(name, place)| [name, place])
            .collect::<Vec<_>>();
        let mut root = Dictionary::new();
        root.set("Names", list);
        let root = document.add_object(root);
        let mut tree = tree;
        tree.set("Dests", root);
        catalog_mut(document)?.set("Names", tree);
        Ok(())
    }
}

/// Take the array out of a `<< /D [...] >>` place.
fn explicit(document: &Document, place: &Object) -> Object {
    match resolve(document, place) {
        Object::Dictionary(owner) => entry(document, owner, b"D").clone(),
        place => place.clone(),
    }
}

/// Nodes of a name tree which may carry names.
fn name_nodes<'a>(document: &'a Document, root: &'a Object) -> Result<Vec<&'a Dictionary>> {
    let mut nodes = Vec::new();
    let mut pending = vec![(resolve(document, root), 0usize)];
    while let Some((node, depth)) = pending.pop() {
        if depth > MAX_DEPTH || nodes.len() > MAX_ENTRIES {
            return Err(Error::Limit("name tree is too large"));
        }
        let Ok(node) = node.as_dict() else { continue };
        if let Ok(kids) = entry(document, node, b"Kids").as_array() {
            pending.extend(
                kids.iter()
                    .rev()
                    .map(|kid| (resolve(document, kid), depth + 1)),
            );
        }
        nodes.push(node);
    }
    Ok(nodes)
}

/// The bookmarks directly below another one, in order.
pub(super) fn items(
    document: &Document,
    parent: ObjectId,
    seen: &mut BTreeSet<ObjectId>,
) -> Result<Vec<ObjectId>> {
    let mut found = Vec::new();
    let mut next = document
        .get_dictionary(parent)
        .ok()
        .and_then(|parent| parent.get(b"First").and_then(Object::as_reference).ok());
    while let Some(id) = next {
        let Ok(item) = document.get_dictionary(id) else {
            break;
        };
        if !seen.insert(id) {
            break;
        }
        if seen.len() > MAX_ENTRIES {
            return Err(Error::Limit("too many bookmarks"));
        }
        found.push(id);
        next = item.get(b"Next").and_then(Object::as_reference).ok();
    }
    Ok(found)
}

/// Link bookmarks with each other and their parent.
pub(super) fn chain(document: &mut Document, parent: ObjectId, items: &[ObjectId]) -> Result<()> {
    for (index, id) in items.iter().enumerate() {
        let item = document.get_dictionary_mut(*id)?;
        item.set("Parent", parent);
        match index.checked_sub(1).and_then(|index| items.get(index)) {
            Some(previous) => item.set("Prev", *previous),
            None => {
                item.remove(b"Prev");
            }
        }
        match items.get(index + 1) {
            Some(next) => item.set("Next", *next),
            None => {
                item.remove(b"Next");
            }
        }
    }
    let parent = document.get_dictionary_mut(parent)?;
    match (items.first(), items.last()) {
        (Some(first), Some(last)) => {
            parent.set("First", *first);
            parent.set("Last", *last);
        }
        _ => {
            parent.remove(b"First");
            parent.remove(b"Last");
        }
    }
    Ok(())
}

/// Bookmarks shown at the top level, counting open branches.
pub(super) fn shown(document: &Document, items: &[ObjectId]) -> i64 {
    items
        .iter()
        .filter_map(|id| document.get_dictionary(*id).ok())
        .map(|item| 1 + entry(document, item, b"Count").as_i64().unwrap_or(0).max(0))
        .sum()
}
