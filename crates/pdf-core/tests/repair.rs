#![allow(clippy::unwrap_used)]
//! Damaged files that other readers open too.
use pdf_core::PdfDocument;

const LETTER: &[u8] = include_bytes!("../../../examples/sample_pdfs/letter.pdf");
const BASIC: &[u8] = include_bytes!("../../../examples/sample_pdfs/demo-basic.pdf");

fn find(bytes: &[u8], word: &[u8]) -> usize {
    bytes
        .windows(word.len())
        .rposition(|part| part == word)
        .unwrap()
}
fn text(document: &PdfDocument) -> String {
    document.extract_text(&document.all_pages()).unwrap()
}
fn repaired(bytes: &[u8], original: &[u8]) {
    let mut document = PdfDocument::from_bytes(bytes, None).unwrap();
    assert!(document.info().unwrap().repaired);
    let intact = PdfDocument::from_bytes(original, None).unwrap();
    assert!(!intact.info().unwrap().repaired);
    assert_eq!(text(&document), text(&intact));
    // It can be changed, and what is written is an intact file.
    document.rotate(&[1], 90).unwrap();
    let saved = PdfDocument::from_bytes(&document.verified_bytes().unwrap(), None).unwrap();
    assert!(!saved.info().unwrap().repaired);
    assert_eq!(saved.info().unwrap().pages[0].rotation, 90);
}

#[test]
fn a_file_cut_before_its_table_opens() {
    for original in [LETTER, BASIC] {
        repaired(&original[..find(original, b"startxref")], original);
        if let Some(table) = original.windows(5).rposition(|part| part == b"xref\n") {
            // The root is named after the table: it must be found among the objects.
            let table = if original[..table].ends_with(b"start") {
                find(&original[..table], b"xref")
            } else {
                table
            };
            repaired(&original[..table], original);
        }
    }
}

#[test]
fn wrong_places_in_the_table_are_corrected() {
    for original in [LETTER, BASIC] {
        // One comment more after the header moves every object.
        let line = original.iter().position(|byte| *byte == b'\n').unwrap() + 1;
        let mut moved = original[..line].to_vec();
        moved.extend_from_slice(b"% moved by another program\n");
        moved.extend_from_slice(&original[line..]);
        repaired(&moved, original);
    }
}

#[test]
fn a_missing_object_counts_as_nothing() {
    let basic = String::from_utf8_lossy(BASIC).into_owned();
    assert!(basic.contains("/Type /Page") || basic.contains("/Type/Page"));
    let mut document = lopdf::Document::load_mem(BASIC).unwrap();
    let page = document.get_pages()[&1];
    let page = document
        .get_object_mut(page)
        .unwrap()
        .as_dict_mut()
        .unwrap();
    page.set("Annots", lopdf::Object::Reference((9999, 0)));
    page.set("CropBox", lopdf::Object::Reference((9998, 0)));
    let mut bytes = vec![];
    document.save_to(&mut bytes).unwrap();
    repaired(&bytes, BASIC);
}

#[test]
fn nothing_is_made_up_for_hopeless_or_protected_files() {
    let signed = include_bytes!("../../../tests/fixtures/pdfs/signed.pdf");
    assert!(
        !PdfDocument::from_bytes(signed, None)
            .unwrap()
            .info()
            .unwrap()
            .repaired
    );
    for bytes in [
        &b"%PDF-1.7\n"[..],
        b"%PDF-1.7\n1 0 obj\n<</Type/Catalog/Pages 2 0 R>>\nendobj\n",
        b"%PDF-1.7\n1 0 obj\n<</Type/Catalog/Pages 1 0 R/Kids[1 0 R]>>\nendobj obj obj 0 obj",
        b"%PDF-1.7\nstream\nstream\nendstream /Root /Root 1 /Root 99999999999 0 R",
        &LETTER[..400],
    ] {
        assert!(PdfDocument::from_bytes(bytes, None).is_err());
    }
}

#[test]
fn comments_inside_object_streams_are_skipped() {
    let body = "1 0 2 48 % 1 0 obj\n<</Type/Catalog/Pages 2 0 R>>       \n% 2 0 obj\n<</Type/Pages/Kids[3 0 R]/Count 1>>";
    let second = body.find("% 2").unwrap() - 9;
    let body = body.replace("2 48", &format!("2 {second:2}"));
    let bytes = format!(
        "%PDF-1.5\n3 0 obj\n<</Type/Page/Parent 2 0 R/MediaBox[0 0 9 9]>>\nendobj\n\
         4 0 obj\n<</Type/ObjStm/N 2/First 9/Length {}>>\nstream\n{body}\nendstream\nendobj\n\
         trailer\n<</Root 1 0 R>>\n",
        body.len()
    );
    let bytes = bytes.into_bytes();
    let document = PdfDocument::from_bytes(&bytes, None).unwrap();
    assert_eq!(document.page_count(), 1);
}

#[test]
fn a_stream_with_a_wrong_length_keeps_the_other_pages() {
    let report = include_bytes!("../../../examples/sample_pdfs/report.pdf");
    let place = report.windows(7).position(|part| part == b"stream\n");
    let place =
        place.unwrap_or_else(|| report.windows(8).position(|p| p == b"stream\r\n").unwrap());
    let mut bytes = report.to_vec();
    bytes.splice(place + 40..place + 40, *b"\n% x\n");
    let document = PdfDocument::from_bytes(&bytes, None).unwrap();
    assert!(document.info().unwrap().repaired);
    assert_eq!(document.page_count(), 4);
    assert!(!document.extract_text(&[4]).unwrap().is_empty());
}
