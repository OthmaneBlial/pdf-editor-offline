//! Fields without a usable appearance: drawn from what the document says about them.
#![allow(clippy::unwrap_used)]
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use pdf_core::{ButtonChange, ButtonSelection, ChoiceChange, FormValue, PdfDocument, TextChange};

const PLEX: &[u8] =
    include_bytes!("../../../apps/desktop/assets/fonts/ibm-plex/IBMPlexSans-Regular.ttf");

fn text(value: &str) -> Object {
    Object::string_literal(value)
}

/// A form as other programs write them: widgets with a frame and nothing drawn inside.
fn form(fields: Vec<Dictionary>, extra: Dictionary) -> (Vec<u8>, Vec<ObjectId>) {
    let mut document = Document::with_version("1.7");
    let pages = document.new_object_id();
    let content = document.add_object(Stream::new(Dictionary::new(), vec![]));
    let mut ids = Vec::new();
    for mut field in fields {
        field.set("Type", "Annot");
        field.set("Subtype", "Widget");
        ids.push(document.add_object(field));
    }
    let list: Vec<Object> = ids.iter().map(|id| (*id).into()).collect();
    let page = document.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages, "Contents" => content,
        "MediaBox" => vec![0.into(), 0.into(), 400.into(), 400.into()],
        "Annots" => list.clone(),
    });
    document.objects.insert(
        pages,
        dictionary! {"Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1}.into(),
    );
    let mut form = dictionary! {
        "Fields" => list, "NeedAppearances" => true, "DA" => text("/Helv 0 Tf 0 g"),
    };
    form.extend(&extra);
    let root = document.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => pages, "AcroForm" => form,
        "OpenAction" => dictionary! {"S" => "JavaScript", "JS" => text("app.alert(1)")},
    });
    document.trailer.set("Root", root);
    let mut output = Vec::new();
    document.save_to(&mut output).unwrap();
    (output, ids)
}

fn field(kind: &str, name: &str, rect: [i64; 4]) -> Dictionary {
    dictionary! {
        "FT" => kind, "T" => text(name), "F" => 4,
        "Rect" => rect.map(Object::from).to_vec(),
        "MK" => dictionary! {
            "BC" => vec![1.into(), 0.into(), 0.into()], "BG" => vec![0.9.into()],
        },
    }
}

fn change(name: &str, value: &str) -> TextChange {
    TextChange {
        name: name.into(),
        value: value.into(),
    }
}

/// Bounds of the dark letters in page points, from the top left corner.
fn ink(bytes: &[u8], area: [usize; 4]) -> Option<[usize; 4]> {
    let raster = pdf_render::render_page(bytes, 0, 1.0).unwrap();
    let mut bounds: Option<[usize; 4]> = None;
    for y in area[1]..area[3] {
        for x in area[0]..area[2] {
            let pixel = &raster.rgba[(y * raster.width as usize + x) * 4..][..3];
            if pixel.iter().all(|value| *value < 120) {
                let old = bounds.unwrap_or([x, y, x, y]);
                bounds = Some([old[0].min(x), old[1].min(y), old[2].max(x), old[3].max(y)]);
            }
        }
    }
    bounds
}

fn reopened(pdf: &PdfDocument) -> (Vec<u8>, PdfDocument) {
    let bytes = pdf.verified_bytes().unwrap();
    let pdf = PdfDocument::from_bytes(&bytes, None).unwrap();
    (bytes, pdf)
}

#[test]
fn a_field_without_a_picture_gets_its_frame_and_its_text() {
    let (source, _) = form(
        vec![field("Tx", "city", [50, 300, 250, 324])],
        Dictionary::new(),
    );
    let mut pdf = PdfDocument::from_bytes(&source, None).unwrap();
    let listed = pdf.list_form_fields().unwrap().remove(0);
    assert!(listed.writable_text, "{:?}", listed.text_refusal_reason);
    pdf.fill_text(&[change("city", "Évora, São Paulo")], PLEX)
        .unwrap();
    let (saved, again) = reopened(&pdf);
    assert!(
        again
            .extract_text(&[1])
            .unwrap()
            .contains("Évora, São Paulo")
    );
    let raster = pdf_render::render_page(&saved, 0, 1.0).unwrap();
    let at = |x: usize, y: usize| {
        let start = (y * 400 + x) * 4;
        [raster.rgba[start], raster.rgba[start + 1]]
    };
    assert!(at(50, 88)[0] > 200 && at(50, 88)[1] < 90, "red border");
    assert!((220..240).contains(&at(240, 88)[0]), "grey background");
    let ink = ink(&saved, [50, 76, 250, 100]).unwrap();
    assert!(ink[0] < 58 && ink[1] >= 77 && ink[3] <= 98, "{ink:?}");
    // The same field, filled again and then emptied.
    let mut pdf = again;
    pdf.fill_text(&[change("city", "Porto")], PLEX).unwrap();
    let (_, mut pdf) = reopened(&pdf);
    let text = pdf.extract_text(&[1]).unwrap();
    assert!(text.contains("Porto") && !text.contains("Paulo"), "{text}");
    pdf.fill_text(&[change("city", "")], PLEX).unwrap();
    assert!(!pdf.extract_text(&[1]).unwrap().contains("Porto"));
}

#[test]
fn text_stays_inside_turned_fields() {
    for turn in [0, 90, 180, 270] {
        let rect = if turn % 180 == 0 {
            [100, 200, 300, 220]
        } else {
            [100, 100, 120, 300]
        };
        let mut entry = field("Tx", "turned", rect);
        entry.set("MK", dictionary! {"R" => turn, "BG" => vec![0.9.into()]});
        let (source, _) = form(vec![entry], Dictionary::new());
        let mut pdf = PdfDocument::from_bytes(&source, None).unwrap();
        pdf.fill_text(&[change("turned", "Hello")], PLEX).unwrap();
        let (saved, _) = reopened(&pdf);
        let all = ink(&saved, [0, 0, 400, 400]).unwrap();
        let [left, top, right, bottom] = all;
        let area = [rect[0], 400 - rect[3], rect[2], 400 - rect[1]].map(|v| v as usize);
        assert!(
            left >= area[0] && top >= area[1] && right < area[2] && bottom < area[3],
            "{turn}: {all:?} outside {area:?}"
        );
        // Reading starts at the side the turn asks for.
        let near = match turn {
            0 => left - area[0],
            90 => area[3] - bottom,
            180 => area[2] - right,
            _ => top - area[1],
        };
        assert!(near < 10, "{turn}: {all:?}");
    }
}

#[test]
fn letters_of_a_comb_field_sit_in_their_boxes() {
    for (align, first) in [(0, 0), (1, 3), (2, 6)] {
        let mut entry = field("Tx", "code", [100, 200, 300, 220]);
        entry.set("Ff", 1 << 24);
        entry.set("MaxLen", 10);
        entry.set("Q", align);
        let (source, _) = form(vec![entry], Dictionary::new());
        let mut pdf = PdfDocument::from_bytes(&source, None).unwrap();
        assert!(
            pdf.fill_text(&[change("code", "12345678901")], PLEX)
                .is_err()
        );
        pdf.fill_text(&[change("code", "7 I\u{e9}")], PLEX).unwrap();
        let (saved, again) = reopened(&pdf);
        assert_eq!(
            again.list_form_fields().unwrap()[0].value,
            FormValue::Text("7 Ié".into())
        );
        for cell in 0..10 {
            // Leave the red lines between the boxes out.
            let left = 100 + cell * 20;
            let found = ink(&saved, [left + 2, 182, left + 18, 198]);
            let filled = [0, 2, 3].contains(&(cell as i64 - first));
            assert_eq!(found.is_some(), filled, "{align}: box {cell}");
            if let Some(found) = found {
                let middle = (found[0] + found[2]) as f64 / 2.0 + 0.5;
                assert!(
                    (middle - left as f64 - 10.0).abs() < 1.6,
                    "{cell}: {found:?}"
                );
            }
        }
    }
}

#[test]
fn a_list_with_free_entry_takes_an_entry_or_an_answer_of_its_own() {
    let mut entry = field("Ch", "country", [50, 300, 250, 324]);
    entry.set("Ff", 1 << 17 | 1 << 18);
    entry.set("Opt", vec![text("France"), text("Maroc")]);
    entry.set("V", text("Maroc"));
    entry.set("I", vec![1.into()]);
    let (source, ids) = form(vec![entry], Dictionary::new());
    let mut pdf = PdfDocument::from_bytes(&source, None).unwrap();
    assert!(pdf.list_form_fields().unwrap()[0].writable_text);
    assert!(pdf.list_choice_fields().unwrap()[0].writable);
    pdf.fill_text(&[change("country", "Portugal")], PLEX)
        .unwrap();
    let (saved, mut pdf) = reopened(&pdf);
    let saved = Document::load_mem(&saved).unwrap();
    assert!(!saved.get_dictionary(ids[0]).unwrap().has(b"I"));
    assert!(pdf.extract_text(&[1]).unwrap().contains("Portugal"));
    assert_eq!(pdf.list_choice_fields().unwrap()[0].selected_indices, None);
    let choice = ChoiceChange {
        name: "country".into(),
        indices: vec![0],
        top_index: None,
    };
    pdf.fill_choice(&[choice], PLEX).unwrap();
    let (_, pdf) = reopened(&pdf);
    let shown = pdf.extract_text(&[1]).unwrap();
    assert!(shown.contains("France") && !shown.contains("Portugal"));
}

#[test]
fn buttons_without_pictures_get_a_mark_when_checked() {
    let (source, ids) = form(
        vec![field("Btn", "agree", [50, 300, 70, 320])],
        Dictionary::new(),
    );
    let mut pdf = PdfDocument::from_bytes(&source, None).unwrap();
    for on in [true, false, true] {
        let selection = if on {
            ButtonSelection::On { widget: ids[0] }
        } else {
            ButtonSelection::Off
        };
        let name = "agree".into();
        pdf.fill_buttons(&[ButtonChange { name, selection }])
            .unwrap();
        let (saved, again) = reopened(&pdf);
        assert_eq!(ink(&saved, [52, 82, 68, 98]).is_some(), on);
        pdf = again;
    }
}

#[test]
fn long_answers_are_written_smaller_and_impossible_ones_refused() {
    let mut fixed = field("Tx", "note", [50, 300, 150, 320]);
    fixed.set("DA", text("/Helv 12 Tf 0 0 1 rg"));
    let (source, _) = form(vec![fixed], Dictionary::new());
    let mut pdf = PdfDocument::from_bytes(&source, None).unwrap();
    pdf.fill_text(&[change("note", "A fairly long answer for it")], PLEX)
        .unwrap();
    let (saved, _) = reopened(&pdf);
    let raster = pdf_render::render_page(&saved, 0, 1.0).unwrap();
    let blue = |pixel: &[u8]| pixel[2] > 150 && pixel[0] < 110;
    assert!(raster.rgba.chunks_exact(4).any(blue), "keeps its color");
    let before = pdf.to_bytes().unwrap();
    assert!(
        pdf.fill_text(&[change("note", &"long ".repeat(60))], PLEX)
            .is_err()
    );
    assert_eq!(pdf.to_bytes().unwrap(), before);
}

#[test]
fn an_unreadable_style_and_formatted_text_do_not_get_in_the_way() {
    for style in [
        "",
        "nonsense (",
        "/F1 -9 Tf 3 g",
        "/F1 9 Tf 0 0 0 1 k 1 0 0 1 2 2 Tm",
    ] {
        let mut entry = field("Tx", "a.b", [50, 300, 250, 324]);
        entry.set("Ff", 1 << 25);
        entry.set("RV", text("<body>Old</body>"));
        entry.set("DA", text(style));
        let (source, ids) = form(vec![entry], Dictionary::new());
        let mut pdf = PdfDocument::from_bytes(&source, None).unwrap();
        pdf.fill_text(&[change("a.b", "New")], PLEX).unwrap();
        let (saved, pdf) = reopened(&pdf);
        assert!(pdf.extract_text(&[1]).unwrap().contains("New"), "{style}");
        let saved = Document::load_mem(&saved).unwrap();
        assert!(!saved.get_dictionary(ids[0]).unwrap().has(b"RV"));
    }
}

#[test]
#[ignore = "needs a list of local PDF files"]
fn real_forms_can_be_filled() {
    let list = std::env::var("PDF_CORPUS").unwrap();
    let (mut forms, mut filled, mut refused) = (0, 0, 0);
    for path in std::fs::read_to_string(list).unwrap().lines() {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let Ok(pdf) = PdfDocument::from_bytes(&bytes, None) else {
            continue;
        };
        let fields = match pdf.list_form_fields() {
            Ok(fields) if fields.is_empty() => continue,
            Ok(fields) => fields,
            Err(error) => {
                println!("{path}: {error}");
                continue;
            }
        };
        forms += 1;
        for field in fields {
            let mut copy = PdfDocument::from_bytes(&bytes, None).unwrap();
            let result = copy.fill_text(&[change(&field.name, "Test 42")], PLEX);
            match result {
                Ok(()) => filled += 1,
                Err(error) => {
                    refused += 1;
                    println!("{path}: {} {:?}: {error}", field.name, field.kind);
                }
            }
        }
    }
    println!("{forms} forms, {filled} fields filled, {refused} refused");
}
