#![allow(clippy::unwrap_used)]
use lopdf::{Document, Object, Stream, dictionary};
use pdf_convert::{Area, AreaRedaction, AreaSearch, find_areas, redact_areas};
use pdf_core::{Bookmark, PageWord, PdfDocument, WordLayer};

const SECRET: &str = "Agent Zebra 4417";

/// Two pages with text, a comment, a form field, two links and a hidden copy of the secret.
fn source(rotation: i64) -> Vec<u8> {
    let mut document = Document::with_version("1.7");
    let pages = document.new_object_id();
    let font = document.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let page_ids = [document.new_object_id(), document.new_object_id()];
    let link = |rect: [i64; 4]| {
        dictionary! {
            "Type" => "Annot", "Subtype" => "Link", "Border" => vec![0.into(), 0.into(), 0.into()],
            "Rect" => rect.map(Object::from).to_vec(),
            "A" => dictionary! {
                "S" => "GoTo", "D" => vec![page_ids[1].into(), "Fit".into()],
            },
        }
    };
    let field = document.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx",
        "T" => Object::string_literal("name"), "V" => Object::string_literal(SECRET),
        "Rect" => vec![300.into(), 20.into(), 390.into(), 40.into()],
    });
    let note = document.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Text", "Contents" => Object::string_literal(SECRET),
        "Rect" => vec![350.into(), 150.into(), 370.into(), 170.into()],
    });
    let links = [link([10, 95, 200, 115]), link([10, 20, 100, 40])]
        .map(|link| Object::Reference(document.add_object(link)));
    let content = format!(
        "BT /F 12 Tf 20 160 Td (Public heading here) Tj 0 -60 Td (Name: {SECRET} is safe) Tj \
         3 Tr 0 -40 Td (invisible words) Tj ET"
    );
    for (index, id) in page_ids.iter().enumerate() {
        let content = document.add_object(Stream::new(
            dictionary! {},
            if index == 0 {
                content.clone().into_bytes()
            } else {
                b"BT /F 12 Tf 20 100 Td (Second page) Tj ET".to_vec()
            },
        ));
        let mut page = dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => content,
            "Resources" => dictionary! {"Font" => dictionary! {"F" => font}},
        };
        if index == 0 {
            page.set("Rotate", rotation);
            page.set(
                "Annots",
                vec![
                    links[0].clone(),
                    links[1].clone(),
                    field.into(),
                    note.into(),
                ],
            );
            let hidden = document.add_object(Stream::new(dictionary! {}, SECRET.into()));
            page.set(
                "PieceInfo",
                dictionary! {"App" => dictionary! {"Private" => hidden}},
            );
        }
        document.objects.insert(*id, Object::Dictionary(page));
    }
    document.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages", "Count" => 2, "Kids" => page_ids.map(Object::Reference).to_vec(),
            "MediaBox" => vec![0.into(), 0.into(), 400.into(), 200.into()],
        }),
    );
    let root = document.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => pages,
        "AcroForm" => dictionary! {"Fields" => vec![field.into()]},
    });
    let info = document.add_object(dictionary! {"Title" => Object::string_literal(SECRET)});
    document.trailer.set("Root", root);
    document.trailer.set("Info", info);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}

fn find(bytes: &[u8], phrase: &str) -> Vec<Area> {
    find_areas(
        bytes,
        1,
        &AreaSearch {
            phrases: vec![phrase.into()],
            match_case: false,
            emails: false,
            numbers: false,
        },
    )
    .unwrap()
}

fn request(areas: Vec<Area>) -> AreaRedaction {
    AreaRedaction {
        areas,
        dpi: 150,
        searchable: true,
    }
}

/// Every string and stream of a file, decoded.
fn everything(bytes: &[u8]) -> Vec<u8> {
    let document = Document::load_mem(bytes).unwrap();
    let mut all = Vec::new();
    for object in document.objects.values() {
        all.extend(format!("{object:?}").into_bytes());
        let mut pending = vec![object.clone()];
        while let Some(object) = pending.pop() {
            match object {
                Object::String(value, _) => {
                    all.extend(value);
                    all.push(b'\n');
                }
                Object::Array(values) => pending.extend(values),
                Object::Dictionary(values) => {
                    pending.extend(values.iter().map(|(_, value)| value.clone()));
                }
                Object::Stream(stream) => {
                    all.extend(stream.decompressed_content().unwrap_or(stream.content));
                    pending.extend(stream.dict.iter().map(|(_, value)| value.clone()));
                }
                _ => {}
            }
        }
    }
    all
}

fn holds(bytes: &[u8], text: &str) -> bool {
    everything(bytes)
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

#[test]
fn an_area_is_removed_with_everything_under_it_on_turned_pages() {
    for rotation in [0, 90, 180, 270] {
        let bytes = source(rotation);
        assert!(holds(&bytes, SECRET));
        let document = PdfDocument::from_bytes(&bytes, None).unwrap();
        let areas = find(&bytes, "agent zebra 4417");
        assert_eq!(areas.len(), 1);
        let (result, report) = redact_areas(&document, &request(areas.clone())).unwrap();
        assert_eq!(report.pages, [1]);
        assert_eq!(report.letters_removed, 14);
        assert_eq!((report.fields_removed, report.marks_removed), (1, 1));
        assert_eq!(report.links_removed, 1);
        let output = result.verified_bytes().unwrap();
        for word in [SECRET, "Zebra", "4417"] {
            assert!(!holds(&output, word), "{rotation} {word}");
        }
        // The other words are where they were, for searching and copying.
        let before = pdf_render::page_layout(&bytes, 0).unwrap();
        let after = pdf_render::page_layout(&output, 0).unwrap();
        for words in ["Public heading here", "Name:", "is safe", "invisible words"] {
            let place = |layout: &pdf_render::PageLayout| {
                let found = layout.find(words, true);
                assert_eq!(found.len(), 1, "{rotation} {words} in {:?}", layout.text());
                layout.quads(found[0].clone())[0]
            };
            let (old, new) = (place(&before), place(&after));
            for (old, new) in old.iter().flatten().zip(new.iter().flatten()) {
                assert!((old - new).abs() < 0.6, "{rotation} {words} {old} {new}");
            }
        }
        assert!(result.extract_text(&[1]).unwrap().contains("heading"));
        assert!(result.extract_text(&[2]).unwrap().contains("Second page"));
        assert_eq!(result.info().unwrap().pages, document.info().unwrap().pages);
        assert_eq!(result.guide().unwrap().links.len(), 1);
        // Outside the area the page looks the same.
        let old = pdf_render::render_page(&bytes, 0, 1.0).unwrap();
        let new = pdf_render::render_page(&output, 0, 1.0).unwrap();
        assert_eq!((old.width, old.height), (new.width, new.height));
        let ink = |image: &pdf_render::RenderedPage| {
            image
                .rgba
                .chunks_exact(4)
                .filter(|pixel| pixel[0] < 128)
                .count() as i64
        };
        let area = areas[0].rectangle;
        let black = ((area[2] - area[0]) * (area[3] - area[1])) as i64;
        let added = ink(&new) - ink(&old);
        assert!(added > black / 2 && added < black * 2, "{added} {black}");
    }
}

#[test]
fn words_that_stay_are_optional_and_pages_without_areas_keep_their_text() {
    let bytes = source(0);
    let document = PdfDocument::from_bytes(&bytes, None).unwrap();
    let mut wanted = request(find(&bytes, "zebra"));
    wanted.searchable = false;
    let (result, report) = redact_areas(&document, &wanted).unwrap();
    assert_eq!(report.words_kept, 0);
    assert_eq!(result.extract_text(&[1]).unwrap().trim(), "");
    assert!(result.extract_text(&[2]).unwrap().contains("Second page"));
}

#[test]
fn bookmarks_that_repeat_the_removed_words_are_reported() {
    let mut document = PdfDocument::from_bytes(&source(0), None).unwrap();
    document
        .set_bookmarks(&[Bookmark {
            title: format!("About {SECRET}"),
            level: 0,
            page: Some(1),
            address: None,
            source: None,
        }])
        .unwrap();
    let bytes = document.verified_bytes().unwrap();
    let (result, report) = redact_areas(&document, &request(find(&bytes, SECRET))).unwrap();
    assert_eq!(report.bookmarks_to_check, 1);
    assert_eq!(result.guide().unwrap().bookmarks.len(), 1);
}

#[test]
fn wrong_requests_are_refused() {
    let bytes = source(0);
    let document = PdfDocument::from_bytes(&bytes, None).unwrap();
    let area = |page, rectangle| Area { page, rectangle };
    for areas in [
        vec![],
        vec![area(1, [10.0, 10.0, 10.0, 20.0])],
        vec![area(1, [f64::NAN, 10.0, 20.0, 20.0])],
        vec![area(1, [500.0, 10.0, 520.0, 20.0])],
        vec![area(3, [10.0, 10.0, 20.0, 20.0])],
        vec![area(0, [10.0, 10.0, 20.0, 20.0])],
    ] {
        assert!(redact_areas(&document, &request(areas)).is_err());
    }
    let mut coarse = request(vec![area(1, [10.0, 10.0, 20.0, 20.0])]);
    coarse.dpi = 20;
    assert!(redact_areas(&document, &coarse).is_err());
}

#[test]
fn a_search_finds_addresses_and_long_numbers() {
    let mut document = PdfDocument::from_bytes(&source(0), None).unwrap();
    let words = [
        ("write to jane.doe@example.org today", 80.0),
        ("call +212 6 12-34-56-78 or 1234", 60.0),
        ("contents ........ 12345678", 40.0),
        ("a@b is no address", 30.0),
    ];
    let layer = words
        .iter()
        .flat_map(|(line, y)| {
            line.split(' ').scan(20.0, move |x, word| {
                let (left, width) = (*x, word.len() as f64 * 6.0);
                *x += width + 6.0;
                Some(PageWord {
                    text: word.into(),
                    quad: [
                        [left, *y],
                        [left + width, *y],
                        [left + width, y + 10.0],
                        [left, y + 10.0],
                    ],
                })
            })
        })
        .collect();
    document
        .add_words(&[WordLayer {
            page: 2,
            words: layer,
        }])
        .unwrap();
    let bytes = document.verified_bytes().unwrap();
    let search = |emails, numbers| {
        let wanted = AreaSearch {
            phrases: vec![],
            match_case: false,
            emails,
            numbers,
        };
        let layout = pdf_render::page_layout(&bytes, 1).unwrap();
        find_areas(&bytes, 2, &wanted)
            .unwrap()
            .into_iter()
            .map(|area| layout.words_in(area.rectangle.map(|value| value as f32)))
            .collect::<Vec<_>>()
    };
    assert_eq!(search(true, false), ["jane.doe@example.org"]);
    assert_eq!(search(false, true), ["+212 6 12-34-56-78", "12345678"]);
}

#[test]
fn spaced_letters_and_broken_words_are_found() {
    let mut document = PdfDocument::from_bytes(&source(0), None).unwrap();
    let letters = |text: &str, x: f64, y: f64, step: f64| {
        text.chars()
            .enumerate()
            .filter(|(_, letter)| *letter != ' ')
            .map(|(index, letter)| {
                let left = x + index as f64 * step;
                PageWord {
                    text: letter.into(),
                    quad: [
                        [left, y],
                        [left + 5.0, y],
                        [left + 5.0, y + 10.0],
                        [left, y + 10.0],
                    ],
                }
            })
            .collect::<Vec<_>>()
    };
    let mut words = letters("Zebra", 20.0, 170.0, 20.0);
    words.extend(letters("the first Ze-", 20.0, 80.0, 5.0));
    words.extend(letters("bra lives here", 20.0, 68.0, 5.0));
    words.extend(letters("jazz e bra", 20.0, 40.0, 5.0));
    document.add_words(&[WordLayer { page: 2, words }]).unwrap();
    let bytes = document.verified_bytes().unwrap();
    let search = AreaSearch {
        phrases: vec!["zebra".into()],
        match_case: false,
        emails: false,
        numbers: false,
    };
    let mut found = find_areas(&bytes, 2, &search)
        .unwrap()
        .iter()
        .map(|area| area.rectangle.map(|value| value.round() as i64))
        .collect::<Vec<_>>();
    found.sort_unstable();
    assert_eq!(
        found,
        [[20, 68, 35, 78], [20, 170, 105, 180], [70, 80, 85, 90]]
    );
}
