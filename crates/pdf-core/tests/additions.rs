#![allow(clippy::unwrap_used)]
//! Text, drawings and images added to pages as other programs write them.
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use pdf_core::{
    ImageOverlay, PdfDocument, TextAlignment, TextOverlay, VectorOverlay, VectorShape, VectorStroke,
};

const FONT: &[u8] = include_bytes!("../../pdf-fonts/fonts/LiberationSans-Regular.ttf");

fn text(page: u32, rectangle: [f64; 4]) -> TextOverlay {
    TextOverlay {
        page,
        rectangle,
        value: "Zugefügt 42".into(),
        size: 9.0,
        color: [0.8, 0.0, 0.0],
        alignment: TextAlignment::Left,
    }
}
fn drawing(page: u32, rectangle: [f64; 4]) -> VectorOverlay {
    VectorOverlay {
        page,
        shape: VectorShape::Rectangle { rectangle },
        stroke: Some(VectorStroke {
            color: [0.0, 0.0, 1.0],
            width: 1.0,
        }),
        fill: None,
        opacity: 0.5,
    }
}
fn picture() -> Vec<u8> {
    let mut donor = Document::with_version("1.7");
    let pages = donor.new_object_id();
    let image = donor.add_object(Stream::new(
        dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>2,"Height"=>1,
        "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},
        vec![255, 0, 0, 0, 255, 0],
    ));
    let content = donor.add_object(Stream::new(
        Dictionary::new(),
        b"q\n2 0 0 1 0 0 cm\n/Im0 Do\nQ".to_vec(),
    ));
    let page = donor.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,
    "MediaBox"=>vec![0.into(),0.into(),2.into(),1.into()],
    "Resources"=>dictionary!{"XObject"=>dictionary!{"Im0"=>image}},"Contents"=>content});
    donor.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>vec![Object::Reference(page)],"Count"=>1}.into(),
    );
    let root = donor.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    donor.trailer.set("Root", root);
    let mut bytes = vec![];
    donor.save_to(&mut bytes).unwrap();
    bytes
}

/// Add one of each kind and return the first refusal.
fn add_all(document: &mut PdfDocument, page: u32) -> Vec<(&'static str, String)> {
    let info = document.info().unwrap();
    let geometry = &info.pages[page as usize - 1];
    let bounds: Vec<f64> = (0..4)
        .map(|side| {
            let (a, b) = (geometry.media_box[side], geometry.crop_box[side]);
            f64::from(if side < 2 { a.max(b) } else { a.min(b) })
        })
        .collect();
    let at = |x: f64, y: f64| {
        [
            bounds[0] + (bounds[2] - bounds[0]) * x,
            bounds[1] + (bounds[3] - bounds[1]) * y,
        ]
    };
    let area = |low: f64, high: f64| {
        let ([x0, y0], [x1, y1]) = (at(0.1, low), at(0.9, high));
        [x0, y0, x1, y1]
    };
    let placement = ImageOverlay {
        page,
        rectangle: area(0.7, 0.8),
        rotation: 0,
    };
    let mut answers = vec![];
    for (kind, answer) in [
        (
            "text",
            document.add_text_overlay(&text(page, area(0.1, 0.4)), FONT),
        ),
        (
            "drawing",
            document.add_vector_overlay(&drawing(page, area(0.5, 0.6))),
        ),
        (
            "image",
            document.add_image_overlay(
                &placement,
                &PdfDocument::from_bytes(&picture(), None).unwrap(),
            ),
        ),
    ] {
        answers.push((
            kind,
            answer.map_or_else(|error| error.to_string(), |()| "ok".into()),
        ));
    }
    answers
}

fn page_with(content: &[u8], tagged: bool) -> Vec<u8> {
    let mut document = Document::load_mem(&picture()).unwrap();
    let page = document.get_pages()[&1];
    let content = document.add_object(Stream::new(Dictionary::new(), content.to_vec()));
    let dictionary = document
        .get_object_mut(page)
        .unwrap()
        .as_dict_mut()
        .unwrap();
    dictionary.set("Contents", content);
    dictionary.set("MediaBox", vec![0.into(), 0.into(), 300.into(), 300.into()]);
    if tagged {
        dictionary.set("StructParents", 0);
        let tree = document.add_object(dictionary! {"Type"=>"StructTreeRoot"});
        let root = document
            .trailer
            .get(b"Root")
            .unwrap()
            .as_reference()
            .unwrap();
        let root = document
            .get_object_mut(root)
            .unwrap()
            .as_dict_mut()
            .unwrap();
        root.set("StructTreeRoot", tree);
        root.set("MarkInfo", dictionary! {"Marked"=>true});
    }
    let mut bytes = vec![];
    document.save_to(&mut bytes).unwrap();
    bytes
}

#[test]
fn additions_to_tagged_pages_are_artifacts_and_keep_the_structure() {
    let bytes = page_with(b"/P <</MCID 0>> BDC 1 0 0 rg 9 9 20 20 re f EMC", true);
    let mut document = PdfDocument::from_bytes(&bytes, None).unwrap();
    for (kind, answer) in add_all(&mut document, 1) {
        assert_eq!(answer, "ok", "{kind}");
    }
    let saved = Document::load_mem(&document.verified_bytes().unwrap()).unwrap();
    assert!(saved.catalog().unwrap().has(b"StructTreeRoot"));
    let content = saved
        .get_and_decode_page_content(saved.get_pages()[&1])
        .unwrap();
    let (mut marks, mut draws) = (vec![], 0);
    for operation in &content.operations {
        match operation.operator.as_str() {
            "BMC" | "BDC" => marks.push(operation.operands[0].as_name().unwrap().to_vec()),
            "EMC" => {
                marks.pop().unwrap();
            }
            "Do" => {
                assert_eq!(marks, [b"Artifact".to_vec()]);
                draws += 1;
            }
            _ => {}
        }
    }
    assert_eq!((draws, marks.len()), (3, 0));
}

#[test]
fn states_the_page_leaves_open_are_closed_before_the_addition() {
    let source = b"q 0.5 0 0 0.5 0 0 cm q /Span BMC BT 1 0 0 1 5 5 Tm";
    let mut document = PdfDocument::from_bytes(&page_with(source, false), None).unwrap();
    for (kind, answer) in add_all(&mut document, 1) {
        assert_eq!(answer, "ok", "{kind}");
    }
    let text = document.page_text(1).unwrap();
    let added = text
        .blocks
        .iter()
        .find(|block| block.text().contains("42"))
        .unwrap();
    // Outside the halved coordinates of the page.
    assert!((added.lines[0].quad[0][0] - 30.0).abs() < 1.0);
    assert!((added.size - 9.0).abs() < 0.01);
}

/// Set `PDF_TEXT_CORPUS` to a list of files, and `PDF_TEXT_OUT` to keep the results.
#[test]
#[ignore = "reads PDF files installed on this computer"]
fn real_files_take_additions() {
    let list = std::fs::read_to_string(std::env::var("PDF_TEXT_CORPUS").unwrap()).unwrap();
    let out = std::env::var("PDF_TEXT_OUT").ok();
    let paths: Vec<&str> = list.lines().collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results = std::sync::Mutex::new(std::collections::BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().unwrap().get() {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(path) = paths.get(index) else { break };
                    let bytes = std::fs::read(path).unwrap();
                    let Ok(mut document) = PdfDocument::from_bytes(&bytes, None) else {
                        continue;
                    };
                    if document
                        .info()
                        .is_ok_and(|info| info.encrypted || info.signature_fields > 0)
                    {
                        continue;
                    }
                    let mut answers = add_all(&mut document, 1);
                    if answers[0].1 == "ok" {
                        let found = document.page_text(1).is_ok_and(|text| {
                            text.blocks.iter().any(|b| b.text().contains("Zugefügt 42"))
                        });
                        answers.push(("reread", if found { "ok" } else { "not found" }.into()));
                    }
                    if let Some(out) = &out {
                        let name = format!("{out}/{index:04}.pdf");
                        std::fs::write(name, document.verified_bytes().unwrap()).unwrap();
                    }
                    let mut results = results.lock().unwrap();
                    for answer in answers {
                        let entry = results.entry(answer).or_insert((0, *path));
                        entry.0 += 1;
                    }
                }
            });
        }
    });
    for ((kind, message), (count, example)) in results.into_inner().unwrap() {
        println!("{kind:8} {count:5} {message}  {example}");
    }
}
