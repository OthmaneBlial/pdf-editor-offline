#![allow(clippy::unwrap_used)]
//! Pages chosen from documents that use everything: bookmarks, links, named places,
//! forms, tags, layers and page labels.

use lopdf::{Document, Object, ObjectId, Stream, dictionary};
use pdf_core::PdfDocument;
use std::path::PathBuf;

fn text(value: &str) -> Object {
    Object::string_literal(value)
}

/// Four pages. Bookmarks: One (Two, Three), Four. Page 1 links to 2 by name and to 3
/// directly. A field has boxes on pages 1 and 2, another only on page 3.
fn rich(name: &str) -> Document {
    let mut doc = Document::with_version("1.5");
    let root = doc.new_object_id();
    let font =
        doc.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let tags = doc.new_object_id();
    let layer = doc.add_object(dictionary! {"Type"=>"OCG","Name"=>text(name)});
    let pages = (0..4).map(|_| doc.new_object_id()).collect::<Vec<_>>();
    let place =
        |index: usize| Object::Array(vec![pages[index].into(), Object::Name(b"Fit".to_vec())]);
    let rectangle = || Object::Array([10, 10, 50, 30].map(Object::Integer).to_vec());
    let look = doc.add_object(Stream::new(
        dictionary! {"Type"=>"XObject","Subtype"=>"Form","BBox"=>rectangle()},
        b"0 1 0 rg 10 10 40 20 re f".to_vec(),
    ));
    let shared = doc.new_object_id();
    let widget = |doc: &mut Document, page: usize| {
        doc.add_object(dictionary! {
            "Type"=>"Annot","Subtype"=>"Widget","Parent"=>shared,"P"=>pages[page],
            "Rect"=>rectangle(),"AP"=>dictionary!{"N"=>look}
        })
    };
    let boxes = [widget(&mut doc, 0), widget(&mut doc, 1)];
    doc.objects.insert(
        shared,
        dictionary! {"FT"=>"Tx","T"=>text("Name"),"V"=>text(name),
        "Kids"=>boxes.map(Object::Reference).to_vec()}
        .into(),
    );
    let single = doc.add_object(dictionary! {
        "Type"=>"Annot","Subtype"=>"Widget","FT"=>"Tx","T"=>text("City"),"P"=>pages[2],
        "Rect"=>rectangle(),"AP"=>dictionary!{"N"=>look}
    });
    let link = |doc: &mut Document, target: Object| {
        doc.add_object(dictionary! {
            "Type"=>"Annot","Subtype"=>"Link","Rect"=>rectangle(),
            "A"=>dictionary!{"S"=>"GoTo","D"=>target}
        })
    };
    let links = [link(&mut doc, text("second")), link(&mut doc, place(2))];
    let annotations = [
        vec![links[0].into(), links[1].into(), boxes[0].into()],
        vec![boxes[1].into()],
        vec![single.into()],
        vec![],
    ];
    let mut elements = Vec::new();
    for (index, id) in pages.iter().enumerate() {
        let content = doc.add_object(Stream::new(
            dictionary! {},
            format!(
                "/P <</MCID 0>> BDC BT /F1 20 Tf 30 120 Td ({name} {}) Tj ET EMC",
                index + 1
            )
            .into_bytes(),
        ));
        elements.push(doc.add_object(dictionary! {
            "Type"=>"StructElem","S"=>"P","P"=>tags,"Pg"=>*id,"K"=>0
        }));
        doc.objects.insert(
            *id,
            dictionary! {"Type"=>"Page","Parent"=>root,"Contents"=>content,
            "StructParents"=>index as i64,"Annots"=>annotations[index].clone()}
            .into(),
        );
    }
    doc.objects.insert(
        tags,
        dictionary! {"Type"=>"StructTreeRoot",
        "K"=>elements.into_iter().map(Object::Reference).collect::<Vec<_>>()}
        .into(),
    );
    doc.objects.insert(
        root,
        dictionary! {"Type"=>"Pages","Count"=>4,
        "Kids"=>pages.iter().copied().map(Object::Reference).collect::<Vec<_>>(),
        "MediaBox"=>vec![0.into(),0.into(),200.into(),300.into()],
        "Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}}}
        .into(),
    );
    let outline = doc.new_object_id();
    let marks = (0..4).map(|_| doc.new_object_id()).collect::<Vec<_>>();
    let mark = |title: &str, parent: ObjectId, target: Object| {
        dictionary! {"Title"=>text(title),"Parent"=>parent,"Dest"=>target}
    };
    let mut one = mark("One", outline, place(0));
    one.set("First", marks[1]);
    one.set("Last", marks[2]);
    one.set("Count", 2);
    one.set("Next", marks[3]);
    let mut two = mark("Two", marks[0], text("second"));
    two.set("Next", marks[2]);
    let mut three = mark("Three", marks[0], place(2));
    three.set("Prev", marks[1]);
    let mut four = mark("Four", outline, place(3));
    four.set("Prev", marks[0]);
    for (id, mark) in marks.iter().zip([one, two, three, four]) {
        doc.objects.insert(*id, mark.into());
    }
    doc.objects.insert(
        outline,
        dictionary! {"Type"=>"Outlines","First"=>marks[0],"Last"=>marks[3],"Count"=>4}.into(),
    );
    let catalog = doc.add_object(dictionary! {
        "Type"=>"Catalog","Pages"=>root,"Outlines"=>outline,"StructTreeRoot"=>tags,
        "MarkInfo"=>dictionary!{"Marked"=>true},
        "OpenAction"=>place(1),
        "AcroForm"=>dictionary!{"Fields"=>vec![shared.into(),single.into()],
            "DA"=>text("/F1 9 Tf 0 g"),"DR"=>dictionary!{"Font"=>dictionary!{"F1"=>font}}},
        "Names"=>dictionary!{"Dests"=>dictionary!{"Kids"=>vec![Object::Dictionary(
            dictionary!{"Limits"=>vec![text("fourth"),text("second")],
            "Names"=>vec![text("fourth"),place(3),text("second"),
                Object::Dictionary(dictionary!{"D"=>place(1)})]})]}},
        "OCProperties"=>dictionary!{"OCGs"=>vec![layer.into()],
            "D"=>dictionary!{"Order"=>vec![layer.into()],"OFF"=>vec![layer.into()]}},
        "PageLabels"=>dictionary!{"Nums"=>vec![0.into(),
            Object::Dictionary(dictionary!{"S"=>"r"}),2.into(),
            Object::Dictionary(dictionary!{"S"=>"D","P"=>text("A-")})]}
    });
    doc.trailer.set("Root", catalog);
    doc
}

fn load(mut doc: Document) -> PdfDocument {
    let mut bytes = vec![];
    doc.save_to(&mut bytes).unwrap();
    PdfDocument::from_bytes(&bytes, None).unwrap()
}

fn saved(doc: &PdfDocument) -> Document {
    Document::load_mem(&doc.verified_bytes().unwrap()).unwrap()
}

fn get<'a>(doc: &'a Document, owner: &'a lopdf::Dictionary, key: &str) -> &'a Object {
    doc.dereference(owner.get(key.as_bytes()).unwrap())
        .unwrap()
        .1
}

/// Bookmarks as `title>page` with their depth, checking all links between them.
fn bookmarks(doc: &Document) -> Vec<String> {
    fn walk(doc: &Document, parent: ObjectId, depth: usize, output: &mut Vec<String>) -> i64 {
        let owner = doc.get_dictionary(parent).unwrap();
        let mut next = owner.get(b"First").and_then(Object::as_reference).ok();
        let mut previous = None;
        let mut count = 0;
        while let Some(id) = next {
            let item = doc.get_dictionary(id).unwrap();
            assert_eq!(item.get(b"Parent").unwrap().as_reference().unwrap(), parent);
            assert_eq!(
                item.get(b"Prev").and_then(Object::as_reference).ok(),
                previous
            );
            let title = item.get(b"Title").unwrap().as_str().unwrap();
            let page = match item.get(b"Dest") {
                Ok(Object::Array(place)) => doc
                    .get_pages()
                    .iter()
                    .find(|(_, id)| **id == place[0].as_reference().unwrap())
                    .unwrap()
                    .0
                    .to_string(),
                Ok(Object::String(name, _)) => String::from_utf8_lossy(name).into(),
                _ => "-".into(),
            };
            output.push(format!(
                "{}{}>{page}",
                " ".repeat(depth),
                String::from_utf8_lossy(title)
            ));
            let below = walk(doc, id, depth + 1, output);
            let open = item.get(b"Count").and_then(Object::as_i64).unwrap_or(0);
            assert_eq!(open.abs(), below);
            count += 1 + open.max(0);
            previous = Some(id);
            next = item.get(b"Next").and_then(Object::as_reference).ok();
        }
        assert_eq!(
            owner.get(b"Last").and_then(Object::as_reference).ok(),
            previous
        );
        count
    }
    let Ok(root) = doc.catalog().unwrap().get(b"Outlines") else {
        return vec![];
    };
    let root = root.as_reference().unwrap();
    let mut output = vec![];
    let count = walk(doc, root, 0, &mut output);
    let declared = doc.get_dictionary(root).unwrap().get(b"Count").unwrap();
    assert_eq!(declared.as_i64().unwrap(), count);
    output
}

fn kinds(doc: &Document, page: u32) -> Vec<String> {
    let page = doc.get_dictionary(doc.get_pages()[&page]).unwrap();
    let Ok(list) = page.get(b"Annots") else {
        return vec![];
    };
    let list = doc.dereference(list).unwrap().1.as_array().unwrap();
    list.iter()
        .map(|value| {
            let dict = doc.dereference(value).unwrap().1.as_dict().unwrap();
            String::from_utf8_lossy(dict.get(b"Subtype").unwrap().as_name().unwrap()).into()
        })
        .collect()
}

fn fields(doc: &Document) -> Vec<(String, usize)> {
    let form = get(doc, doc.catalog().unwrap(), "AcroForm")
        .as_dict()
        .unwrap();
    get(doc, form, "Fields")
        .as_array()
        .unwrap()
        .iter()
        .map(|id| {
            let field = doc.dereference(id).unwrap().1.as_dict().unwrap();
            let name = lopdf::decode_text_string(field.get(b"T").unwrap()).unwrap();
            let boxes = field
                .get(b"Kids")
                .map_or(1, |kids| kids.as_array().unwrap().len());
            (name, boxes)
        })
        .collect()
}

fn labels(doc: &Document) -> String {
    let root = get(doc, doc.catalog().unwrap(), "PageLabels")
        .as_dict()
        .unwrap();
    format!("{:?}", get(doc, root, "Nums"))
}

fn texts(doc: &PdfDocument) -> Vec<String> {
    (1..=doc.page_count() as u32)
        .map(|page| doc.extract_text(&[page]).unwrap().trim().to_owned())
        .collect()
}

#[test]
fn deleting_a_page_removes_only_what_leads_to_it() {
    let mut doc = load(rich("A"));
    doc.delete_pages(&[2]).unwrap();
    assert_eq!(texts(&doc), ["A 1", "A 3", "A 4"]);
    let out = saved(&doc);
    assert_eq!(bookmarks(&out), ["One>1", " Three>2", "Four>3"]);
    assert_eq!(kinds(&out, 1), ["Link", "Widget"]);
    assert_eq!(fields(&out), [("Name".into(), 1), ("City".into(), 1)]);
    let catalog = out.catalog().unwrap();
    assert!(!catalog.has(b"OpenAction"));
    let tags = get(&out, catalog, "StructTreeRoot").as_dict().unwrap();
    assert_eq!(tags.get(b"K").unwrap().as_array().unwrap().len(), 3);
    let names = get(
        &out,
        get(&out, catalog, "Names").as_dict().unwrap(),
        "Dests",
    );
    let names = names.as_dict().unwrap().get(b"Names").unwrap();
    assert_eq!(names.as_array().unwrap().len(), 2);
    assert_eq!(labels(&out).matches("A-").count(), 1);

    // A parent whose page goes stays when bookmarks below it stay.
    let mut doc = load(rich("A"));
    doc.delete_pages(&[1]).unwrap();
    assert_eq!(
        bookmarks(&saved(&doc)),
        ["One>-", " Two>second", " Three>2", "Four>3"]
    );
    let mut doc = load(rich("A"));
    doc.delete_pages(&[1, 2, 3]).unwrap();
    let out = saved(&doc);
    assert_eq!(bookmarks(&out), ["Four>1"]);
    assert!(fields(&out).is_empty());
    let bytes = doc.verified_bytes().unwrap();
    assert!(!bytes.windows(5).any(|part| part == b"(A 1)"));
}

#[test]
fn copies_of_a_page_stand_on_their_own() {
    let mut doc = load(rich("A"));
    doc.duplicate_pages(&[1]).unwrap();
    assert_eq!(texts(&doc), ["A 1", "A 1", "A 2", "A 3", "A 4"]);
    let out = saved(&doc);
    assert_eq!(kinds(&out, 1), ["Link", "Link", "Widget"]);
    assert_eq!(kinds(&out, 2), ["Link", "Link", "Stamp"]);
    assert_eq!(fields(&out), [("Name".into(), 2), ("City".into(), 1)]);
    assert_eq!(
        bookmarks(&out),
        ["One>1", " Two>second", " Three>4", "Four>5"]
    );
    // Changing the copy leaves the original alone.
    doc.remove_note(2, 1).unwrap_err();
    doc.crop(&[2], [0.0, 0.0, 100.0, 100.0]).unwrap();
    assert_eq!(doc.info().unwrap().pages[0].crop_box[2], 200.0);
}

#[test]
fn page_labels_follow_their_pages() {
    let mut doc = load(rich("A"));
    doc.reorder(&[3, 4, 2, 1]).unwrap();
    let list = labels(&saved(&doc));
    // A-1, A-2, ii, i
    assert_eq!(list.matches("A-").count(), 1, "{list}");
    assert_eq!(list.matches("/r").count(), 2, "{list}");
    let mut doc = load(rich("A"));
    doc.insert_blank(2, 100.0, 100.0).unwrap();
    // i, ii, iii, A-1, A-2
    let list = labels(&saved(&doc));
    assert_eq!(list.matches("/S").count(), 2, "{list}");
    assert!(list.contains('3'), "{list}");
}

#[test]
fn joined_documents_keep_bookmarks_links_fields_and_layers() {
    let mut doc = load(rich("A"));
    let other = load(rich("B"));
    doc.append(&other).unwrap();
    assert_eq!(
        texts(&doc),
        ["A 1", "A 2", "A 3", "A 4", "B 1", "B 2", "B 3", "B 4"]
    );
    let out = saved(&doc);
    assert_eq!(
        bookmarks(&out),
        [
            "One>1",
            " Two>second",
            " Three>3",
            "Four>4",
            "One>5",
            " Two>6",
            " Three>7",
            "Four>8"
        ]
    );
    assert_eq!(
        fields(&out),
        [
            ("Name".into(), 2),
            ("City".into(), 1),
            ("Name_2".into(), 2),
            ("City_2".into(), 1)
        ]
    );
    let values = doc.list_form_fields().unwrap();
    assert_eq!(values.len(), 4);
    let layers = get(&out, out.catalog().unwrap(), "OCProperties")
        .as_dict()
        .unwrap();
    assert_eq!(layers.get(b"OCGs").unwrap().as_array().unwrap().len(), 2);
    let state = layers.get(b"D").unwrap().as_dict().unwrap();
    assert_eq!(state.get(b"OFF").unwrap().as_array().unwrap().len(), 2);
    // Every link still leads to a page of its own document.
    let pages = out.get_pages();
    let page = out.get_dictionary(pages[&5]).unwrap();
    let link = page.get(b"Annots").unwrap().as_array().unwrap()[0].clone();
    let action = get(
        &out,
        out.dereference(&link).unwrap().1.as_dict().unwrap(),
        "A",
    );
    let place = action.as_dict().unwrap().get(b"D").unwrap();
    assert_eq!(
        place.as_array().unwrap()[0].as_reference().unwrap(),
        pages[&6]
    );
}

#[test]
fn chosen_pages_are_inserted_between_others() {
    let mut doc = load(rich("A"));
    let other = load(rich("B"));
    doc.insert_pages(&other, &[3, 2], 2).unwrap();
    assert_eq!(texts(&doc), ["A 1", "B 3", "B 2", "A 2", "A 3", "A 4"]);
    let out = saved(&doc);
    assert_eq!(
        bookmarks(&out),
        [
            "One>1",
            " Two>second",
            " Three>5",
            "Four>6",
            "One>-",
            " Two>3",
            " Three>2"
        ]
    );
    for position in [0, 8] {
        assert!(doc.insert_pages(&other, &[1], position).is_err());
    }
    // A plain document gets bookmarks and fields it never had.
    let mut plain = PdfDocument::from_bytes(
        include_bytes!("../../../examples/sample_pdfs/letter.pdf"),
        None,
    )
    .unwrap();
    plain.insert_pages(&other, &[1, 2, 3, 4], 1).unwrap();
    let out = saved(&plain);
    assert_eq!(bookmarks(&out).len(), 4);
    assert_eq!(fields(&out).len(), 2);
    assert!(texts(&plain)[4].contains("Alex Morgan"));
}

/// PDF_TEXT_CORPUS lists local PDF files, one for each line.
#[test]
#[ignore = "needs a list of local PDF files"]
fn real_files_can_be_rearranged() {
    let list = std::fs::read_to_string(std::env::var("PDF_TEXT_CORPUS").unwrap()).unwrap();
    let output = PathBuf::from(std::env::var("PDF_TEXT_OUT").unwrap());
    let other = load(rich("X"));
    let mut reasons = std::collections::BTreeMap::<String, usize>::new();
    for (index, path) in list.lines().enumerate() {
        let Ok(doc) = PdfDocument::open(path, None) else {
            continue;
        };
        let count = doc.page_count() as u32;
        let last = count.min(12);
        for (name, result) in [
            (
                "extract",
                doc.extract_pages(&[last, 1][..1 + usize::from(last > 1)]),
            ),
            ("insert", {
                let mut doc = doc.clone();
                doc.insert_pages(&other, &[1, 3], 1).map(|()| doc)
            }),
            ("into", {
                let mut target = other.clone();
                let pages = (1..=last).collect::<Vec<_>>();
                target.insert_pages(&doc, &pages, 2).map(|()| target)
            }),
            ("duplicate", {
                let mut doc = doc.clone();
                doc.duplicate_pages(&[1]).map(|()| doc)
            }),
        ] {
            let result = result.and_then(|doc| doc.verified_bytes());
            match result {
                Ok(bytes) => {
                    std::fs::write(output.join(format!("{index}-{name}.pdf")), bytes).unwrap();
                    *reasons.entry(format!("{name} ok")).or_default() += 1;
                }
                Err(error) => {
                    println!("{name}: {error}: {path}");
                    *reasons.entry(format!("{name}: {error}")).or_default() += 1;
                }
            }
        }
    }
    println!("{reasons:#?}");
}
