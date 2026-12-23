//! Highlights, underlines and strikethroughs over existing page text.

use crate::notes::{MAX_ANNOTATIONS_PER_PAGE, annotation, annotation_entries, unicode_string};
use crate::{
    Error, MAX_NOTE_AUTHOR_BYTES, MAX_NOTE_CONTENT_BYTES, MAX_OBJECTS, Note, PdfDocument, Result,
};
use lopdf::{Object, Stream, dictionary};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

/// Text runs one markup may cover, usually one for each line.
pub const MAX_MARKUP_QUADS: usize = 5_000;

/// What a comment looks like on the page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    /// A sticky note.
    #[default]
    Text,
    Highlight,
    Underline,
    Squiggly,
    StrikeOut,
}

impl NoteKind {
    pub(crate) fn from_name(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"Text" => Self::Text,
            b"Highlight" => Self::Highlight,
            b"Underline" => Self::Underline,
            b"Squiggly" => Self::Squiggly,
            b"StrikeOut" => Self::StrikeOut,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Highlight => "Highlight",
            Self::Underline => "Underline",
            Self::Squiggly => "Squiggly",
            Self::StrikeOut => "StrikeOut",
        }
    }
}

/// A new markup. Corners run bottom-left, bottom-right, top-right, top-left along the
/// text direction, in unrotated PDF user-space points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Markup {
    pub page: u32,
    pub kind: NoteKind,
    pub quads: Vec<[[f32; 2]; 4]>,
    pub color: [f32; 3],
    #[serde(default)]
    pub contents: String,
    #[serde(default)]
    pub author: String,
}

impl PdfDocument {
    /// Mark text on one page. The page content itself stays unchanged.
    pub fn add_markup(&mut self, markup: &Markup) -> Result<Note> {
        self.ensure_editable()?;
        self.validate_selection(&[markup.page])?;
        let rectangle = validate(markup)?;
        let page_id = self.pages[markup.page as usize - 1];
        let entries = annotation_entries(&self.document, page_id)?;
        if entries.len() >= MAX_ANNOTATIONS_PER_PAGE {
            return Err(Error::Limit("more than 10000 annotations on a page"));
        }
        for entry in entries {
            annotation(&self.document, entry)?;
        }
        if self.document.objects.len().saturating_add(2) > MAX_OBJECTS
            || (self.document.max_id as usize).saturating_add(2) > MAX_OBJECTS
        {
            return Err(Error::Limit(
                "PDF object capacity exhausted while adding markup",
            ));
        }
        let mut entries = entries.to_vec();
        let numbers = |values: &[f32]| -> Object {
            Object::Array(values.iter().copied().map(Object::Real).collect())
        };
        // Multiply keeps the marked words readable below the color.
        let blend = if markup.kind == NoteKind::Highlight {
            "Multiply"
        } else {
            "Normal"
        };
        let mut candidate = self.clone();
        let mut appearance = Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form", "FormType" => 1,
                "BBox" => numbers(&rectangle),
                "Resources" => dictionary! {
                    "ExtGState" => dictionary! {
                        "GS" => dictionary! {"Type" => "ExtGState", "BM" => blend}
                    }
                },
            },
            paint(markup)?.into_bytes(),
        );
        // Small streams may stay as they are.
        let _ = appearance.compress();
        let appearance = candidate.document.add_object(appearance);
        // Readers expect top-left, top-right, bottom-left, bottom-right here.
        let corners = markup
            .quads
            .iter()
            .flat_map(|[bl, br, tr, tl]| [*tl, *tr, *bl, *br])
            .flatten()
            .collect::<Vec<_>>();
        let id = candidate.document.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => markup.kind.name(), "P" => page_id,
            "Rect" => numbers(&rectangle), "QuadPoints" => numbers(&corners),
            "Contents" => unicode_string(&markup.contents), "T" => unicode_string(&markup.author),
            "F" => 4, "C" => numbers(&markup.color),
            "AP" => dictionary! {"N" => appearance},
        });
        entries.push(id.into());
        let annotation_index = entries.len() as u32;
        candidate
            .document
            .get_dictionary_mut(page_id)?
            .set("Annots", entries);
        *self = candidate;
        Ok(Note {
            page: markup.page,
            annotation_index,
            object_id: Some(id),
            rectangle,
            contents: markup.contents.clone(),
            author: markup.author.clone(),
            flags: 4,
            kind: markup.kind,
            color: Some(markup.color),
        })
    }
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Check a markup and return the rectangle around it.
fn validate(markup: &Markup) -> Result<[f32; 4]> {
    if matches!(markup.kind, NoteKind::Text | NoteKind::Squiggly) {
        return Err(Error::Refused(
            "text can be highlighted, underlined or struck out",
        ));
    }
    if markup.quads.is_empty() {
        return Err(Error::Refused("select the text to mark"));
    }
    if markup.quads.len() > MAX_MARKUP_QUADS {
        return Err(Error::Limit("a markup covers more than 5000 text runs"));
    }
    if markup.contents.len() > MAX_NOTE_CONTENT_BYTES || markup.author.len() > MAX_NOTE_AUTHOR_BYTES
    {
        return Err(Error::Limit(
            "note contents exceed 64 KiB or author exceeds 1 KiB",
        ));
    }
    if markup.contents.contains('\0') || markup.author.contains('\0') {
        return Err(Error::Refused("note text must not contain NUL"));
    }
    if markup
        .color
        .iter()
        .any(|value| !(0.0..=1.0).contains(value))
    {
        return Err(Error::Invalid("color components must be from 0 to 1"));
    }
    let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for quad in &markup.quads {
        if quad
            .iter()
            .flatten()
            .any(|value| !value.is_finite() || value.abs() > 1.0e6)
            || distance(quad[0], quad[1]) < 0.01
            || distance(quad[0], quad[3]) < 0.01
        {
            return Err(Error::Invalid("markup corners must enclose an area"));
        }
        for [x, y] in quad {
            bounds[0] = bounds[0].min(*x);
            bounds[1] = bounds[1].min(*y);
            bounds[2] = bounds[2].max(*x);
            bounds[3] = bounds[3].max(*y);
        }
    }
    Ok([
        bounds[0] - 1.0,
        bounds[1] - 1.0,
        bounds[2] + 1.0,
        bounds[3] + 1.0,
    ])
}

/// Drawing operators for the look every reader shows.
fn paint(markup: &Markup) -> Result<String> {
    let mut output = String::from("/GS gs\n");
    let [r, g, b] = markup.color;
    let failed = |_| Error::Invalid("markup appearance cannot be written");
    writeln!(output, "{r:.3} {g:.3} {b:.3} rg {r:.3} {g:.3} {b:.3} RG").map_err(failed)?;
    for [bl, br, tr, tl] in &markup.quads {
        if markup.kind == NoteKind::Highlight {
            write!(output, "{:.2} {:.2} m ", bl[0], bl[1]).map_err(failed)?;
            for [x, y] in [br, tr, tl] {
                write!(output, "{x:.2} {y:.2} l ").map_err(failed)?;
            }
            output.push_str("h f\n");
            continue;
        }
        // Shares of the text height; the baseline lies at one fifth.
        let share = if markup.kind == NoteKind::Underline {
            0.1
        } else {
            0.43
        };
        let at = |low: &[f32; 2], high: &[f32; 2]| {
            [
                low[0] + (high[0] - low[0]) * share,
                low[1] + (high[1] - low[1]) * share,
            ]
        };
        let (start, end) = (at(bl, tl), at(br, tr));
        let width = (distance(*bl, *tl) * 0.06).clamp(0.4, 8.0);
        writeln!(
            output,
            "{width:.2} w {:.2} {:.2} m {:.2} {:.2} l S",
            start[0], start[1], end[0], end[1]
        )
        .map_err(failed)?;
    }
    Ok(output)
}
