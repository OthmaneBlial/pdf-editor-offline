#![allow(clippy::unwrap_used)]

use pdf_core::{Error, Markup, NoteKind, PdfDocument};

const LETTER: &[u8] = include_bytes!("../../../examples/sample_pdfs/letter.pdf");
const FORMS: &[u8] = include_bytes!("../../../tests/fixtures/pdfs/forms.pdf");

fn markup(kind: NoteKind) -> Markup {
    Markup {
        page: 1,
        kind,
        quads: vec![
            [[60.0, 700.0], [160.0, 700.0], [160.0, 712.0], [60.0, 712.0]],
            [[60.0, 686.0], [90.0, 686.0], [90.0, 698.0], [60.0, 698.0]],
        ],
        color: [1.0, 0.5, 0.0],
        contents: "Prüfen 中文".into(),
        author: "Sam".into(),
    }
}

#[test]
fn each_kind_is_saved_listed_changed_and_removed() {
    for bytes in [LETTER, FORMS] {
        let source = PdfDocument::from_bytes(bytes, None).unwrap();
        let saved = source.verified_bytes().unwrap();
        let source = PdfDocument::from_bytes(&saved, None).unwrap();
        let text = source.extract_text(&[1]).unwrap();
        for kind in [
            NoteKind::Highlight,
            NoteKind::Underline,
            NoteKind::StrikeOut,
        ] {
            let mut document = source.clone();
            let before = document.list_notes(&[1]).unwrap().len();
            let mark = document.add_markup(&markup(kind)).unwrap();
            assert_eq!(mark.rectangle, [59.0, 685.0, 161.0, 713.0]);
            let bytes = document.verified_bytes().unwrap();
            let mut document = PdfDocument::from_bytes(&bytes, None).unwrap();
            let notes = document.list_notes(&[1]).unwrap();
            assert_eq!(notes.len(), before + 1);
            assert_eq!(notes.last().unwrap(), &mark);
            assert_eq!(document.extract_text(&[1]).unwrap().trim(), text.trim());
            let changed = document
                .edit_note(1, mark.annotation_index, Some("Done"), None)
                .unwrap();
            assert_eq!((changed.kind, changed.contents.as_str()), (kind, "Done"));
            document.remove_note(1, mark.annotation_index).unwrap();
            assert_eq!(document.list_notes(&[1]).unwrap().len(), before);
        }
    }
}

#[test]
fn unusable_marks_change_nothing() {
    let mut document = PdfDocument::from_bytes(LETTER, None).unwrap();
    let before = document.verified_bytes().unwrap();
    let good = markup(NoteKind::Highlight);
    let mut bad = vec![
        Markup {
            kind: NoteKind::Text,
            ..good.clone()
        },
        Markup {
            quads: vec![],
            ..good.clone()
        },
        Markup {
            page: 2,
            ..good.clone()
        },
        Markup {
            page: 0,
            ..good.clone()
        },
        Markup {
            color: [0.0, 1.1, 0.0],
            ..good.clone()
        },
        Markup {
            color: [f32::NAN, 1.0, 0.0],
            ..good.clone()
        },
        Markup {
            author: "a\0".into(),
            ..good.clone()
        },
    ];
    for corner in [[f32::NAN, 0.0], [2.0e6, 0.0], [160.0, 700.0]] {
        let mut mark = good.clone();
        mark.quads[0][0] = corner;
        bad.push(mark);
    }
    for mark in bad {
        assert!(document.add_markup(&mark).is_err(), "{mark:?}");
    }
    let mut many = good.clone();
    many.quads = vec![good.quads[0]; pdf_core::MAX_MARKUP_QUADS + 1];
    assert!(matches!(document.add_markup(&many), Err(Error::Limit(_))));
    assert_eq!(document.verified_bytes().unwrap(), before);
}
