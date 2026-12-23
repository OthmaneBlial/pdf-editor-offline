//! Text of the two standard symbol fonts, whose glyph names are not ordinary letters.

use lopdf::{Document, Object, Stream, dictionary};

fn page_text(font: &str, codes: &[u8]) -> String {
    let mut document = Document::with_version("1.7");
    let pages = document.new_object_id();
    let hex: String = codes.iter().map(|code| format!("{code:02x}")).collect();
    let content = format!("BT /F 12 Tf 20 50 Td <{hex}> Tj ET");
    let content = document.add_object(Stream::new(dictionary! {}, content.into_bytes()));
    let page = document.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => content,
        "MediaBox" => vec![0.into(), 0.into(), 600.into(), 100.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F" => dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => font,
        } } },
    });
    let kids: Vec<Object> = vec![page.into()];
    document.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => 1 }.into(),
    );
    let root = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    document.trailer.set("Root", root);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    pdf_render::page_layout(&bytes, 0).unwrap().text()
}

#[test]
fn dingbats_are_read_as_their_characters() {
    // Check marks and crosses of forms, then each symbol outside the regular order.
    assert_eq!(page_text("ZapfDingbats", b"345678"), "✓✔✕✖✗✘");
    assert_eq!(
        page_text("ZapfDingbats", b"\x25\x2a\x2b\x48\x6c\x6e"),
        "☎☛☞★●■"
    );
    assert_eq!(page_text("ZapfDingbats", b"\x73\x74\x75\x77"), "▲▼◆◗");
    assert_eq!(
        page_text("ZapfDingbats", b"\x80\x8d\xa1\xa8\xa9\xaa\xab"),
        "❨❵❡♣♦♥♠"
    );
    assert_eq!(
        page_text("ZapfDingbats", b"\xac\xb5\xb6\xd4\xd5\xd6\xd7\xd8\xfe"),
        "①⑩❶➔→↔↕➘➾"
    );
}

#[test]
fn symbol_letters_are_read_as_greek() {
    assert_eq!(page_text("Symbol", b"abg\xb3"), "αβγ≥");
}
