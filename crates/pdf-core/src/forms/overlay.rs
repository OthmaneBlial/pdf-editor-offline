//! New text over existing page artwork; never edits or removes existing text.
use super::{
    Budget, Watermark,
    appearance::{
        self, LineLayout, Style,
        fonts::FontPlan,
        multiline::{self, BoxLayout},
    },
};
use crate::{Error, PdfDocument, Result};
use lopdf::{
    Dictionary, Object, ObjectId, Stream,
    content::{Content, Operation},
    dictionary,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignment {
    Left,
    Center,
    Right,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextOverlay {
    /// One-based page; coordinates are unrotated PDF user-space coordinates.
    pub page: u32,
    pub rectangle: [f64; 4],
    pub value: String,
    pub size: f64,
    pub color: [f64; 3],
    pub alignment: TextAlignment,
}
fn real(n: f64) -> Object {
    Object::Real(n as f32)
}
fn op(name: &str, operands: Vec<Object>) -> Operation {
    Operation::new(name, operands)
}

pub(super) fn contents(
    document: &lopdf::Document,
    value: &Object,
    budget: &mut Budget,
    active: &mut BTreeSet<ObjectId>,
    ids: &mut Vec<ObjectId>,
    bytes: &mut Vec<u8>,
    depth: usize,
) -> Result<()> {
    if depth >= 128 {
        return Err(Error::Limit("overlay content nesting exceeds 128"));
    }
    budget.work(1)?;
    if let Object::Reference(id) = value {
        if !active.insert(*id) {
            return Err(Error::Invalid("cyclic page contents"));
        }
        let object = document.get_object(*id)?;
        if let Object::Stream(stream) = object {
            if ids.len() >= 10_000 {
                return Err(Error::Limit("overlay page content work budget"));
            }
            let remaining = crate::MAX_STREAM_BYTES.saturating_sub(bytes.len());
            let decoded = stream.decompressed_content_with_limit(remaining)?;
            if decoded.len().saturating_add(1) > remaining {
                return Err(Error::Limit("overlay page content exceeds 32 MiB"));
            }
            bytes.extend(decoded);
            bytes.push(b'\n');
            ids.push(*id);
        } else {
            contents(document, object, budget, active, ids, bytes, depth + 1)?;
        }
        active.remove(id);
    } else if let Object::Array(values) = value {
        for object in values {
            contents(document, object, budget, active, ids, bytes, depth + 1)?;
        }
    } else {
        return Err(Error::Refused("overlay requires indirect content streams"));
    }
    Ok(())
}
/// What it takes to paint after existing page content without inheriting its state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Source {
    pub operators: usize,
    /// Saved graphics states, marked sequences and text the page never closes.
    graphics: usize,
    marked: usize,
    text: bool,
}

impl Source {
    /// Close the page content and paint one resource. The page's structure tree does not
    /// know the addition, so it is marked as an artifact: the tagged content stays valid.
    pub fn paint(self, matrix: Option<[f64; 6]>, name: Vec<u8>) -> Result<Vec<u8>> {
        self.paint_each(vec![(matrix, name)])
    }

    /// The same for several resources, each with its place.
    pub fn paint_all(self, items: Vec<([f64; 6], Vec<u8>)>) -> Result<Vec<u8>> {
        self.paint_each(
            items
                .into_iter()
                .map(|(matrix, name)| (Some(matrix), name))
                .collect(),
        )
    }

    fn paint_each(self, items: Vec<(Option<[f64; 6]>, Vec<u8>)>) -> Result<Vec<u8>> {
        let mut operations = Vec::new();
        if self.text {
            operations.push(op("ET", vec![]));
        }
        operations.extend((0..self.marked).map(|_| op("EMC", vec![])));
        // A pending clipping path is consumed inside the state that owns it.
        operations.push(op("n", vec![]));
        operations.extend((0..=self.graphics).map(|_| op("Q", vec![])));
        operations.push(op("BMC", vec![Object::Name(b"Artifact".to_vec())]));
        for (matrix, name) in items {
            operations.push(op("q", vec![]));
            if let Some(matrix) = matrix {
                operations.push(op("cm", matrix.into_iter().map(real).collect()));
            }
            operations.push(op("Do", vec![Object::Name(name)]));
            operations.push(op("Q", vec![]));
        }
        operations.push(op("EMC", vec![]));
        Ok(Content { operations }.encode()?)
    }
}

pub(super) fn inspect(bytes: &[u8]) -> Result<Source> {
    let content = Content::decode_strict(bytes)?;
    if content.operations.len() > 500_000 {
        return Err(Error::Limit("overlay source exceeds 500000 operators"));
    }
    let count = content.operations.len();
    let mut graphics = 0usize;
    let mut marked = 0usize;
    let mut text = false;
    for operation in content.operations {
        match operation.operator.as_str() {
            "q" => {
                graphics += 1;
                // The new page wrapper consumes one of the text reader's 32
                // graphics-state levels; do not publish an unreadable candidate.
                if graphics > 31 {
                    return Err(Error::Limit("overlay source graphics nesting"));
                }
            }
            "Q" => {
                graphics = graphics.checked_sub(1).ok_or(Error::Refused(
                    "overlay cannot isolate unbalanced page graphics",
                ))?;
            }
            "BT" if !text => text = true,
            "ET" if text => text = false,
            "BT" | "ET" => {
                return Err(Error::Refused(
                    "overlay cannot isolate malformed text objects",
                ));
            }
            "BMC" | "BDC" => {
                marked += 1;
                if marked > 128 {
                    return Err(Error::Limit("overlay source marked nesting"));
                }
            }
            "EMC" => {
                // An end without a start has no effect.
                marked = marked.saturating_sub(1);
            }
            _ => {}
        }
    }
    Ok(Source {
        operators: count,
        graphics,
        marked,
        text,
    })
}

/// Paint one resource before the page content.
fn under(matrix: [f64; 6], name: Vec<u8>) -> Result<Vec<u8>> {
    let operations = vec![
        op("BMC", vec![Object::Name(b"Artifact".to_vec())]),
        op("q", vec![]),
        op("cm", matrix.into_iter().map(real).collect()),
        op("Do", vec![Object::Name(name)]),
        op("Q", vec![]),
        op("EMC", vec![]),
    ];
    Ok(Content { operations }.encode()?)
}

struct OverlayPlan {
    source: Source,
    page_id: ObjectId,
    ids: Vec<ObjectId>,
    resources: Dictionary,
    xobjects: Dictionary,
    name: Vec<u8>,
    encoded: Vec<u8>,
    width: f64,
    height: f64,
    matrix: [f64; 6],
}
impl PdfDocument {
    /// Add a top-aligned Unicode overlay using an explicitly chosen covering font.
    /// Exact line breaks are preserved; wrapping is bounded, overflow is refused.
    /// On a turned page the text is upright as the page is shown.
    pub fn add_text_overlay(&mut self, overlay: &TextOverlay, font_bytes: &[u8]) -> Result<()> {
        self.validate_selection(&[overlay.page])?;
        let page = &self.info()?.pages[overlay.page as usize - 1];
        let rotation = u16::try_from(page.rotation.rem_euclid(360)).unwrap_or(0);
        self.add_text_overlay_batch(&[(overlay.clone(), rotation)], font_bytes)
    }
    pub(super) fn add_text_overlay_batch(
        &mut self,
        overlays: &[(TextOverlay, u16)],
        font_bytes: &[u8],
    ) -> Result<()> {
        self.paint_overlays(overlays, font_bytes, None)
    }

    /// The same words on each page when there is a watermark, else each text in its box.
    pub(super) fn paint_overlays(
        &mut self,
        overlays: &[(TextOverlay, u16)],
        font_bytes: &[u8],
        watermark: Option<&Watermark>,
    ) -> Result<()> {
        let info = self.info()?;
        if self.encrypted_input || info.signature_fields != 0 {
            return Err(Error::Refused(
                "signed or decrypted documents are read-only",
            ));
        }
        if overlays.is_empty() || overlays.len() > crate::MAX_PAGES {
            return Err(Error::Limit("overlay batch page count is invalid"));
        }
        let extra = overlays
            .len()
            .checked_mul(3)
            .and_then(|n| n.checked_add(12))
            .ok_or(Error::Limit("overlay object budget"))?;
        if self.document.objects.len().saturating_add(extra) > crate::MAX_OBJECTS
            || self.document.max_id as usize + extra >= crate::MAX_OBJECTS
        {
            return Err(Error::Limit("overlay object allocation budget"));
        }
        let mut font = FontPlan::new(font_bytes)?;
        let mut budget = Budget::new();
        let mut plans = Vec::with_capacity(overlays.len());
        let mut seen = BTreeSet::new();
        let mut stream_bytes = 0usize;
        for (overlay, rotation) in overlays {
            if !seen.insert(overlay.page) {
                return Err(Error::Invalid("overlay batch contains duplicate pages"));
            }
            let plan = self.plan_text_overlay(
                overlay,
                *rotation,
                &info,
                &mut font,
                &mut budget,
                watermark,
            )?;
            stream_bytes = stream_bytes
                .checked_add(plan.encoded.len())
                .ok_or(Error::Limit("overlay batch stream budget"))?;
            if stream_bytes > crate::MAX_STREAM_BYTES {
                return Err(Error::Limit("overlay batch streams exceed 32 MiB"));
            }
            plans.push(plan);
        }
        let existing = font.existing_program(&self.document)?;
        let mut candidate = self.document.clone();
        crate::require_pdf_1_4(&mut candidate);
        let font_id = font.embed(&mut candidate, existing)?;
        for mut plan in plans {
            let mut resources = dictionary! {"Font" => dictionary! {"OverlayFont" => font_id}};
            if let Some(watermark) = watermark {
                let state = dictionary! {
                    "Type" => "ExtGState",
                    "ca" => real(watermark.opacity),
                    "CA" => real(watermark.opacity),
                };
                resources.set("ExtGState", dictionary! {"Paint" => state});
            }
            let form = candidate.add_object(Stream::new(dictionary!{"Type"=>"XObject","Subtype"=>"Form","FormType"=>1,"BBox"=>vec![real(0.0),real(0.0),real(plan.width),real(plan.height)],"Resources"=>resources}, plan.encoded));
            plan.xobjects.set(plan.name.clone(), form);
            plan.resources.set("XObject", plan.xobjects);
            let page_content = plan.ids.into_iter().map(Object::Reference);
            let mut contents = Vec::new();
            if watermark.is_some_and(|watermark| watermark.behind) {
                let paint = under(plan.matrix, plan.name)?;
                let first = candidate.add_object(Stream::new(Dictionary::new(), paint));
                contents.push(Object::Reference(first));
                contents.extend(page_content);
            } else {
                let prefix = candidate.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
                let suffix = candidate.add_object(Stream::new(
                    Dictionary::new(),
                    plan.source.paint(Some(plan.matrix), plan.name)?,
                ));
                contents.push(Object::Reference(prefix));
                contents.extend(page_content);
                contents.push(Object::Reference(suffix));
            }
            let page = candidate.get_object_mut(plan.page_id)?.as_dict_mut()?;
            page.set("Resources", plan.resources);
            page.set("Contents", contents);
        }
        let rebuilt = Self::from_document(candidate, false)?;
        if rebuilt.info()?.pages != info.pages {
            return Err(Error::Invalid("text overlay changed page geometry"));
        }
        rebuilt.verified_bytes()?;
        *self = rebuilt;
        Ok(())
    }
    fn plan_text_overlay(
        &self,
        overlay: &TextOverlay,
        rotation: u16,
        info: &crate::DocumentInfo,
        font: &mut FontPlan<'_>,
        budget: &mut Budget,
        watermark: Option<&Watermark>,
    ) -> Result<OverlayPlan> {
        if !matches!(rotation, 0 | 90 | 180 | 270) {
            return Err(Error::Invalid("overlay painting rotation is invalid"));
        }
        self.validate_selection(&[overlay.page])?;
        if overlay.value.is_empty() {
            return Err(Error::Invalid("text overlay value is empty"));
        }
        if overlay.value.len() > 64 * 1024 {
            return Err(Error::Limit("text overlay value exceeds 64 KiB"));
        }
        if !overlay.size.is_finite()
            || !(1.0..=1024.0).contains(&overlay.size)
            || overlay
                .color
                .iter()
                .any(|n| !n.is_finite() || !(0.0..=1.0).contains(n))
        {
            return Err(Error::Invalid("overlay size or RGB color is invalid"));
        }
        let [x0, y0, x1, y1] = overlay.rectangle;
        if overlay
            .rectangle
            .iter()
            .any(|n| !n.is_finite() || n.abs() > 1_000_000.0)
            || x0 >= x1
            || y0 >= y1
        {
            return Err(Error::Invalid("overlay rectangle is invalid"));
        }
        let page_id = self.pages[overlay.page as usize - 1];
        let page = &info.pages[overlay.page as usize - 1];
        for bounds in [page.media_box, page.crop_box] {
            if x0 < f64::from(bounds[0])
                || y0 < f64::from(bounds[1])
                || x1 > f64::from(bounds[2])
                || y1 > f64::from(bounds[3])
            {
                return Err(Error::Refused(
                    "overlay rectangle must be within the visible page",
                ));
            }
        }
        let mut source = Vec::new();
        let mut ids = Vec::new();
        if let Ok(value) = self
            .document
            .get_object(page_id)?
            .as_dict()?
            .get(b"Contents")
        {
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
        budget.appearance_bytes = budget
            .appearance_bytes
            .checked_add(source.len())
            .ok_or(Error::Limit("overlay batch source byte budget"))?;
        if budget.appearance_bytes > crate::MAX_STREAM_BYTES {
            return Err(Error::Limit("overlay batch decoded source exceeds 32 MiB"));
        }
        let original = inspect(&source)?;
        budget.work(original.operators)?;
        let resources = crate::structure::inherited_raw(&self.document, page_id, b"Resources")?
            .map(|v| {
                budget
                    .resolve(&self.document, v)
                    .and_then(|(_, v)| Ok(v.as_dict()?))
            })
            .transpose()?;
        if let Some(resources) = resources {
            for (key, value) in resources.iter() {
                budget.report(key.len())?;
                appearance::copied(value, 0, budget)?;
            }
        }
        let xobjects = resources
            .and_then(|r| r.get(b"XObject").ok())
            .map(|v| {
                budget
                    .resolve(&self.document, v)
                    .and_then(|(_, v)| Ok(v.as_dict()?))
            })
            .transpose()?;
        if let Some(values) = xobjects {
            for (key, value) in values.iter() {
                budget.report(key.len())?;
                appearance::copied(value, 0, budget)?;
            }
        }
        let mut name = b"NativeTextOverlay".to_vec();
        for index in 0..=500_000 {
            if !xobjects.is_some_and(|v| v.has(&name)) {
                break;
            }
            if index == 500_000 {
                return Err(Error::Limit("overlay resource name budget"));
            }
            name = format!("NativeTextOverlay{index}").into_bytes();
        }
        let (width, height) = if matches!(rotation, 90 | 270) {
            (y1 - y0, x1 - x0)
        } else {
            (x1 - x0, y1 - y0)
        };
        if width as f32 <= 0.0
            || height as f32 <= 0.0
            || x0 as f32 >= x1 as f32
            || y0 as f32 >= y1 as f32
        {
            return Err(Error::Refused(
                "overlay geometry collapses at PDF number precision",
            ));
        }
        let placement = watermark
            .map(|watermark| watermark.place(page, rotation, font))
            .transpose()?;
        let (width, height, size) = placement
            .as_ref()
            .map_or((width, height, overlay.size), |place| {
                (place.width, place.height, place.size)
            });
        let layout = multiline::layout_box(
            font,
            &overlay.value,
            &BoxLayout {
                width,
                height,
                padding: 0.0,
                size,
                alignment: match overlay.alignment {
                    TextAlignment::Left => 0,
                    TextAlignment::Center => 1,
                    TextAlignment::Right => 2,
                },
            },
            &mut 0,
        )?;
        let line = font.shape("")?;
        let style = Style {
            size,
            color: op("rg", overlay.color.into_iter().map(real).collect()),
        };
        let mut operations = Vec::new();
        if watermark.is_some() {
            operations.push(op("gs", vec![Object::Name(b"Paint".to_vec())]));
        }
        for (glyphs, logical) in &layout.runs {
            let logical_text = &overlay.value[logical.clone()];
            let painted_text =
                logical_text.trim_end_matches(['\r', '\n', '\u{85}', '\u{2028}', '\u{2029}']);
            operations.extend(appearance::text_operations(
                LineLayout {
                    line: &line,
                    value: painted_text,
                    style: &style,
                    q: 0,
                    rectangle: [0.0, 0.0, width, height],
                },
                b"OverlayFont",
                layout.size,
                &layout.glyphs[glyphs.clone()],
                0.0,
                height,
            )?);
            let separator = &logical_text[painted_text.len()..];
            if !separator.is_empty() {
                // Logical separators carry no painted glyph. Keep them exact in
                // a separate semantic span; including them in the painted row
                // lets some readers apply bidi across rows or duplicate breaks.
                operations.extend([
                    op("BDC",vec![Object::Name(b"Span".to_vec()),Object::Dictionary(dictionary!{"ActualText"=>appearance::fonts::unicode_string(separator)})]),
                    op("EMC",vec![]),
                ]);
            }
        }
        if original
            .operators
            .saturating_add(operations.len())
            .saturating_add(9)
            > 500_000
        {
            return Err(Error::Limit("text overlay exceeds 500000 operators"));
        }
        budget.work(operations.len())?;
        let encoded = Content { operations }.encode()?;
        if encoded.len() > crate::MAX_STREAM_BYTES {
            return Err(Error::Limit("text overlay stream exceeds 32 MiB"));
        }
        let turned = match rotation {
            0 => [1.0, 0.0, 0.0, 1.0, x0, y0],
            90 => [0.0, 1.0, -1.0, 0.0, x1, y0],
            180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
            _ => [0.0, -1.0, 1.0, 0.0, x0, y1],
        };
        let matrix = placement.map_or(turned, |place| place.matrix);
        Ok(OverlayPlan {
            source: original,
            page_id,
            ids,
            resources: resources.cloned().unwrap_or_default(),
            xobjects: xobjects.cloned().unwrap_or_default(),
            name,
            encoded,
            width,
            height,
            matrix,
        })
    }
}
