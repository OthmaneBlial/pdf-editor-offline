//! Put all pages of another document behind the pages of this one.

use super::forms::{as_array, store};
use super::places::{Places, chain, items, shown};
use super::{
    Dictionary, Document, Error, MAX_OBJECTS, MAX_PAGES, Object, ObjectId, PdfDocument, Result,
    catalog_mut, dictionary, entry, labels, references, resolve, unicode_string, visit,
};
use std::collections::{BTreeMap, BTreeSet};

/// Bytes both documents may hold together.
const MAX_BYTES: usize = crate::MAX_INPUT_BYTES;

impl PdfDocument {
    /// Both documents in one, this one first. The properties of this one are kept.
    pub(crate) fn joined(&self, other: &Self) -> Result<Self> {
        self.ensure_editable()?;
        other.ensure_editable()?;
        if self.page_count() + other.page_count() > MAX_PAGES {
            return Err(Error::Limit("merged document exceeds 20000 pages"));
        }
        if self.document.objects.len() + other.document.objects.len() + 1 > MAX_OBJECTS
            || self.document.max_id as usize + other.document.objects.len() + 1 > MAX_OBJECTS
        {
            return Err(Error::Limit("merged document exceeds one million objects"));
        }
        let size = [&self.document, &other.document]
            .into_iter()
            .flat_map(|document| document.objects.values())
            .filter_map(|object| object.as_stream().ok())
            .map(|stream| stream.content.len())
            .try_fold(0usize, usize::checked_add);
        if size.is_none_or(|size| size > MAX_BYTES) {
            return Err(Error::Limit("merged document exceeds 128 MiB"));
        }
        let first = labels::read(&self.document, self.page_count())?;
        let second = labels::read(&other.document, other.page_count())?;
        let mut result = self.clone();
        // One flat page tree each, with every inherited value on its page.
        result.rebuild_pages(self.pages.clone())?;
        let mut source = other.clone();
        source.rebuild_pages(other.pages.clone())?;
        let source = import(&mut result.document, source)?;
        let mut pages = self.pages.clone();
        pages.extend(&source.pages);
        let root = result.document.catalog()?.get(b"Pages")?.as_reference()?;
        for id in &source.pages {
            result.document.get_dictionary_mut(*id)?.set("Parent", root);
        }
        result.rebuild_pages(pages)?;
        join_outlines(&mut result.document, source.outline)?;
        join_forms(&mut result.document, source.form)?;
        join_layers(&mut result.document, source.layers)?;
        if first.is_some() || second.is_some() {
            let plain = |count: usize| (1..=count as i64).map(labels::Label::plain).collect();
            let mut all: Vec<_> = first.unwrap_or_else(|| plain(self.page_count()));
            all.extend(second.unwrap_or_else(|| plain(other.page_count())));
            labels::write(&mut result.document, &all)?;
        }
        // The result is neither of the two files.
        result.document.trailer.remove(b"ID");
        raise_version(&mut result.document, &other.document)?;
        Self::from_document(result.document, false)
    }
}

struct Imported {
    pages: Vec<ObjectId>,
    outline: Option<ObjectId>,
    form: Option<Dictionary>,
    layers: Option<Dictionary>,
}

/// Copy what the pages, bookmarks, form and layers of a document use.
fn import(target: &mut Document, mut source: PdfDocument) -> Result<Imported> {
    let places = Places::read(&source.document)?;
    let catalog = source.document.catalog()?.clone();
    let tree = catalog.get(b"Pages")?.as_reference()?;
    for id in &source.pages {
        let page = source.document.get_dictionary_mut(*id)?;
        for key in [
            b"Parent".as_slice(),
            b"B",
            b"AA",
            b"PresSteps",
            b"TemplateInstantiated",
        ] {
            page.remove(key);
        }
    }
    let outline = catalog
        .get(b"Outlines")
        .and_then(Object::as_reference)
        .ok()
        .filter(|id| dictionary(&source.document, *id).is_some());
    let taken = |key: &[u8]| {
        entry(&source.document, &catalog, key)
            .as_dict()
            .ok()
            .cloned()
            .map(Object::Dictionary)
    };
    let mut form = taken(b"AcroForm");
    if let Some(Object::Dictionary(form)) = &mut form {
        form.remove(b"XFA");
    }
    let mut layers = taken(b"OCProperties");

    let mut map = BTreeMap::new();
    let mut pending = Vec::new();
    let mut next = target.max_id;
    let mut place = |id: ObjectId, pending: &mut Vec<ObjectId>| -> Result<ObjectId> {
        if let Some(new) = map.get(&id) {
            return Ok(*new);
        }
        next = next
            .checked_add(1)
            .filter(|next| *next as usize <= MAX_OBJECTS)
            .ok_or(Error::Limit("PDF object identifiers are exhausted"))?;
        map.insert(id, (next, 0));
        pending.push(id);
        Ok((next, 0))
    };
    let pages = source
        .pages
        .iter()
        .map(|id| place(*id, &mut pending))
        .collect::<Result<Vec<_>>>()?;
    let outline = outline.map(|id| place(id, &mut pending)).transpose()?;
    let objects = &source.document.objects;
    let mut failed = None;
    let mut rewrite = |object: &mut Object, pending: &mut Vec<ObjectId>| {
        visit(object, &mut |value| {
            match value {
                Object::Dictionary(owner) => name_free(&places, owner),
                Object::Stream(stream) => name_free(&places, &mut stream.dict),
                _ => {}
            }
            if let Object::Reference(id) = value {
                if *id == tree || !objects.contains_key(id) {
                    *value = Object::Null;
                    return;
                }
                match place(*id, pending) {
                    Ok(new) => *id = new,
                    Err(error) => failed = Some(error),
                }
            }
        })
    };
    for owner in [form.as_mut(), layers.as_mut()].into_iter().flatten() {
        rewrite(owner, &mut pending)?;
    }
    let mut copied = Vec::new();
    while let Some(id) = pending.pop() {
        let Some(object) = objects.get(&id) else {
            continue;
        };
        let mut object = object.clone();
        rewrite(&mut object, &mut pending)?;
        copied.push((id, object));
    }
    if let Some(error) = failed {
        return Err(error);
    }
    for (id, object) in copied {
        target.objects.insert(map[&id], object);
    }
    target.max_id = next;
    let owned = |value: Option<Object>| match value {
        Some(Object::Dictionary(value)) => Some(value),
        _ => None,
    };
    Ok(Imported {
        pages,
        outline,
        form: owned(form),
        layers: owned(layers),
    })
}

/// Names and tag numbers mean something else in the joined document.
fn name_free(places: &Places, owner: &mut Dictionary) {
    owner.remove(b"StructParent");
    owner.remove(b"StructParents");
    if let Some(place) = owner
        .get(b"Dest")
        .ok()
        .and_then(|value| places.named(value))
    {
        let place = place.clone();
        owner.set("Dest", place);
    }
    if owner.get(b"S").and_then(Object::as_name).ok() == Some(b"GoTo")
        && let Some(place) = owner.get(b"D").ok().and_then(|value| places.named(value))
    {
        let place = place.clone();
        owner.set("D", place);
    }
}

fn join_outlines(document: &mut Document, incoming: Option<ObjectId>) -> Result<()> {
    let Some(incoming) = incoming else {
        return Ok(());
    };
    let root = document
        .catalog()?
        .get(b"Outlines")
        .and_then(Object::as_reference)
        .ok()
        .filter(|id| dictionary(document, *id).is_some());
    let Some(root) = root else {
        catalog_mut(document)?.set("Outlines", incoming);
        return Ok(());
    };
    let mut seen = BTreeSet::from([root, incoming]);
    let mut all = items(document, root, &mut seen)?;
    all.extend(items(document, incoming, &mut seen)?);
    chain(document, root, &all)?;
    let count = shown(document, &all);
    document.get_dictionary_mut(root)?.set("Count", count);
    document.objects.remove(&incoming);
    Ok(())
}

fn field_name(document: &Document, id: ObjectId) -> Option<String> {
    let name = entry(document, dictionary(document, id)?, b"T");
    crate::strings::decode(name).ok()
}

fn join_forms(document: &mut Document, incoming: Option<Dictionary>) -> Result<()> {
    let Some(incoming) = incoming else {
        return Ok(());
    };
    let added = references(document, &incoming, b"Fields");
    if added.is_empty() {
        return Ok(());
    }
    let Ok(form) = entry(document, document.catalog()?, b"AcroForm").as_dict() else {
        return store(document, incoming);
    };
    let mut form = form.clone();
    let mut fields = references(document, &form, b"Fields");
    let mut names = fields
        .iter()
        .filter_map(|id| field_name(document, *id))
        .collect::<BTreeSet<_>>();
    for id in &added {
        // Two fields of one name would share their value.
        if let Some(name) = field_name(document, *id) {
            let mut free = name.clone();
            let mut number = 2;
            while names.contains(&free) {
                free = format!("{name}_{number}");
                number += 1;
            }
            if free != name {
                document
                    .get_dictionary_mut(*id)?
                    .set("T", unicode_string(&free));
            }
            names.insert(free);
        }
        for key in [b"DA".as_slice(), b"Q"] {
            if let Ok(value) = incoming.get(key)
                && let Ok(field) = document.get_dictionary_mut(*id)
                && !field.has(key)
            {
                field.set(key, value.clone());
            }
        }
    }
    fields.extend(&added);
    form.set("Fields", as_array(&fields));
    let order = references(document, &incoming, b"CO");
    if !order.is_empty() {
        let mut all = references(document, &form, b"CO");
        all.extend(order);
        form.set("CO", as_array(&all));
    }
    if entry(document, &incoming, b"NeedAppearances")
        .as_bool()
        .unwrap_or(false)
    {
        form.set("NeedAppearances", true);
    }
    // Fonts the new fields name in their default look.
    if let Ok(more) = entry(document, &incoming, b"DR").as_dict() {
        let mut resources = entry(document, &form, b"DR")
            .as_dict()
            .cloned()
            .unwrap_or_default();
        for (kind, values) in more {
            let Ok(values) = resolve(document, values).as_dict() else {
                continue;
            };
            let mut old = entry(document, &resources, kind)
                .as_dict()
                .cloned()
                .unwrap_or_default();
            for (name, value) in values {
                if !old.has(name) {
                    old.set(name.clone(), value.clone());
                }
            }
            resources.set(kind.clone(), old);
        }
        form.set("DR", resources);
    }
    store(document, form)
}

fn join_layers(document: &mut Document, incoming: Option<Dictionary>) -> Result<()> {
    let Some(incoming) = incoming else {
        return Ok(());
    };
    let Ok(old) = entry(document, document.catalog()?, b"OCProperties").as_dict() else {
        catalog_mut(document)?.set("OCProperties", incoming);
        return Ok(());
    };
    let mut layers = old.clone();
    let list = |owner: &Dictionary, key: &[u8]| {
        entry(document, owner, key)
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    let settings = |owner: &Dictionary| {
        entry(document, owner, b"D")
            .as_dict()
            .cloned()
            .unwrap_or_default()
    };
    let added = list(&incoming, b"OCGs");
    let mut groups = list(&layers, b"OCGs");
    groups.extend(added.iter().cloned());
    let (mut state, more) = (settings(&layers), settings(&incoming));
    let all_off = |state: &Dictionary| {
        entry(document, state, b"BaseState")
            .as_name()
            .is_ok_and(|name| name == b"OFF")
    };
    // Each new layer keeps its visibility, whatever the default here is.
    let (on, off) = (list(&more, b"ON"), list(&more, b"OFF"));
    let (mut shown, mut hidden) = (list(&state, b"ON"), list(&state, b"OFF"));
    for group in added {
        let visible = if all_off(&more) {
            on.contains(&group)
        } else {
            !off.contains(&group)
        };
        if visible {
            shown.push(group);
        } else {
            hidden.push(group);
        }
    }
    for key in [b"Order".as_slice(), b"RBGroups", b"Locked", b"AS"] {
        let extra = list(&more, key);
        if !extra.is_empty() {
            let mut values = list(&state, key);
            values.extend(extra);
            state.set(key, values);
        }
    }
    state.set("ON", shown);
    state.set("OFF", hidden);
    layers.set("OCGs", groups);
    layers.set("D", state);
    catalog_mut(document)?.set("OCProperties", layers);
    Ok(())
}

/// The higher PDF version of both documents.
fn raise_version(target: &mut Document, other: &Document) -> Result<()> {
    let version = |document: &Document| -> Result<Vec<u8>> {
        let named = entry(document, document.catalog()?, b"Version");
        let header = document.version.as_bytes().to_vec();
        Ok(named.as_name().map_or(header.clone(), |name| {
            if name > header.as_slice() {
                name.to_vec()
            } else {
                header
            }
        }))
    };
    let highest = version(target)?.max(version(other)?);
    if catalog_mut(target)?.has(b"Version") {
        catalog_mut(target)?.set("Version", Object::Name(highest.clone()));
    }
    if let Ok(highest) = String::from_utf8(highest) {
        target.version = highest;
    }
    Ok(())
}
