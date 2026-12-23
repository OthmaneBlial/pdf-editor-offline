#![allow(clippy::unwrap_used)]
use super::reader::PageContent;
use super::*;
use crate::PdfDocument;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

/// A document with one page per content stream and the given extra resources.
fn document(pages: &[&str], resources: impl Fn(&mut Document) -> Dictionary) -> PdfDocument {
    let mut file = Document::with_version("1.7");
    let tree = file.new_object_id();
    let extra = resources(&mut file);
    let mut kids = Vec::new();
    for content in pages {
        let stream = file.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let mut resources = dictionary! {"Font" => dictionary! {
            "F1" => dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding"},
            "F2" => dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Times-Bold", "Encoding" => "WinAnsiEncoding"},
        }};
        resources.extend(&extra);
        let page = file.add_object(dictionary! {
            "Type" => "Page", "Parent" => tree, "Contents" => stream, "Resources" => resources,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        });
        kids.push(Object::Reference(page));
    }
    let count = kids.len() as i64;
    file.objects.insert(
        tree,
        dictionary! {"Type" => "Pages", "Kids" => kids, "Count" => count}.into(),
    );
    let catalog = file.add_object(dictionary! {"Type" => "Catalog", "Pages" => tree});
    file.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    file.save_to(&mut bytes).unwrap();
    PdfDocument::from_bytes(&bytes, None).unwrap()
}

fn page(content: &str) -> PdfDocument {
    document(&[content], |_| Dictionary::new())
}

fn texts(document: &PdfDocument) -> Vec<String> {
    let text = document.page_text(1).unwrap();
    text.blocks.iter().map(TextBlock::text).collect()
}

fn find(document: &PdfDocument, page: u32, part: &str) -> (PageText, TextBlock) {
    let text = document.page_text(page).unwrap();
    let block = text
        .blocks
        .iter()
        .find(|block| block.text().contains(part))
        .unwrap_or_else(|| panic!("{part:?} is not on the page"))
        .clone();
    (text, block)
}

fn edit_with(
    document: &mut PdfDocument,
    part: &str,
    new: impl Fn(&str) -> String,
    style: TextStyle,
    offset: [f64; 2],
) -> crate::Result<()> {
    let (text, block) = find(document, 1, part);
    let old = block.text();
    document.edit_page_text(&PageTextEdit {
        page: 1,
        digest: text.digest,
        edits: vec![TextEdit {
            block: block.id,
            text: new(&old),
            expected: old,
            style,
            offset,
        }],
    })
}

/// Replace a part of a text, then save and open the document again.
fn replace(document: &mut PdfDocument, part: &str, new: &str) {
    edit_with(
        document,
        part,
        |old| old.replacen(part, new, 1),
        TextStyle::default(),
        [0.0; 2],
    )
    .unwrap();
    let bytes = document.verified_bytes().unwrap();
    *document = PdfDocument::from_bytes(&bytes, None).unwrap();
}

/// Glyphs as the renderer shows them after saving.
fn shown(document: &PdfDocument) -> Vec<(String, [f64; 2])> {
    pdf_render::shown_glyphs(&document.verified_bytes().unwrap(), 0)
        .unwrap()
        .into_iter()
        .map(|glyph| {
            (
                glyph.text.unwrap_or_default(),
                [glyph.matrix[4], glyph.matrix[5]].map(|value| (value * 20.0).round() / 20.0),
            )
        })
        .collect()
}

fn place(document: &PdfDocument, letter: &str) -> [f64; 2] {
    shown(document)
        .into_iter()
        .find(|(text, _)| text == letter)
        .unwrap_or_else(|| panic!("{letter:?} is not shown"))
        .1
}

/// Whether any stream or string of the saved file holds the bytes.
fn file_contains(document: &PdfDocument, needle: &[u8]) -> bool {
    let bytes = document.verified_bytes().unwrap();
    let file = Document::load_mem(&bytes).unwrap();
    file.objects.values().any(|object| {
        object.as_stream().is_ok_and(|stream| {
            stream
                .get_plain_content()
                .unwrap()
                .windows(needle.len())
                .any(|window| window == needle)
        })
    })
}

#[test]
fn a_word_changes_and_everything_else_stays() {
    let mut document = page(
        "BT /F1 12 Tf 72 700 Td (Hello big world) Tj 0 -40 Td (Zebra) Tj ET 1 0 0 rg 0 0 9 9 re f",
    );
    let (h, z) = (place(&document, "H"), place(&document, "Z"));
    let w = place(&document, "w");
    replace(&mut document, "big", "very small");
    assert_eq!(texts(&document), ["Hello very small world", "Zebra"]);
    assert_eq!((place(&document, "H"), place(&document, "Z")), (h, z));
    assert!(place(&document, "w")[0] > w[0] + 20.0);
    replace(&mut document, "very small", "big");
    assert_eq!(place(&document, "w"), w);
    assert!(file_contains(&document, b"0 0 9 9 re f"));
}

#[test]
fn every_way_to_show_text_can_be_edited() {
    for content in [
        "BT /F1 12 Tf 72 700 Td [(He) -30 (llo) 20 ( b) 5 (ig wor) 40 (ld)] TJ (Q) Tj ET",
        "BT /F1 12 Tf 14 TL 72 714 Td (Hello big world) ' (Q) Tj ET",
        "BT /F1 12 Tf 14 TL 72 714 Td 3 0.5 (Hello big world) \" (Q) Tj ET",
        "BT /F1 1 Tf 12 0 0 12 72 700 Tm (Hello big world)Tj(Q)Tj ET",
        "q .1 0 0 .1 0 0 cm BT /F1 120 Tf 720 7000 Td <48656C6C6F2062696720776F726C64> Tj (Q) Tj ET Q",
        "BT /F1 12 Tf 80 Tz 2 Tw 1 Tc 3 Ts 72 700 Td (Hello big world) Tj (Q) Tj ET",
        "BT /F1 12 Tf 1 0 0 1 72 700 Tm (Hello)Tj 1 0 0 1 104 700 Tm (big)Tj 1 0 0 1 125 700 Tm (world)Tj (Q)Tj ET",
        "BT/F1 12 Tf 72 700 Td(Hel)Tj ET BT/F1 12 Tf 91.35 700 Td(lo big)Tj ET BT/F1 12 Tf 129 700 Td(world)Tj (Q)Tj ET",
    ] {
        let mut document = page(content);
        assert_eq!(texts(&document).len(), 1, "{content}");
        let (h, q) = (place(&document, "H"), place(&document, "Q"));
        replace(&mut document, "big", "large");
        assert_eq!(texts(&document), ["Hello large worldQ"], "{content}");
        assert_eq!(place(&document, "H"), h, "{content}");
        assert!(place(&document, "Q")[0] > q[0] + 5.0, "{content}");
        replace(&mut document, "Hello large world", "");
        assert_eq!(texts(&document), ["Q"], "{content}");
    }
}

#[test]
fn following_text_keeps_its_place_after_a_deletion() {
    let mut document =
        page("BT /F1 12 Tf 72 700 Td (Gone) Tj 200 0 Td (Kept) Tj /F2 20 Tf (X) Tj ET");
    let before = [place(&document, "K"), place(&document, "X")];
    replace(&mut document, "Gone", "");
    assert_eq!(texts(&document), ["KeptX"]);
    assert_eq!([place(&document, "K"), place(&document, "X")], before);
}

#[test]
fn removed_text_leaves_the_file() {
    let mut document = page("BT /F1 12 Tf 72 700 Td (Secret name) Tj ET");
    replace(&mut document, "Secret name", "Public");
    assert!(!file_contains(&document, b"Secret"));
    assert!(file_contains(&document, b"Public"));
}

#[test]
fn a_style_change_does_not_leak_into_the_next_text() {
    let mut document = page("0 0 1 rg BT /F1 12 Tf 72 700 Td (Title) Tj 0 -60 Td (Body) Tj ET");
    let style = TextStyle {
        color: Some([1.0, 0.0, 0.0]),
        size: Some(24.0),
        bold: Some(true),
        ..Default::default()
    };
    edit_with(&mut document, "Title", str::to_owned, style, [0.0; 2]).unwrap();
    let (_, title) = find(&document, 1, "Title");
    assert_eq!(title.color, Some([1.0, 0.0, 0.0]));
    assert!((title.size - 24.0).abs() < 0.01 && title.bold);
    let (_, body) = find(&document, 1, "Body");
    assert_eq!(body.color, Some([0.0, 0.0, 1.0]));
    assert!((body.size - 12.0).abs() < 0.01 && !body.bold);
    assert_eq!(body.font, "Helvetica");
}

#[test]
fn moving_text_moves_only_that_text() {
    let mut document =
        page("q 2 0 0 2 0 0 cm BT /F1 12 Tf 36 300 Td (Move) Tj 0 -60 Td (Stay) Tj ET Q");
    let (m, s) = (place(&document, "M"), place(&document, "S"));
    edit_with(
        &mut document,
        "Move",
        str::to_owned,
        TextStyle::default(),
        [30.0, -12.5],
    )
    .unwrap();
    assert_eq!(place(&document, "M"), [m[0] + 30.0, m[1] - 12.5]);
    assert_eq!(place(&document, "S"), s);
}

#[test]
fn letters_missing_from_the_font_come_from_a_built_in_one() {
    let mut document = page("BT /F1 12 Tf 72 700 Td (Price) Tj ET");
    replace(&mut document, "Price", "Price: 5 € – Цена, Τιμή");
    assert_eq!(texts(&document), ["Price: 5 € – Цена, Τιμή"]);
    let size = document.verified_bytes().unwrap().len();
    assert!(size < 60_000, "{size}");
    let error = edit_with(
        &mut document,
        "Price",
        |old| format!("{old} 漢"),
        TextStyle::default(),
        [0.0; 2],
    );
    assert!(matches!(error, Err(crate::Error::Refused(_))));
    assert_eq!(texts(&document), ["Price: 5 € – Цена, Τιμή"]);
}

fn form(file: &mut Document, content: &str) -> ObjectId {
    file.add_object(Stream::new(
        dictionary! {"Type" => "XObject", "Subtype" => "Form",
        "BBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Matrix" => vec![1.into(), 0.into(), 0.into(), 1.into(), 10.into(), 0.into()]},
        content.as_bytes().to_vec(),
    ))
}

#[test]
fn a_shared_header_changes_only_where_it_is_edited() {
    let mut document = document(&["/Header Do", "/Header Do"], |file| {
        let inner = form(file, "BT /F1 12 Tf 72 700 Td (Company) Tj ET");
        let outer = form(file, "q /Inner Do Q");
        if let Ok(stream) = file.get_object_mut(outer).and_then(Object::as_stream_mut) {
            stream.dict.set(
                "Resources",
                dictionary! {"XObject" => dictionary! {"Inner" => inner}},
            );
        }
        if let Ok(stream) = file.get_object_mut(inner).and_then(Object::as_stream_mut) {
            stream.dict.set("Resources", dictionary! {"Font" => dictionary! {
                "F1" => dictionary! {"Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica"}}});
        }
        dictionary! {"XObject" => dictionary! {"Header" => outer}}
    });
    assert_eq!(place(&document, "C"), [92.0, 700.0]);
    replace(&mut document, "Company", "Our Company");
    assert_eq!(texts(&document), ["Our Company"]);
    assert_eq!(find(&document, 2, "Company").1.text(), "Company");
}

#[test]
fn a_paragraph_wraps_again() {
    let mut document = page(
        "BT /F1 12 Tf 14 TL 72 700 Td (The quick brown fox jumps over) Tj T* \
         (the lazy dog and then goes back) Tj T* (to its burrow for a long exam-) Tj T* \
         (ination of the day.) Tj ET BT /F1 12 Tf 72 600 Td (Next) Tj ET",
    );
    assert_eq!(texts(&document).len(), 2);
    let next = place(&document, "N");
    replace(&mut document, "quick", "quick and very clever");
    let text = &texts(&document)[0];
    assert_eq!(
        text.replace('\n', " "),
        "The quick and very clever brown fox jumps over the lazy dog and then goes back \
         to its burrow for a long examination of the day."
    );
    assert!(text.lines().count() <= 6, "{text}");
    let (_, block) = find(&document, 1, "quick");
    let right = block
        .lines
        .iter()
        .map(|line| line.quad[1][0])
        .fold(0.0, f64::max);
    assert!(right < 72.0 + 185.0, "{right}");
    assert_eq!(place(&document, "N"), next);
    replace(&mut document, " and very clever", "");
    assert!(texts(&document)[0].lines().count() <= 4);
}

#[test]
fn a_line_break_opens_a_new_line_and_words_keep_their_look() {
    let mut document = page(
        "BT /F1 12 Tf 14 TL 72 700 Td (One two ) Tj /F2 12 Tf (three) Tj /F1 12 Tf ( four five six) Tj T* \
         (seven eight nine ten eleven) Tj ET",
    );
    replace(&mut document, "two three", "two\nthree");
    assert_eq!(
        texts(&document).join("\n").replace('\n', " "),
        "One two three four five six seven eight nine ten eleven"
    );
    let content = PageContent::read(&document, 1).unwrap();
    let bold: String = content
        .glyphs
        .iter()
        .filter(|glyph| {
            let font = content.shows[glyph.show].state.font.unwrap();
            content.fonts[font].name == "Times-Bold"
        })
        .filter_map(|glyph| glyph.text.clone())
        .collect();
    assert_eq!(bold, "three");
    let heights: std::collections::BTreeSet<i64> = content
        .glyphs
        .iter()
        .map(|glyph| glyph.origin[1].round() as i64)
        .collect();
    assert_eq!(
        heights.into_iter().rev().collect::<Vec<_>>(),
        [700, 686, 672]
    );
}

#[test]
fn centered_and_turned_text_keep_their_axis() {
    let mut document = page(
        "BT /F1 12 Tf 200 700 Td (A centered title here) Tj 6 -14 Td (with a second line) Tj ET",
    );
    let (_, block) = find(&document, 1, "title");
    assert_eq!(block.alignment, Alignment::Center);
    let middle = |block: &TextBlock| (block.lines[1].quad[0][0] + block.lines[1].quad[1][0]) / 2.0;
    let before = middle(&block);
    replace(&mut document, "second line", "line");
    let (_, block) = find(&document, 1, "title");
    assert!((middle(&block) - before).abs() < 1.0);

    let mut document = page("BT /F1 12 Tf 0 1 -1 0 300 200 Tm (Side note) Tj ET");
    let s = place(&document, "S");
    replace(&mut document, "note", "remark");
    assert_eq!(texts(&document), ["Side remark"]);
    assert_eq!(place(&document, "S"), s);
    assert_eq!(place(&document, "m")[0], 300.0);
}

#[test]
fn an_edited_text_is_compared_line_by_line() {
    let document = page(
        "BT /F1 12 Tf 14 TL 72 600 Td (The last general meeting was held more than a year ago in the town of) Tj T* \
         (Brighton. I would like to remind you that the articles of our club) Tj T* \
         (stipulate that one should be held every six months.) Tj ET",
    );
    let (_, block) = find(&document, 1, "general");
    let compare = |text: &str| {
        block
            .compare(text)
            .iter()
            .map(|line| (line.from, line.changed, line.runs_on))
            .collect::<Vec<_>>()
    };
    let text = block.text();
    let same = [(0, false, true), (1, false, true), (2, false, false)];
    assert_eq!(compare(&text), same);
    // A word in the second line.
    let more = text.replace("remind", "remind all of");
    assert_eq!(
        compare(&more),
        [(0, false, true), (1, true, true), (2, false, false)]
    );
    // The writer breaks the second line.
    let broken = text.replace("remind you", "remind\nyou");
    assert_eq!(
        compare(&broken),
        [
            (0, false, true),
            (1, true, false),
            (1, true, true),
            (2, false, false)
        ]
    );
    assert_eq!(compare("").len(), 1);
    // There is always one entry per line.
    let words: Vec<&str> = text.split([' ', '\n']).collect();
    let mut state = 7u32;
    for _ in 0..300 {
        let mut edited = String::new();
        for word in &words {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            match (state >> 16) % 9 {
                0 => edited.push('\n'),
                1 => continue,
                2 => edited.push_str("new "),
                3 => edited.push(' '),
                _ => {}
            }
            edited.push_str(word);
            edited.push(if (state >> 20).is_multiple_of(7) {
                '\n'
            } else {
                ' '
            });
        }
        assert_eq!(
            block.compare(&edited).len(),
            edited.split('\n').count(),
            "{edited}"
        );
    }
}

#[test]
fn wanted_line_breaks_stay_and_full_lines_flow() {
    // An address, a title on two lines, and a paragraph at the usual margins.
    let mut document = page(
        "BT /F1 12 Tf 14 TL 72 750 Td (Joanna Public) Tj T* (1 Hillside) Tj T* (Samplestead Hill) Tj T* (Wales) Tj ET \
         BT /F1 12 Tf 14 TL 247.98 650 Td (A Short Guide to) Tj 9.01 -14 Td (Good Letters) Tj ET \
         BT /F1 12 Tf 14 TL 72 600 Td (The last general meeting was held more than a year ago in the town of) Tj T* \
         (Brighton. I would like to remind you that the articles of our club) Tj T* \
         (stipulate that one should be held every six months.) Tj ET",
    );
    let runs = |document: &PdfDocument, part: &str| {
        let (_, block) = find(document, 1, part);
        let breaks: Vec<bool> = block.lines.iter().map(|line| line.runs_on).collect();
        (block.text(), breaks)
    };
    assert_eq!(
        runs(&document, "Joanna"),
        (
            "Joanna Public\n1 Hillside\nSamplestead Hill\nWales".to_owned(),
            vec![false; 4]
        )
    );
    assert_eq!(runs(&document, "Guide").1, [false, false]);
    assert_eq!(runs(&document, "general").1, [true, true, false]);

    // Shorter lines do not take words from the next one.
    replace(&mut document, "Joanna Public", "Jo");
    assert_eq!(
        find(&document, 1, "Jo").1.text(),
        "Jo\n1 Hillside\nSamplestead Hill\nWales"
    );
    // Longer ones grow instead of wrapping.
    replace(
        &mut document,
        "1 Hillside",
        "1234 Upper Hillside Gardens, second floor",
    );
    assert_eq!(find(&document, 1, "Jo").1.lines.len(), 4);
    let (_, before) = find(&document, 1, "Guide");
    let middle = |block: &TextBlock| block.lines[0].quad[0][0] + block.lines[0].quad[1][0];
    replace(
        &mut document,
        "A Short Guide",
        "A Rather Short but Useful Guide",
    );
    let (_, after) = find(&document, 1, "Guide");
    assert_eq!(
        after.text(),
        "A Rather Short but Useful Guide to\nGood Letters"
    );
    assert!((middle(&before) - middle(&after)).abs() < 0.2);
    // The words of a sentence flow.
    replace(&mut document, "last general ", "");
    let text = find(&document, 1, "meeting").1.text();
    assert!(text.contains("town of Brighton. I\nwould"), "{text}");
}

#[test]
fn lone_lines_follow_the_text_around_them() {
    // A centered title, a date at the right margin, two table cells and body text.
    let mut document = page(
        "BT /F1 12 Tf 14 TL 72 600 Td (Body text that fills the whole column from left to right and) Tj T* \
         (goes on over a second line that is about as wide as the first) Tj ET \
         BT /F1 12 Tf 259.49 750 Td (The Main Title) Tj ET \
         BT /F1 12 Tf 340.13 700 Td (2 May) Tj ET \
         BT /F1 12 Tf 72 500 Td (Cell one) Tj 100 0 Td (Cell two) Tj ET",
    );
    let shape = |document: &PdfDocument, part: &str| {
        let (_, block) = find(document, 1, part);
        let quad = block.lines[0].quad;
        (block.alignment, quad[0][0], quad[1][0])
    };
    let (_, _, edge) = shape(&document, "Body");
    let (alignment, _, end) = shape(&document, "May");
    assert_eq!(alignment, Alignment::Right, "{edge} {end}");
    replace(&mut document, "2 May", "Friday 22 May");
    let (_, _, after) = shape(&document, "Friday");
    assert!((after - end).abs() < 0.1);

    let (alignment, start, end) = shape(&document, "Title");
    assert_eq!(alignment, Alignment::Center, "{start} {end}");
    replace(&mut document, "Main ", "");
    let (_, from, to) = shape(&document, "Title");
    assert!((from + to - start - end).abs() < 0.1 && from > start);

    replace(&mut document, "Cell one", "Cell one and more words");
    let (_, block) = find(&document, 1, "Cell one");
    assert!(block.lines.len() > 1);
    assert!(block.lines.iter().all(|line| line.quad[1][0] < 172.0));
    assert_eq!(shape(&document, "Cell two").1, 172.0);
}

#[test]
fn doubled_text_is_edited_in_both_copies() {
    let mut document =
        page("BT /F1 12 Tf 72 700 Td (Shadow) Tj ET BT /F1 12 Tf 72.4 699.6 Td (Shadow) Tj ET");
    assert_eq!(texts(&document), ["Shadow"]);
    replace(&mut document, "Shadow", "Light");
    assert_eq!(texts(&document), ["Light"]);
    assert_eq!(shown(&document).len(), 10);
}

#[test]
fn replacement_text_and_tags_follow_the_edit() {
    let mut document = page(
        "/Span <</MCID 4/ActualText (Old words)>> BDC BT /F1 12 Tf 72 700 Td (Old words) Tj ET EMC",
    );
    replace(&mut document, "Old", "New");
    assert!(!file_contains(&document, b"ActualText"));
    assert!(file_contains(&document, b"/MCID 4"));
}

#[test]
fn what_cannot_be_edited_says_why() {
    let document =
        page("BT 3 Tr /F1 12 Tf 72 700 Td (scan) Tj ET BT 7 Tr /F1 12 Tf 72 500 Td (clip) Tj ET");
    let text = document.page_text(1).unwrap();
    assert_eq!(text.blocks.len(), 2);
    for block in &text.blocks {
        assert!(!block.editable && block.reason.is_some());
        let refused = document.clone().edit_page_text(&PageTextEdit {
            page: 1,
            digest: text.digest,
            edits: vec![TextEdit {
                block: block.id,
                expected: block.text(),
                ..Default::default()
            }],
        });
        assert!(matches!(refused, Err(crate::Error::Refused(_))));
    }
}

#[test]
fn stale_and_senseless_requests_change_nothing() {
    let document = page("BT /F1 12 Tf 72 700 Td (Hello) Tj ET");
    let (text, block) = find(&document, 1, "Hello");
    let good = PageTextEdit {
        page: 1,
        digest: text.digest,
        edits: vec![TextEdit {
            block: block.id,
            expected: "Hello".into(),
            text: "Bye".into(),
            ..Default::default()
        }],
    };
    let mut wrong: Vec<PageTextEdit> = vec![good.clone(); 8];
    wrong[0].digest = [0; 32];
    wrong[1].page = 2;
    wrong[2].edits[0].block = 9;
    wrong[3].edits[0].expected = "Hallo".into();
    wrong[4].edits[0].text = "a\tb".into();
    wrong[5].edits[0].offset = [f64::NAN, 0.0];
    wrong[6].edits[0].style.size = Some(-3.0);
    wrong[7].edits.push(good.edits[0].clone());
    for request in &wrong {
        let mut copy = document.clone();
        assert!(copy.edit_page_text(request).is_err(), "{request:?}");
        assert_eq!(texts(&copy), ["Hello"]);
    }
    let mut same = good.clone();
    same.edits[0].text = "Hello".into();
    assert!(document.clone().edit_page_text(&same).is_err());
    assert!(document.clone().edit_page_text(&good).is_ok());
}

#[test]
fn a_text_is_replaced_on_every_page() {
    let first =
        "BT /F1 12 Tf 14 TL 72 700 Td (The Old name is an old) Tj T* (name of the company) Tj ET";
    let mut document = document(
        &[
            first,
            "BT /F1 12 Tf 72 700 Td (nothing) Tj ET",
            "BT /F1 12 Tf 72 700 Td (Old name) Tj 3 Tr 0 -50 Td (old name) Tj ET",
        ],
        |_| Dictionary::new(),
    );
    let mut request = TextReplacement {
        find: "old name".into(),
        replace: "brand".into(),
        ..Default::default()
    };
    let mut copy = document.clone();
    let report = copy.replace_text(&request).unwrap();
    assert_eq!((report.replaced, report.skipped), (3, 1));
    assert_eq!(report.pages, [1, 3]);
    assert_eq!(report.reasons[0].page, 3);
    let text = texts(&copy).join(" ").replace('\n', " ");
    assert_eq!(text, "The brand is an brand of the company");

    request.replace = "漢".into();
    let report = document.clone().replace_text(&request).unwrap();
    assert_eq!((report.replaced, report.skipped), (0, 4));

    request.pages = vec![4];
    assert!(document.replace_text(&request).is_err());
    request.pages.clear();
    request.find = " ".into();
    assert!(document.replace_text(&request).is_err());
}

#[test]
fn many_edits_do_not_pile_up() {
    let mut document = page("BT /F1 12 Tf 72 700 Td (Count 0 of many) Tj ET");
    for number in 0..30 {
        replace(
            &mut document,
            &format!("Count {number} "),
            &format!("Count {} ", number + 1),
        );
    }
    assert_eq!(texts(&document), ["Count 30 of many"]);
    assert!(document.verified_bytes().unwrap().len() < 1_500);
}

/// Compare every glyph with the renderer. Set `PDF_TEXT_CORPUS` to a list of files.
#[test]
#[ignore = "reads PDF files installed on this computer"]
fn positions_agree_with_the_renderer_on_real_files() {
    let list = std::env::var("PDF_TEXT_CORPUS").unwrap();
    let (mut files, mut pages, mut glyphs, mut different, mut refused) = (0, 0, 0usize, 0, 0);
    for path in std::fs::read_to_string(list).unwrap().lines() {
        let bytes = std::fs::read(path).unwrap();
        let Ok(document) = PdfDocument::from_bytes(&bytes, None) else {
            refused += 1;
            continue;
        };
        files += 1;
        for page in 1..=document.page_count().min(6) as u32 {
            let ours = match PageContent::read(&document, page) {
                Ok(content) => content,
                Err(error) => {
                    println!("{path} page {page}: {error}");
                    different += 1;
                    continue;
                }
            };
            let Ok(shown) = pdf_render::shown_glyphs(&bytes, page as usize - 1) else {
                continue;
            };
            pages += 1;
            glyphs += ours.glyphs.len();
            let mut theirs = shown.iter().peekable();
            let mut missing = 0;
            let mut first = None;
            for glyph in &ours.glyphs {
                let same = |other: &&pdf_render::ShownGlyph| {
                    other.code == glyph.code
                        && (other.matrix[4] - glyph.origin[0]).abs() < 0.05
                        && (other.matrix[5] - glyph.origin[1]).abs() < 0.05
                };
                let mut look = theirs.clone();
                if look.by_ref().take(4_000).any(|other| same(&other)) {
                    theirs = look;
                } else {
                    missing += 1;
                    first.get_or_insert(glyph.clone());
                }
            }
            if missing > 0 {
                different += 1;
                println!(
                    "{path} page {page}: {missing} of {} differ, renderer {}, first {first:?}",
                    ours.glyphs.len(),
                    shown.len()
                );
            }
        }
    }
    println!(
        "{files} files, {pages} pages, {glyphs} glyphs, {different} pages differ, {refused} files refused"
    );
}

/// Edit lines of real files in every way and count what is refused.
#[test]
#[ignore = "reads PDF files installed on this computer"]
fn real_files_can_be_edited() {
    let list = std::env::var("PDF_TEXT_CORPUS").unwrap();
    let list = std::fs::read_to_string(list).unwrap();
    let paths: Vec<&str> = list.lines().collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Results::default());
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().unwrap().get() {
            scope.spawn(|| {
                while let Some(path) =
                    paths.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    edit_file(path, &results);
                }
            });
        }
    });
    for ((kind, message), (count, example)) in results.into_inner().unwrap() {
        println!(
            "{kind:8} {count:6} {message}{}",
            if message == "ok" { "" } else { &example }
        );
    }
}

type Results = std::collections::BTreeMap<(&'static str, String), (usize, String)>;

fn edit_file(path: &str, results: &std::sync::Mutex<Results>) {
    {
        let bytes = std::fs::read(path).unwrap();
        let Ok(document) = PdfDocument::from_bytes(&bytes, None) else {
            return;
        };
        if document.ensure_editable().is_err() {
            return;
        }
        for page in 1..=document.page_count().min(2) as u32 {
            let Ok(text) = document.page_text(page) else {
                continue;
            };
            let count = text.blocks.len();
            for index in [0, count / 3, count * 2 / 3] {
                let Some(line) = text.blocks.get(index) else {
                    continue;
                };
                if !line.editable {
                    let mut results = results.lock().unwrap();
                    let entry = results
                        .entry(("locked", line.reason.clone().unwrap()))
                        .or_default();
                    entry.0 += 1;
                    continue;
                }
                let old = line.text();
                let words: Vec<&str> = old.split(' ').collect();
                let middle = words.len() / 2;
                let mut replaced = words.clone();
                replaced[middle] = "Modified with a few more words";
                let mut shorter = words.clone();
                shorter.remove(middle);
                let red = TextStyle {
                    color: Some([1.0, 0.0, 0.0]),
                    ..Default::default()
                };
                let large = TextStyle {
                    size: Some(line.size * 1.5),
                    ..Default::default()
                };
                let bold = TextStyle {
                    bold: Some(true),
                    ..Default::default()
                };
                let edits: [(&'static str, String, TextStyle, [f64; 2]); 8] = [
                    ("replace", replaced.join(" "), Default::default(), [0.0; 2]),
                    (
                        "append",
                        format!("{} né €5", old),
                        Default::default(),
                        [0.0; 2],
                    ),
                    ("shorten", shorter.join(" "), Default::default(), [0.0; 2]),
                    ("delete", String::new(), Default::default(), [0.0; 2]),
                    ("color", old.clone(), red, [0.0; 2]),
                    ("size", old.clone(), large, [0.0; 2]),
                    ("bold", old.clone(), bold, [0.0; 2]),
                    ("move", replaced.join(" "), Default::default(), [12.0, -7.5]),
                ];
                for (kind, new, style, offset) in edits {
                    if new == old && style == TextStyle::default() && offset == [0.0; 2] {
                        continue;
                    }
                    let mut edited = document.clone();
                    let outcome = edited.edit_page_text(&PageTextEdit {
                        page,
                        digest: text.digest,
                        edits: vec![TextEdit {
                            block: line.id,
                            expected: old.clone(),
                            text: new,
                            style,
                            offset,
                        }],
                    });
                    if let Ok(folder) = std::env::var("PDF_TEXT_OUT")
                        && index == count / 3
                        && page == 1
                        && outcome.is_ok()
                    {
                        let name = path.replace('/', "_");
                        std::fs::write(
                            format!("{folder}/{kind}{name}"),
                            edited.verified_bytes().unwrap(),
                        )
                        .unwrap();
                    }
                    let message = outcome.map_or_else(|error| error.to_string(), |()| "ok".into());
                    let mut results = results.lock().unwrap();
                    let entry = results.entry((kind, message)).or_default();
                    entry.0 += 1;
                    if entry.1.len() < 900 && !entry.1.contains(path) {
                        entry.1 += &format!("\n      {path}#{page} {index} {:?}", old);
                    }
                }
            }
        }
    }
}

/// Files that cannot be saved again even without a change.
#[test]
#[ignore = "reads PDF files installed on this computer"]
fn real_files_can_be_saved() {
    let list = std::env::var("PDF_TEXT_CORPUS").unwrap();
    for path in std::fs::read_to_string(list).unwrap().lines() {
        let bytes = std::fs::read(path).unwrap();
        match PdfDocument::from_bytes(&bytes, None) {
            Ok(document) => {
                if let Err(error) = document.verified_bytes() {
                    println!("save {path}: {error}");
                }
            }
            Err(error) => println!("open {path}: {error}"),
        }
    }
}
