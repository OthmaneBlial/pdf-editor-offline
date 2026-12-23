//! What leads a reader through a document: bookmarks, links and comments.

use super::places::{Places, chain, items};
use super::{MAX_DEPTH, annotations, catalog_mut, dictionary, entry, resolve};
use crate::{Error, MAX_OBJECTS, NoteKind, PdfDocument, Result, strings};
use lopdf::{Dictionary, Document, Object, ObjectId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BOOKMARKS: usize = 10_000;
pub const MAX_BOOKMARK_TITLE_BYTES: usize = 1000;
const MAX_LINKS: usize = 20_000;
const MAX_REMARKS: usize = 5_000;
/// Longest comment kept in the overview; the note itself is not changed.
const MAX_REMARK_CHARS: usize = 400;
/// All texts together.
const MAX_BYTES: usize = 3 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bookmark {
    pub title: String,
    /// How many bookmarks it is under; 0 at the top.
    pub level: u32,
    /// One-based page it leads to, when that is a page of this document.
    pub page: Option<u32>,
    /// Web address it leads to instead.
    #[serde(default)]
    pub address: Option<String>,
    /// Its place in the document it was read from, which keeps its exact target and
    /// style when bookmarks are written again.
    #[serde(default)]
    pub source: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageLink {
    pub page: u32,
    pub rectangle: [f32; 4],
    pub target: Option<u32>,
    pub address: Option<String>,
}

/// A note or mark, for a list of all comments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remark {
    pub page: u32,
    pub kind: NoteKind,
    pub author: String,
    pub contents: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Guide {
    pub bookmarks: Vec<Bookmark>,
    pub links: Vec<PageLink>,
    pub remarks: Vec<Remark>,
    /// Entries beyond the limits, or damaged.
    pub left_out: usize,
}

struct Budget(usize);

impl Budget {
    fn text(&mut self, document: &Document, owner: &Dictionary, key: &[u8]) -> Option<String> {
        let text = strings::decode(entry(document, owner, key)).ok()?;
        let text = text.replace('\0', "");
        self.0 = self.0.checked_sub(text.len())?;
        Some(text)
    }
}

/// The web address of a link or bookmark.
fn address(document: &Document, owner: &Dictionary, budget: &mut Budget) -> Option<String> {
    let action = entry(document, owner, b"A").as_dict().ok()?;
    if entry(document, action, b"S").as_name().ok()? != b"URI" {
        return None;
    }
    let Object::String(bytes, _) = entry(document, action, b"URI") else {
        return None;
    };
    let address = String::from_utf8_lossy(bytes).trim().to_owned();
    if address.is_empty() || address.len() > 4096 || address.chars().any(char::is_control) {
        return None;
    }
    budget.0 = budget.0.checked_sub(address.len())?;
    Some(address)
}

/// Object, level and whether the bookmarks below are shown, in reading order.
fn outline(document: &Document) -> Result<Vec<(ObjectId, u32)>> {
    let Some(root) = document
        .catalog()?
        .get(b"Outlines")
        .and_then(Object::as_reference)
        .ok()
        .filter(|id| dictionary(document, *id).is_some())
    else {
        return Ok(Vec::new());
    };
    let mut seen = BTreeSet::from([root]);
    let mut found = Vec::new();
    let mut pending = items(document, root, &mut seen)?
        .into_iter()
        .rev()
        .map(|id| (id, 0))
        .collect::<Vec<_>>();
    while let Some((id, level)) = pending.pop() {
        found.push((id, level));
        if level as usize >= MAX_DEPTH {
            return Err(Error::Limit("bookmarks exceed 128 levels"));
        }
        pending.extend(
            items(document, id, &mut seen)?
                .into_iter()
                .rev()
                .map(|id| (id, level + 1)),
        );
    }
    Ok(found)
}

impl PdfDocument {
    /// Bookmarks, links and comments of the whole document. Damaged entries are left out.
    pub fn guide(&self) -> Result<Guide> {
        let document = &self.document;
        let places = Places::read(document)?;
        let numbers = (1u32..)
            .zip(&self.pages)
            .map(|(number, id)| (*id, number))
            .collect::<BTreeMap<_, _>>();
        let mut budget = Budget(MAX_BYTES);
        let mut guide = Guide::default();
        for (source, (id, level)) in outline(document)?.into_iter().enumerate() {
            let item = document.get_dictionary(id)?;
            // Every bookmark stays in the list, so writing it again loses none.
            let title = match strings::decode(entry(document, item, b"Title")) {
                Ok(title) if !title.trim().is_empty() => budget.text(document, item, b"Title"),
                _ => Some("Untitled".to_owned()),
            };
            let (Some(title), true) = (title, guide.bookmarks.len() < MAX_BOOKMARKS) else {
                guide.left_out += 1;
                continue;
            };
            // A bookmark whose parent was left out moves up.
            let level = guide
                .bookmarks
                .last()
                .map_or(0, |last| level.min(last.level + 1));
            guide.bookmarks.push(Bookmark {
                title,
                level,
                page: places
                    .target(document, item)
                    .and_then(|page| numbers.get(&page).copied()),
                address: address(document, item, &mut budget),
                source: Some(source as u32),
            });
        }
        for (page, id) in (1u32..).zip(&self.pages) {
            for value in annotations(document, *id) {
                let Ok(annotation) = resolve(document, &value).as_dict() else {
                    continue;
                };
                let Ok(kind) = entry(document, annotation, b"Subtype").as_name() else {
                    continue;
                };
                if kind == b"Link" {
                    let Some(rectangle) = rectangle(document, annotation) else {
                        continue;
                    };
                    let target = places
                        .target(document, annotation)
                        .and_then(|page| numbers.get(&page).copied());
                    let address = address(document, annotation, &mut budget);
                    if target.is_none() && address.is_none() {
                        continue;
                    }
                    if guide.links.len() == MAX_LINKS {
                        guide.left_out += 1;
                        continue;
                    }
                    guide.links.push(PageLink {
                        page,
                        rectangle,
                        target,
                        address,
                    });
                } else if let Some(kind) = NoteKind::from_name(kind) {
                    if guide.remarks.len() == MAX_REMARKS {
                        guide.left_out += 1;
                        continue;
                    }
                    let mut text = |key: &[u8]| {
                        let text = budget.text(document, annotation, key).unwrap_or_default();
                        text.chars().take(MAX_REMARK_CHARS).collect::<String>()
                    };
                    guide.remarks.push(Remark {
                        page,
                        kind,
                        author: text(b"T"),
                        contents: text(b"Contents"),
                    });
                }
            }
        }
        Ok(guide)
    }

    /// Replace all bookmarks. Those that name their source keep its exact target and
    /// style, unless they lead to another page now.
    pub fn set_bookmarks(&mut self, bookmarks: &[Bookmark]) -> Result<()> {
        self.ensure_editable()?;
        if bookmarks.len() > MAX_BOOKMARKS {
            return Err(Error::Limit("more than 10000 bookmarks"));
        }
        let mut allowed = 0;
        for bookmark in bookmarks {
            if bookmark.title.trim().is_empty() {
                return Err(Error::Invalid("a bookmark needs a name"));
            }
            if bookmark.title.len() > MAX_BOOKMARK_TITLE_BYTES && bookmark.source.is_none() {
                return Err(Error::Limit("a bookmark name exceeds 1000 bytes"));
            }
            if bookmark.level > allowed || bookmark.level as usize >= MAX_DEPTH {
                return Err(Error::Invalid("a bookmark is too far below the one before"));
            }
            if bookmark
                .page
                .is_some_and(|page| page == 0 || page as usize > self.pages.len())
            {
                return Err(Error::Invalid("a bookmark leads outside the document"));
            }
            allowed = bookmark.level + 1;
        }
        let old = outline(&self.document)?;
        if self.guide()?.bookmarks.len() != old.len() {
            return Err(Error::Limit("more than 10000 bookmarks"));
        }
        if self.document.objects.len() + bookmarks.len() + 1 > MAX_OBJECTS {
            return Err(Error::Limit("too many objects for the bookmarks"));
        }
        let places = Places::read(&self.document)?;
        let mut candidate = self.clone();
        let mut ids = Vec::with_capacity(bookmarks.len());
        let mut open = Vec::with_capacity(bookmarks.len());
        for bookmark in bookmarks {
            let mut item = match bookmark.source {
                Some(source) => {
                    let (id, _) = old
                        .get(source as usize)
                        .ok_or(Error::Invalid("a bookmark is no longer in the document"))?;
                    self.document.get_dictionary(*id)?.clone()
                }
                None => Dictionary::new(),
            };
            open.push(entry(&self.document, &item, b"Count").as_i64().unwrap_or(1) > 0);
            for key in [b"First".as_slice(), b"Last", b"Prev", b"Next", b"Count"] {
                item.remove(key);
            }
            // An unchanged name keeps its bytes.
            if strings::decode(entry(&self.document, &item, b"Title"))
                .ok()
                .as_ref()
                != Some(&bookmark.title)
            {
                item.set("Title", crate::notes::unicode_string(&bookmark.title));
            }
            if let Some(page) = bookmark.page {
                let id = self.pages[page as usize - 1];
                if places.target(&self.document, &item) != Some(id) {
                    item.remove(b"A");
                    item.remove(b"SE");
                    let top = crate::structure::crop_box(&self.document, id)?[3];
                    item.set(
                        "Dest",
                        vec![
                            Object::Reference(id),
                            "XYZ".into(),
                            Object::Null,
                            top.into(),
                            Object::Null,
                        ],
                    );
                }
            }
            ids.push(candidate.document.add_object(item));
        }
        let catalog = catalog_mut(&mut candidate.document)?;
        catalog.remove(b"Outlines");
        if !ids.is_empty() {
            let mut root = Dictionary::new();
            root.set("Type", "Outlines");
            let root = candidate.document.add_object(root);
            catalog_mut(&mut candidate.document)?.set("Outlines", root);
            candidate.link(root, bookmarks, &ids, &open)?;
        }
        candidate.drop_unused()?;
        let rebuilt = Self::from_document(candidate.document, false)?;
        let written = rebuilt.guide()?.bookmarks;
        let same = written.len() == bookmarks.len()
            && written.iter().zip(bookmarks).all(|(new, asked)| {
                (new.title == asked.title.replace('\0', ""))
                    && new.level == asked.level
                    && (asked.page.is_none() || new.page == asked.page)
            });
        if !same {
            return Err(Error::Verification(
                "the bookmarks were not written as asked",
            ));
        }
        rebuilt.verified_bytes()?;
        *self = rebuilt;
        Ok(())
    }

    /// Connect new bookmark objects from the flat list.
    fn link(
        &mut self,
        root: ObjectId,
        bookmarks: &[Bookmark],
        ids: &[ObjectId],
        open: &[bool],
    ) -> Result<()> {
        // Direct children per bookmark; the last place is for the root.
        let mut children = vec![Vec::new(); ids.len() + 1];
        let mut path: Vec<usize> = Vec::new();
        for (index, bookmark) in bookmarks.iter().enumerate() {
            path.truncate(bookmark.level as usize);
            children[path.last().copied().unwrap_or(ids.len())].push(index);
            path.push(index);
        }
        // Shown bookmarks below each one, from the last to the first.
        let mut below = vec![0i64; ids.len() + 1];
        for index in (0..=ids.len()).rev() {
            let index = if index == 0 { ids.len() } else { index - 1 };
            below[index] = children[index]
                .iter()
                .map(|child| 1 + if open[*child] { below[*child] } else { 0 })
                .sum();
        }
        for (index, list) in children.iter().enumerate() {
            let parent = ids.get(index).copied().unwrap_or(root);
            let list = list.iter().map(|child| ids[*child]).collect::<Vec<_>>();
            chain(&mut self.document, parent, &list)?;
            if !list.is_empty() {
                let shown = index == ids.len() || open[index];
                self.document
                    .get_dictionary_mut(parent)?
                    .set("Count", if shown { below[index] } else { -below[index] });
            }
        }
        Ok(())
    }
}

fn rectangle(document: &Document, annotation: &Dictionary) -> Option<[f32; 4]> {
    let values = entry(document, annotation, b"Rect").as_array().ok()?;
    let values = values
        .iter()
        .map(|value| resolve(document, value).as_float().ok())
        .collect::<Option<Vec<f32>>>()?;
    let [a, b, c, d] = <[f32; 4]>::try_from(values).ok()?;
    [a, b, c, d]
        .iter()
        .all(|value| value.is_finite() && value.abs() < 1.0e6)
        .then(|| [a.min(c), b.min(d), a.max(c), b.max(d)])
}
