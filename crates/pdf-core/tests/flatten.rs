#![allow(clippy::unwrap_used)]
use lopdf::{Document, Object};
use pdf_core::{Flatten, Markup, NoteKind, PdfDocument};

const FORMS: &[u8] = include_bytes!("../../../tests/fixtures/pdfs/forms.pdf");
const FORM: Flatten = Flatten {
    forms: true,
    marks: false,
};
const MARKS: Flatten = Flatten {
    forms: false,
    marks: true,
};

fn open(bytes: &[u8]) -> PdfDocument {
    PdfDocument::from_bytes(bytes, None).unwrap()
}

/// Share of the pixels that differ clearly.
fn difference(a: &[u8], b: &[u8], page: usize) -> f64 {
    let [a, b] = [a, b].map(|bytes| pdf_render::render_page(bytes, page, 1.0).unwrap());
    assert_eq!((a.width, a.height), (b.width, b.height));
    let different = a
        .rgba
        .iter()
        .zip(&b.rgba)
        .filter(|(a, b)| a.abs_diff(**b) > 40)
        .count();
    different as f64 / a.rgba.len() as f64
}

#[test]
fn answers_stay_visible_and_the_form_is_gone() {
    let mut document = open(FORMS);
    let count = document.list_form_fields().unwrap().len();
    let report = document.flatten(FORM).unwrap();
    assert!(report.fields >= count && report.marks == 0);
    let bytes = document.verified_bytes().unwrap();
    assert!(document.list_form_fields().unwrap().is_empty());
    assert!(difference(FORMS, &bytes, 0) < 0.0005);
    let raw = Document::load_mem(&bytes).unwrap();
    assert!(raw.catalog().unwrap().get(b"AcroForm").is_err());
    assert!(
        !raw.objects.values().any(|object| object
            .as_dict()
            .is_ok_and(|entry| entry.has(b"FT") || entry.has_type(b"Annot"))),
        "no field is left in the file"
    );
    assert!(
        document.flatten(FORM).is_err(),
        "nothing is left to flatten"
    );
}

#[test]
fn pages_with_a_flat_form_can_still_be_edited() {
    let mut document = open(FORMS);
    document.flatten(FORM).unwrap();
    document.page_text(1).unwrap();
    document.rotate(&[1], 90).unwrap();
    document.duplicate_pages(&[1]).unwrap();
    assert_eq!(document.page_count(), 2);
}

#[test]
fn a_mark_becomes_part_of_the_page_and_links_stay() {
    let source = include_bytes!("../../../tests/fixtures/pdfs/bookmarks.pdf");
    let mut document = open(source);
    document
        .add_markup(&Markup {
            page: 1,
            kind: NoteKind::Highlight,
            quads: vec![[[72.0, 720.0], [200.0, 720.0], [72.0, 700.0], [200.0, 700.0]]],
            color: [1.0, 0.9, 0.2],
            contents: String::new(),
            author: String::new(),
        })
        .unwrap();
    let marked = document.verified_bytes().unwrap();
    assert!(difference(source, &marked, 0) > 0.0005, "the mark shows");
    assert!(document.clone().flatten(FORM).is_err());
    assert_eq!(document.flatten(MARKS).unwrap().marks, 1);
    let flat = document.verified_bytes().unwrap();
    assert!(difference(&marked, &flat, 0) < 0.0005);
    assert!(document.list_notes(&[1]).unwrap().is_empty());
}

fn with_field(change: impl Fn(&mut lopdf::Dictionary)) -> Vec<u8> {
    let mut document = Document::load_mem(FORMS).unwrap();
    for object in document.objects.values_mut() {
        if let Ok(entry) = object.as_dict_mut()
            && entry.get(b"FT").and_then(Object::as_name).ok() == Some(b"Tx")
        {
            change(entry);
        }
    }
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn an_answer_without_a_picture_is_refused_and_a_hidden_field_disappears() {
    let mut document = open(&with_field(|field| {
        field.remove(b"AP");
    }));
    let before = document.verified_bytes().unwrap();
    assert!(document.flatten(FORM).is_err());
    assert_eq!(document.verified_bytes().unwrap(), before);

    let hidden = with_field(|field| field.set("F", 2));
    let mut document = open(&hidden);
    document.flatten(FORM).unwrap();
    let flat = document.verified_bytes().unwrap();
    assert!(difference(&hidden, &flat, 0) < 0.0005);
}

#[test]
fn a_look_with_another_size_is_scaled_into_the_field() {
    let source = with_field(|field| {
        field.set("Rect", vec![100.into(), 300.into(), 400.into(), 380.into()]);
    });
    let mut document = open(&source);
    document.flatten(FORM).unwrap();
    assert!(difference(&source, &document.verified_bytes().unwrap(), 0) < 0.001);
}
