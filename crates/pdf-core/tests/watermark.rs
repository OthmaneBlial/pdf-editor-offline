#![allow(clippy::unwrap_used)]
use pdf_core::{NumberPosition, PageNumbering, PdfDocument, TextAlignment, Watermark};

const FILE: &[u8] = include_bytes!("../../../tests/fixtures/pdfs/bookmarks.pdf");

fn font() -> &'static [u8] {
    pdf_fonts::Face::ALL[0].bytes()
}

fn watermark() -> Watermark {
    Watermark {
        pages: vec![1, 3],
        text: "DRAFT".into(),
        angle: 45.0,
        opacity: 0.3,
        size: None,
        color: [1.0, 0.0, 0.0],
        behind: false,
    }
}

fn picture(document: &PdfDocument, page: usize) -> pdf_render::RenderedPage {
    pdf_render::render_page(&document.verified_bytes().unwrap(), page, 0.5).unwrap()
}

/// Left, top, right and bottom of the red parts, as shares of the page.
fn red(image: &pdf_render::RenderedPage) -> Option<[f64; 4]> {
    let mut area: Option<[f64; 4]> = None;
    for (at, pixel) in image.rgba.chunks_exact(4).enumerate() {
        if pixel[0] > pixel[1].saturating_add(30) {
            let x = (at % image.width as usize) as f64 / f64::from(image.width);
            let y = (at / image.width as usize) as f64 / f64::from(image.height);
            let old = area.unwrap_or([x, y, x, y]);
            area = Some([old[0].min(x), old[1].min(y), old[2].max(x), old[3].max(y)]);
        }
    }
    area
}

#[test]
fn a_watermark_is_centered_and_fills_the_chosen_pages_only() {
    for rotation in [0, 90, 180, 270] {
        for behind in [false, true] {
            let mut document = PdfDocument::from_bytes(FILE, None).unwrap();
            if rotation != 0 {
                document.rotate(&[1, 2, 3], rotation).unwrap();
            }
            let untouched = picture(&document, 1);
            document
                .add_watermark(
                    &Watermark {
                        behind,
                        ..watermark()
                    },
                    font(),
                )
                .unwrap();
            assert_eq!(picture(&document, 1), untouched);
            for page in [0, 2] {
                let area = red(&picture(&document, page)).unwrap();
                assert!(
                    (area[0] + area[2] - 1.0).abs() < 0.12,
                    "{rotation} {area:?}"
                );
                assert!(
                    (area[1] + area[3] - 1.0).abs() < 0.12,
                    "{rotation} {area:?}"
                );
                let widest = (area[2] - area[0]).max(area[3] - area[1]);
                assert!((0.6..=0.9).contains(&widest), "{rotation} {area:?}");
                assert!(area.iter().all(|edge| (0.0..=1.0).contains(edge)));
            }
        }
    }
}

#[test]
fn a_level_watermark_stays_upright_on_turned_pages() {
    for rotation in [0, 90, 270] {
        let mut document = PdfDocument::from_bytes(FILE, None).unwrap();
        if rotation != 0 {
            document.rotate(&[1], rotation).unwrap();
        }
        document
            .add_watermark(
                &Watermark {
                    pages: vec![1],
                    angle: 0.0,
                    size: Some(40.0),
                    ..watermark()
                },
                font(),
            )
            .unwrap();
        let image = picture(&document, 0);
        let area = red(&image).unwrap();
        let width = (area[2] - area[0]) * f64::from(image.width);
        let height = (area[3] - area[1]) * f64::from(image.height);
        assert!(width > height * 2.0, "{rotation}: {width} x {height}");
    }
}

#[test]
fn the_text_of_the_page_is_still_there_and_can_be_edited() {
    for behind in [false, true] {
        let mut document = PdfDocument::from_bytes(FILE, None).unwrap();
        document
            .add_watermark(
                &Watermark {
                    behind,
                    text: "Two\nlines".into(),
                    ..watermark()
                },
                font(),
            )
            .unwrap();
        let text = document.extract_text(&[1]).unwrap();
        assert!(text.contains("Synthetic chapter 1") && text.contains("lines"));
        assert!(!document.page_text(1).unwrap().blocks.is_empty());
        // A second one on top of the first.
        document.add_watermark(&watermark(), font()).unwrap();
    }
}

#[test]
fn unusable_watermarks_change_nothing() {
    let mut document = PdfDocument::from_bytes(FILE, None).unwrap();
    let before = document.verified_bytes().unwrap();
    for wrong in [
        Watermark {
            text: " \n ".into(),
            ..watermark()
        },
        Watermark {
            text: "x\n".repeat(11),
            ..watermark()
        },
        Watermark {
            text: "漢".into(),
            ..watermark()
        },
        Watermark {
            opacity: 0.0,
            ..watermark()
        },
        Watermark {
            opacity: f64::NAN,
            ..watermark()
        },
        Watermark {
            angle: f64::INFINITY,
            ..watermark()
        },
        Watermark {
            size: Some(0.0),
            ..watermark()
        },
        Watermark {
            color: [2.0, 0.0, 0.0],
            ..watermark()
        },
        Watermark {
            pages: vec![],
            ..watermark()
        },
        Watermark {
            pages: vec![4],
            ..watermark()
        },
        Watermark {
            pages: vec![1, 1],
            ..watermark()
        },
    ] {
        assert!(document.add_watermark(&wrong, font()).is_err(), "{wrong:?}");
    }
    assert_eq!(document.verified_bytes().unwrap(), before);
}

#[test]
fn a_header_can_hold_words_and_the_page_count() {
    let mut document = PdfDocument::from_bytes(FILE, None).unwrap();
    let mut numbering = PageNumbering {
        pages: vec![1, 2, 3],
        start: 4,
        position: NumberPosition::Header,
        margin: 20.0,
        height: 20.0,
        size: 10.0,
        color: [0.0; 3],
        alignment: TextAlignment::Right,
        text: "Report, page {page} of {pages}".into(),
    };
    document.add_page_numbers(&numbering, font()).unwrap();
    for page in 1..=3 {
        let text = document.extract_text(&[page]).unwrap();
        assert!(
            text.contains(&format!("Report, page {} of 6", page + 3)),
            "{text}"
        );
    }
    numbering.text = "Confidential".into();
    document.add_page_numbers(&numbering, font()).unwrap();
    assert!(
        document
            .extract_text(&[2])
            .unwrap()
            .contains("Confidential")
    );
    for wrong in [String::new(), "x".repeat(2000)] {
        numbering.text = wrong;
        assert!(document.add_page_numbers(&numbering, font()).is_err());
    }
}
