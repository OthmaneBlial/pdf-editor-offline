//! Choose, repeat and join pages while everything that points at them stays right:
//! bookmarks, links, named places, forms, tags, layers and page labels.

mod forms;
pub(crate) use forms::picture;
mod guide;
pub use guide::{Bookmark, Guide, MAX_BOOKMARK_TITLE_BYTES, MAX_BOOKMARKS, PageLink, Remark};
mod join;
pub(crate) mod labels;
mod pictured;
pub use pictured::{PageFrame, PagePicture, PagePixels, PicturedReport};
mod places;
mod tags;

use crate::notes::unicode_string;
use crate::pages::duplication_footprint;
use crate::{Error, MAX_OBJECTS, MAX_PAGES, PdfDocument, Result};
use lopdf::{Dictionary, Document, Object, ObjectId};
use places::Places;
use std::collections::{BTreeMap, BTreeSet};

/// Depth accepted in bookmark, form, name and tag trees.
const MAX_DEPTH: usize = 128;
/// Entries read from one such tree.
const MAX_ENTRIES: usize = 500_000;

/// Follow a reference; a missing object counts as null, as the standard says.
pub(crate) fn resolve<'a>(document: &'a Document, value: &'a Object) -> &'a Object {
    static NULL: Object = Object::Null;
    match value {
        Object::Reference(_) => document
            .dereference(value)
            .map_or(&NULL, |(_, value)| value),
        value => value,
    }
}

fn entry<'a>(document: &'a Document, dictionary: &'a Dictionary, key: &[u8]) -> &'a Object {
    static NULL: Object = Object::Null;
    dictionary
        .get(key)
        .map_or(&NULL, |value| resolve(document, value))
}

/// The dictionary of an indirect object, when it is one.
fn dictionary(document: &Document, id: ObjectId) -> Option<&Dictionary> {
    resolve(document, document.objects.get(&id)?).as_dict().ok()
}

/// References in an array entry, which may itself be a reference.
fn references(document: &Document, owner: &Dictionary, key: &[u8]) -> Vec<ObjectId> {
    entry(document, owner, key)
        .as_array()
        .map(|values| {
            values
                .iter()
                .filter_map(|value| value.as_reference().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// The catalog dictionary and its object number.
fn catalog_id(document: &Document) -> Result<ObjectId> {
    Ok(document.trailer.get(b"Root")?.as_reference()?)
}

fn catalog_mut(document: &mut Document) -> Result<&mut Dictionary> {
    let id = catalog_id(document)?;
    Ok(document.get_dictionary_mut(id)?)
}

/// Visit every value inside an object, outermost first.
fn visit(object: &mut Object, change: &mut impl FnMut(&mut Object)) -> Result<()> {
    let mut pending = vec![(object, 0usize)];
    while let Some((object, depth)) = pending.pop() {
        if depth > MAX_DEPTH {
            return Err(Error::Limit("object nesting exceeds 128 levels"));
        }
        change(object);
        match object {
            Object::Array(values) => {
                pending.extend(values.iter_mut().map(|value| (value, depth + 1)));
            }
            Object::Dictionary(values) => {
                pending.extend(values.iter_mut().map(|(_, value)| (value, depth + 1)));
            }
            Object::Stream(stream) => {
                pending.extend(stream.dict.iter_mut().map(|(_, value)| (value, depth + 1)));
            }
            _ => {}
        }
    }
    Ok(())
}

impl PdfDocument {
    /// The chosen pages in the given order. A page may be named more than once; its later
    /// places get independent copies. Only objects the result still uses are kept.
    pub(crate) fn arrange(&self, order: &[u32]) -> Result<Self> {
        self.ensure_editable()?;
        self.validate_selection(order)?;
        if order.len() > MAX_PAGES {
            return Err(Error::Limit("more than 20000 pages"));
        }
        let mut result = self.clone();
        let kept = order
            .iter()
            .map(|page| self.pages[*page as usize - 1])
            .collect::<BTreeSet<_>>();
        let removed = self
            .pages
            .iter()
            .copied()
            .filter(|id| !kept.contains(id))
            .collect::<BTreeSet<_>>();
        let labels = labels::read(&result.document, self.page_count())?;
        if !removed.is_empty() {
            result.forget_pages(&removed)?;
        }
        let mut ids = Vec::with_capacity(order.len());
        let repeats = order.len() - kept.len();
        if repeats > 0 {
            if result.document.objects.len().saturating_add(repeats) > MAX_OBJECTS
                || (result.document.max_id as usize).saturating_add(repeats) >= MAX_OBJECTS
            {
                return Err(Error::Limit("page duplication exceeds PDF object limits"));
            }
            // Resolve inheritance and share resources once, before copying leaves.
            let current = result
                .pages
                .iter()
                .copied()
                .filter(|id| kept.contains(id))
                .collect();
            result.rebuild_pages(current)?;
        }
        let mut used = BTreeSet::new();
        let (mut bytes, mut values) = (0, 0);
        for page in order {
            let id = self.pages[*page as usize - 1];
            if used.insert(id) {
                ids.push(id);
            } else {
                duplication_footprint(
                    result.document.get_dictionary(id)?,
                    &mut bytes,
                    &mut values,
                    false,
                )?;
                ids.push(result.copy_page(id)?);
            }
        }
        result.rebuild_pages(ids)?;
        if let Some(labels) = labels {
            let chosen = order
                .iter()
                .map(|page| labels[*page as usize - 1].clone())
                .collect::<Vec<_>>();
            labels::write(&mut result.document, &chosen)?;
        }
        if !removed.is_empty() {
            result.drop_unused()?;
        }
        let result = Self::from_document(result.document, false)?;
        Ok(result)
    }

    /// Remove everything that leads to pages which are about to go.
    fn forget_pages(&mut self, removed: &BTreeSet<ObjectId>) -> Result<()> {
        let kept = self
            .pages
            .iter()
            .copied()
            .filter(|id| !removed.contains(id))
            .collect::<Vec<_>>();
        let gone = removed
            .iter()
            .flat_map(|id| annotations(&self.document, *id))
            .filter_map(|value| value.as_reference().ok())
            .collect::<BTreeSet<_>>();
        let places = Places::read(&self.document)?;
        places.prune_links(&mut self.document, &kept, removed)?;
        places.prune_outline(&mut self.document, removed)?;
        places.prune_names(&mut self.document, removed)?;
        forms::prune(&mut self.document, &gone)?;
        tags::prune(&mut self.document, removed, &gone)?;
        let catalog = catalog_mut(&mut self.document)?;
        // Article threads join pages in a chain, which a removed page breaks.
        if catalog.remove(b"Threads").is_some() {
            for id in &kept {
                self.document.get_dictionary_mut(*id)?.remove(b"B");
            }
        }
        // Whatever still names a removed page points at nothing now.
        for object in self.document.objects.values_mut() {
            let is_node = object.as_dict().is_ok_and(|dict| dict.has_type(b"Pages"));
            if is_node {
                continue;
            }
            visit(object, &mut |value| {
                if matches!(value, Object::Reference(id) if removed.contains(id)) {
                    *value = Object::Null;
                }
            })?;
        }
        Ok(())
    }

    /// Drop objects nothing refers to any more.
    pub(crate) fn drop_unused(&mut self) -> Result<()> {
        let reachable = crate::inspect::reachable_objects(&self.document)?;
        self.document.objects.retain(|id, _| reachable.contains(id));
        self.document.max_id = reachable.last().map_or(0, |id| id.0);
        Ok(())
    }

    /// An independent copy of a page with its own annotations. Form fields become plain
    /// pictures there, since a second field would share or clash with the first.
    fn copy_page(&mut self, id: ObjectId) -> Result<ObjectId> {
        let mut page = self.document.get_dictionary(id)?.clone();
        for key in [b"StructParents".as_slice(), b"B", b"AA"] {
            page.remove(key);
        }
        let copy = self.document.new_object_id();
        let entries = annotations(&self.document, id);
        if !entries.is_empty() {
            if self.document.objects.len().saturating_add(entries.len()) > MAX_OBJECTS {
                return Err(Error::Limit("copied annotations exceed PDF object limits"));
            }
            let mut map = BTreeMap::from([(id, copy)]);
            let mut copies = Vec::new();
            for value in &entries {
                let Ok(annotation) = resolve(&self.document, value).as_dict() else {
                    continue;
                };
                let mut annotation = annotation.clone();
                for key in [b"StructParent".as_slice(), b"NM"] {
                    annotation.remove(key);
                }
                if annotation.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Widget") {
                    match forms::picture(&self.document, &annotation) {
                        Some(stamp) => annotation = stamp,
                        None => continue,
                    }
                }
                let new = self.document.new_object_id();
                if let Ok(old) = value.as_reference() {
                    map.insert(old, new);
                }
                copies.push((new, annotation));
            }
            page.set(
                "Annots",
                copies
                    .iter()
                    .map(|(id, _)| Object::Reference(*id))
                    .collect::<Vec<_>>(),
            );
            for (new, annotation) in copies {
                let mut annotation = Object::Dictionary(annotation);
                visit(&mut annotation, &mut |value| {
                    if let Object::Reference(id) = value
                        && let Some(new) = map.get(id)
                    {
                        *id = *new;
                    }
                })?;
                self.document.objects.insert(new, annotation);
            }
        }
        self.document.objects.insert(copy, page.into());
        Ok(copy)
    }

    /// Put pages of another document before the page at `position`; one past the last
    /// page appends them.
    pub fn insert_pages(&mut self, other: &Self, pages: &[u32], position: u32) -> Result<()> {
        self.ensure_editable()?;
        other.ensure_editable()?;
        let count = self.page_count() as u32;
        if position == 0 || position > count + 1 {
            return Err(Error::Pages("insert position is outside the document"));
        }
        let joined = self.joined(&other.arrange(pages)?)?;
        let order = (1..position)
            .chain(count + 1..=joined.page_count() as u32)
            .chain(position..=count)
            .collect::<Vec<_>>();
        *self = if position == count + 1 {
            joined
        } else {
            joined.arrange(&order)?
        };
        Ok(())
    }
}

/// Annotation entries of a page; a damaged list counts as empty.
pub(crate) fn annotations(document: &Document, page: ObjectId) -> Vec<Object> {
    document
        .get_dictionary(page)
        .ok()
        .and_then(|page| entry(document, page, b"Annots").as_array().ok().cloned())
        .unwrap_or_default()
}
