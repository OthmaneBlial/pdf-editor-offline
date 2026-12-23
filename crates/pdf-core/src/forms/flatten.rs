//! Turn form fields and marks into ordinary page content.
use super::{
    Budget, appearance,
    overlay::{contents, inspect},
};
use crate::{Error, MAX_OBJECTS, PdfDocument, Result, assemble, repair, structure};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// What becomes page content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flatten {
    /// Form fields with their answers.
    pub forms: bool,
    /// Highlights, drawings, stamps and other marks. Notes and links stay.
    pub marks: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlattenReport {
    pub fields: usize,
    pub marks: usize,
}

const MARKS: [&[u8]; 13] = [
    b"Highlight",
    b"Underline",
    b"StrikeOut",
    b"Squiggly",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Polygon",
    b"PolyLine",
    b"Stamp",
    b"Ink",
    b"Caret",
];
const HIDDEN: i64 = 1 << 1;
const NO_VIEW: i64 = 1 << 5;

struct Drawing {
    look: ObjectId,
    matrix: [f64; 6],
}

fn numbers<const N: usize>(document: &Document, value: &Object) -> Option<[f64; N]> {
    let values = assemble::resolve(document, value).as_array().ok()?;
    let values = values
        .iter()
        .map(|value| assemble::resolve(document, value).as_float().ok())
        .map(|value| value.map(f64::from).filter(|value| value.is_finite()))
        .collect::<Option<Vec<_>>>()?;
    values.try_into().ok()
}

fn ordered([a, b, c, d]: [f64; 4]) -> [f64; 4] {
    [a.min(c), b.min(d), a.max(c), b.max(d)]
}

/// The picture of an annotation and where it goes (ISO 32000-1, 12.5.5).
fn drawing(document: &Document, annotation: &Dictionary) -> Option<Drawing> {
    let stamp = assemble::picture(document, annotation)?;
    let looks = stamp.get(b"AP").ok()?.as_dict().ok()?;
    let look = looks.get(b"N").ok()?.as_reference().ok()?;
    let form = document.get_object(look).ok()?.as_stream().ok()?;
    let area = ordered(numbers(document, annotation.get(b"Rect").ok()?)?);
    let bounds = ordered(numbers(document, form.dict.get(b"BBox").ok()?)?);
    let [a, b, c, d, e, f] = form
        .dict
        .get(b"Matrix")
        .ok()
        .and_then(|matrix| numbers(document, matrix))
        .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let mut seen = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in [
        (bounds[0], bounds[1]),
        (bounds[2], bounds[1]),
        (bounds[2], bounds[3]),
        (bounds[0], bounds[3]),
    ] {
        let (x, y) = (a * x + c * y + e, b * x + d * y + f);
        seen = [
            seen[0].min(x),
            seen[1].min(y),
            seen[2].max(x),
            seen[3].max(y),
        ];
    }
    let scale = |from: f64, to: f64| if from.abs() > 1e-9 { to / from } else { 1.0 };
    let across = scale(seen[2] - seen[0], area[2] - area[0]);
    let up = scale(seen[3] - seen[1], area[3] - area[1]);
    let matrix = [
        across,
        0.0,
        0.0,
        up,
        area[0] - seen[0] * across,
        area[1] - seen[1] * up,
    ];
    matrix
        .iter()
        .all(|value| value.abs() < 1.0e7)
        .then_some(Drawing { look, matrix })
}

/// A value nobody could see on the page would be lost.
fn has_hidden_answer(document: &Document, widget: &Dictionary) -> bool {
    let mut field = Some(widget);
    let mut kind = None;
    let mut value = None;
    for _ in 0..128 {
        let Some(level) = field else { break };
        kind = kind.or_else(|| level.get(b"FT").ok());
        value = value.or_else(|| level.get(b"V").ok());
        field = level
            .get(b"Parent")
            .ok()
            .and_then(|parent| assemble::resolve(document, parent).as_dict().ok());
    }
    let written = matches!(
        kind.and_then(|kind| kind.as_name().ok()),
        Some(b"Tx" | b"Ch")
    );
    written
        && match value.map(|value| assemble::resolve(document, value)) {
            Some(Object::String(text, _)) => !text.is_empty(),
            Some(Object::Array(values)) => !values.is_empty(),
            Some(Object::Stream(_)) => true,
            _ => false,
        }
}

impl PdfDocument {
    /// Draw form fields or marks into their pages and remove them as separate objects.
    /// Pages look the same. An answer without a picture is refused, not lost.
    pub fn flatten(&mut self, what: Flatten) -> Result<FlattenReport> {
        self.ensure_editable()?;
        let mut candidate = self.clone();
        let mut budget = Budget::new();
        let mut report = FlattenReport::default();
        let mut removed = BTreeSet::new();
        for page_id in self.pages.clone() {
            let mut kept = Vec::new();
            let mut drawings = Vec::new();
            let entries = assemble::annotations(&self.document, page_id);
            for value in &entries {
                budget.work(1)?;
                let Ok(annotation) = assemble::resolve(&self.document, value).as_dict() else {
                    continue;
                };
                let kind = annotation.get(b"Subtype").and_then(Object::as_name).ok();
                let widget = kind == Some(b"Widget".as_slice());
                let mark = kind.is_some_and(|kind| MARKS.contains(&kind));
                if !(what.forms && widget || what.marks && mark) {
                    kept.push(value.clone());
                    continue;
                }
                let flags = annotation
                    .get(b"F")
                    .ok()
                    .and_then(|flags| assemble::resolve(&self.document, flags).as_i64().ok())
                    .unwrap_or(0);
                let shown = flags & (HIDDEN | NO_VIEW) == 0;
                match drawing(&self.document, annotation).filter(|_| shown) {
                    Some(drawing) => drawings.push(drawing),
                    None if widget && shown && has_hidden_answer(&self.document, annotation) => {
                        return Err(Error::Refused(
                            "a form answer has no picture yet; fill it in here first",
                        ));
                    }
                    None if mark && shown => {
                        kept.push(value.clone());
                        continue;
                    }
                    None => {}
                }
                if widget {
                    report.fields += 1;
                } else {
                    report.marks += 1;
                }
                if let Ok(id) = value.as_reference() {
                    removed.insert(id);
                }
            }
            if kept.len() == entries.len() {
                continue;
            }
            if !drawings.is_empty() {
                candidate.draw(page_id, drawings, &mut budget)?;
            }
            let page = candidate.document.get_dictionary_mut(page_id)?;
            if kept.is_empty() {
                page.remove(b"Annots");
            } else {
                page.set("Annots", kept);
            }
        }
        if what.forms {
            candidate.document.catalog_mut()?.remove(b"AcroForm");
        }
        if report == FlattenReport::default() {
            return Err(Error::Refused("there is nothing to flatten"));
        }
        candidate
            .document
            .objects
            .retain(|id, _| !removed.contains(id));
        candidate.drop_unused()?;
        repair::drop_missing(&mut candidate.document);
        let rebuilt = Self::from_document(candidate.document, false)?;
        if rebuilt.info()?.pages != self.info()?.pages {
            return Err(Error::Verification("flattening changed the pages"));
        }
        rebuilt.verified_bytes()?;
        *self = rebuilt;
        Ok(report)
    }

    /// Paint one form over a page in page points.
    pub(crate) fn draw_form(&mut self, page_id: ObjectId, look: ObjectId) -> Result<()> {
        let matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        self.draw(page_id, vec![Drawing { look, matrix }], &mut Budget::new())
    }

    /// Paint forms after the content of a page.
    fn draw(
        &mut self,
        page_id: ObjectId,
        drawings: Vec<Drawing>,
        budget: &mut Budget,
    ) -> Result<()> {
        let mut source = Vec::new();
        let mut ids = Vec::new();
        if let Ok(value) = self.document.get_dictionary(page_id)?.get(b"Contents") {
            contents(
                &self.document,
                value,
                budget,
                &mut BTreeSet::new(),
                &mut ids,
                &mut source,
                0,
            )?;
        }
        let source = inspect(&source)?;
        let mut resources = match structure::inherited(&self.document, page_id, b"Resources")? {
            Some(value) => {
                appearance::copied(value, 0, budget)?;
                value.as_dict()?.clone()
            }
            None => Dictionary::new(),
        };
        let mut pictures = match resources.get(b"XObject") {
            Ok(value) => {
                let value = budget.resolve(&self.document, value)?.1;
                appearance::copied(value, 0, budget)?;
                value.as_dict()?.clone()
            }
            Err(_) => Dictionary::new(),
        };
        let mut items = Vec::with_capacity(drawings.len());
        let mut number = 0usize;
        for drawing in drawings {
            let name = loop {
                number += 1;
                budget.work(1)?;
                let name = format!("Flat{number}").into_bytes();
                if !pictures.has(&name) {
                    break name;
                }
            };
            let look = self
                .document
                .get_object_mut(drawing.look)?
                .as_stream_mut()?;
            // Some writers leave these out of the picture of an annotation.
            look.dict.set("Type", "XObject");
            look.dict.set("Subtype", "Form");
            pictures.set(name.clone(), drawing.look);
            items.push((drawing.matrix, name));
        }
        resources.set("XObject", pictures);
        if self.document.objects.len() + 2 > MAX_OBJECTS {
            return Err(Error::Limit("too many objects to flatten"));
        }
        let first = self
            .document
            .add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
        let last = self
            .document
            .add_object(Stream::new(Dictionary::new(), source.paint_all(items)?));
        let mut all = vec![Object::Reference(first)];
        all.extend(ids.into_iter().map(Object::Reference));
        all.push(Object::Reference(last));
        let page = self.document.get_dictionary_mut(page_id)?;
        page.set("Resources", resources);
        page.set("Contents", all);
        Ok(())
    }
}
