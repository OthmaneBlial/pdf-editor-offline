#![allow(clippy::unwrap_used)]
use lopdf::{Document, Object, dictionary};
use pdf_core::{Bookmark, PdfDocument};

const FILE: &[u8] = include_bytes!("../../../tests/fixtures/pdfs/bookmarks.pdf");

fn open(bytes: &[u8]) -> PdfDocument {
    PdfDocument::from_bytes(bytes, None).unwrap()
}

fn bookmark(title: &str, level: u32, page: u32) -> Bookmark {
    Bookmark {
        title: title.into(),
        level,
        page: Some(page),
        ..Bookmark::default()
    }
}

fn outline(document: &PdfDocument) -> Vec<(String, u32, Option<u32>)> {
    document
        .guide()
        .unwrap()
        .bookmarks
        .into_iter()
        .map(|item| (item.title, item.level, item.page))
        .collect()
}

#[test]
fn bookmarks_can_be_added_nested_renamed_moved_and_removed() {
    let mut document = open(FILE);
    let old = document.guide().unwrap().bookmarks;
    assert!(!old.is_empty() && old.iter().all(|item| item.page.is_some()));

    let mut list = old.clone();
    list[0].title = "Début — 漢字".into();
    list.insert(1, bookmark("Part A", 1, 2));
    list.insert(2, bookmark("Part A.1", 2, 3));
    document.set_bookmarks(&list).unwrap();
    let wanted = list
        .iter()
        .map(|item| (item.title.clone(), item.level, item.page));
    assert!(outline(&document).into_iter().eq(wanted));

    // The file itself holds sound counts and parents.
    let raw = Document::load_mem(&document.verified_bytes().unwrap()).unwrap();
    let root = raw
        .catalog()
        .unwrap()
        .get(b"Outlines")
        .unwrap()
        .as_reference()
        .unwrap();
    let root = raw.get_dictionary(root).unwrap();
    assert_eq!(
        root.get(b"Count").unwrap().as_i64().unwrap(),
        // One is below a closed bookmark.
        list.len() as i64 - 1
    );
    let first = raw
        .get_dictionary(root.get(b"First").unwrap().as_reference().unwrap())
        .unwrap();
    assert_eq!(first.get(b"Count").unwrap().as_i64().unwrap(), 2);

    let mut list = document.guide().unwrap().bookmarks;
    list.reverse();
    list.iter_mut().for_each(|item| item.level = 0);
    document.set_bookmarks(&list).unwrap();
    assert_eq!(outline(&document)[0].0, list[0].title);

    document.set_bookmarks(&[]).unwrap();
    assert!(outline(&document).is_empty());
    let raw = Document::load_mem(&document.verified_bytes().unwrap()).unwrap();
    assert!(raw.catalog().unwrap().get(b"Outlines").is_err());
    document.set_bookmarks(&[bookmark("Again", 0, 1)]).unwrap();
    assert_eq!(outline(&document), [("Again".to_owned(), 0, Some(1))]);
}

#[test]
fn an_untouched_bookmark_keeps_its_exact_target() {
    let mut raw = Document::load_mem(FILE).unwrap();
    let page = *raw.get_pages().get(&2).unwrap();
    let action = dictionary! {
        "S" => "GoTo",
        "D" => vec![page.into(), "FitR".into(), 1.into(), 2.into(), 3.into(), 4.into()],
    };
    let root = raw.new_object_id();
    let item = raw.add_object(dictionary! {
        "Title" => Object::string_literal("Exact"), "A" => action, "F" => 2, "Parent" => root,
    });
    let web = raw.add_object(dictionary! {
        "Title" => Object::string_literal("Web"), "Parent" => root, "Prev" => item,
        "A" => dictionary! {"S" => "URI", "URI" => Object::string_literal("https://example.org/a")},
    });
    raw.get_dictionary_mut(item).unwrap().set("Next", web);
    raw.objects.insert(
        root,
        dictionary! {"First" => item, "Last" => web, "Count" => 2}.into(),
    );
    raw.catalog_mut().unwrap().set("Outlines", root);
    let mut bytes = Vec::new();
    raw.save_to(&mut bytes).unwrap();

    let mut document = open(&bytes);
    let mut list = document.guide().unwrap().bookmarks;
    assert_eq!(list[0].page, Some(2));
    assert_eq!(list[1].address.as_deref(), Some("https://example.org/a"));
    list[0].title = "Renamed".into();
    document.set_bookmarks(&list).unwrap();
    let saved = document.verified_bytes().unwrap();
    let text = String::from_utf8_lossy(&saved);
    assert!(text.contains("FitR") && text.contains("https://example.org/a"));
    let mut list = document.guide().unwrap().bookmarks;
    assert_eq!(list[1].address.as_deref(), Some("https://example.org/a"));
    list[0].page = Some(3);
    document.set_bookmarks(&list).unwrap();
    assert_eq!(document.guide().unwrap().bookmarks[0].page, Some(3));
    assert!(!String::from_utf8_lossy(&document.verified_bytes().unwrap()).contains("FitR"));
}

#[test]
fn unusable_bookmarks_change_nothing() {
    let mut document = open(FILE);
    let before = document.verified_bytes().unwrap();
    for wrong in [
        vec![bookmark(" ", 0, 1)],
        vec![bookmark("deep", 1, 1)],
        vec![bookmark("a", 0, 1), bookmark("b", 2, 1)],
        vec![bookmark("nowhere", 0, 9)],
        vec![bookmark("zero", 0, 0)],
        vec![bookmark(&"x".repeat(1001), 0, 1)],
        vec![Bookmark {
            source: Some(500),
            ..bookmark("lost", 0, 1)
        }],
        vec![bookmark("many", 0, 1); 10_001],
    ] {
        assert!(document.set_bookmarks(&wrong).is_err());
    }
    assert_eq!(document.verified_bytes().unwrap(), before);
}

#[test]
fn links_and_comments_of_all_pages_are_listed() {
    let mut raw = Document::load_mem(FILE).unwrap();
    let pages = raw.get_pages();
    let rectangle = || Object::Array(vec![200.into(), 90.into(), 100.into(), 50.into()]);
    let annotations = vec![
        dictionary! {"Subtype" => "Link", "Rect" => rectangle(), "Dest" => vec![pages[&3].into(), "Fit".into()]}.into(),
        dictionary! {"Subtype" => "Link", "Rect" => rectangle(), "A" => dictionary! {"S" => "URI", "URI" => Object::string_literal("https://example.org")}}.into(),
        dictionary! {"Subtype" => "Link", "Rect" => vec![1.into()], "Dest" => vec![pages[&3].into(), "Fit".into()]}.into(),
        dictionary! {"Subtype" => "Link", "Rect" => rectangle(), "A" => dictionary! {"S" => "Launch"}}.into(),
        dictionary! {"Subtype" => "Text", "Rect" => rectangle(), "Contents" => Object::string_literal("Check this"), "T" => Object::string_literal("Ada")}.into(),
        Object::Null,
    ];
    raw.get_dictionary_mut(pages[&2])
        .unwrap()
        .set("Annots", annotations);
    let mut bytes = Vec::new();
    raw.save_to(&mut bytes).unwrap();
    let guide = open(&bytes).guide().unwrap();
    assert_eq!(guide.links.len(), 2);
    assert_eq!(guide.links[0].rectangle, [100.0, 50.0, 200.0, 90.0]);
    assert_eq!((guide.links[0].page, guide.links[0].target), (2, Some(3)));
    assert_eq!(
        guide.links[1].address.as_deref(),
        Some("https://example.org")
    );
    assert_eq!(guide.remarks.len(), 1);
    assert_eq!(
        (guide.remarks[0].author.as_str(), guide.remarks[0].page),
        ("Ada", 2)
    );
}

#[test]
fn long_lists_of_bookmarks_do_not_block_other_changes() {
    let mut document = open(FILE);
    let list = (0..600)
        .map(|index| bookmark(&format!("Part {index}"), 0, 1 + index % 3))
        .collect::<Vec<_>>();
    document.set_bookmarks(&list).unwrap();
    document.delete_pages(&[2]).unwrap();
    assert_eq!(outline(&document).len(), 400);
}

#[test]
fn a_looping_outline_ends() {
    let mut raw = Document::load_mem(FILE).unwrap();
    let root = raw.new_object_id();
    let item = raw.new_object_id();
    raw.objects.insert(
        item,
        dictionary! {"Title" => Object::string_literal("Loop"), "Next" => item, "First" => item, "Parent" => root}.into(),
    );
    raw.objects
        .insert(root, dictionary! {"First" => item, "Last" => item}.into());
    raw.catalog_mut().unwrap().set("Outlines", root);
    let mut bytes = Vec::new();
    raw.save_to(&mut bytes).unwrap();
    assert_eq!(open(&bytes).guide().unwrap().bookmarks.len(), 1);
}
