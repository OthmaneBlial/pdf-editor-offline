#![allow(clippy::unwrap_used)]

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use pdf_convert::{Shrink, shrink_pictures};
use pdf_core::PdfDocument;

/// A soft, photo-like picture.
fn photo(width: u32, height: u32, channels: usize) -> Vec<u8> {
    let mut noise = 7u32;
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let grain = noise >> 28;
            [
                x * 200 / width + grain,
                y * 200 / height + grain,
                90 + grain,
            ]
            .map(|value| value as u8)
            .into_iter()
            .take(channels)
        })
        .collect()
}

/// One page of 200 by 200 points per picture, each picture filling its page.
fn document(pictures: Vec<(Dictionary, Vec<u8>)>) -> Vec<u8> {
    let mut pdf = Document::with_version("1.7");
    let pages = pdf.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    for (mut dict, data) in pictures {
        dict.set("Type", "XObject");
        dict.set("Subtype", "Image");
        let picture = pdf.add_object(Stream::new(dict, data));
        let content = pdf.add_object(Stream::new(
            dictionary! {},
            b"q 200 0 0 200 0 0 cm /P Do Q".to_vec(),
        ));
        let page = pdf.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => content,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "P" => picture } },
        });
        kids.push(page.into());
    }
    let count = kids.len() as i64;
    pdf.objects.insert(
        pages,
        dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
    );
    let root = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    pdf.trailer.set("Root", root);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

fn picture(width: u32, height: u32, space: &str) -> Dictionary {
    dictionary! {
        "Width" => i64::from(width), "Height" => i64::from(height),
        "ColorSpace" => space, "BitsPerComponent" => 8,
    }
}

fn stored(bytes: &[u8]) -> Vec<(i64, i64, bool, usize)> {
    let pdf = Document::load_mem(bytes).unwrap();
    pdf.get_pages()
        .values()
        .map(|page| {
            let page = pdf.get_dictionary(*page).unwrap();
            let resources = page.get(b"Resources").unwrap().as_dict().unwrap();
            let pictures = resources.get(b"XObject").unwrap().as_dict().unwrap();
            let id = pictures.get(b"P").unwrap().as_reference().unwrap();
            let stream = pdf.get_object(id).unwrap().as_stream().unwrap();
            let get = |key: &[u8]| stream.dict.get(key).unwrap().as_i64().unwrap();
            let jpeg =
                stream.dict.get(b"Filter").and_then(Object::as_name).ok() == Some(b"DCTDecode");
            (get(b"Width"), get(b"Height"), jpeg, stream.content.len())
        })
        .collect()
}

fn shrink(bytes: &[u8], quality: u8, dpi: Option<u16>) -> (Vec<u8>, pdf_convert::ShrinkReport) {
    let mut document = PdfDocument::from_bytes(bytes, None).unwrap();
    let report = shrink_pictures(&mut document, bytes, Shrink { quality, dpi }).unwrap();
    (document.verified_bytes().unwrap(), report)
}

/// Mean difference of the drawn page, from 0 to 255.
fn difference(before: &[u8], after: &[u8], page: usize) -> f64 {
    let before = pdf_render::render_page(before, page, 1.0).unwrap();
    let after = pdf_render::render_page(after, page, 1.0).unwrap();
    assert_eq!(before.rgba.len(), after.rgba.len());
    let total: u64 = before
        .rgba
        .iter()
        .zip(&after.rgba)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    total as f64 / before.rgba.len() as f64
}

#[test]
fn photos_shrink_and_look_the_same() {
    let source = document(vec![
        (picture(800, 800, "DeviceRGB"), photo(800, 800, 3)),
        (picture(800, 800, "DeviceGray"), photo(800, 800, 1)),
    ]);
    let (fine, report) = shrink(&source, 80, None);
    assert_eq!((report.pictures, report.changed), (2, 2));
    assert!(report.after * 4 < report.before, "{report:?}");
    for (width, height, jpeg, _) in stored(&fine) {
        assert_eq!((width, height, jpeg), (800, 800, true));
    }
    // 800 dots over 200 points are 288 dpi.
    let (coarse, _) = shrink(&source, 80, Some(144));
    for (width, height, jpeg, _) in stored(&coarse) {
        assert_eq!((width, height, jpeg), (400, 400, true));
    }
    let (rough, _) = shrink(&source, 30, Some(144));
    assert!(fine.len() < source.len() / 3);
    assert!(coarse.len() < fine.len());
    assert!(rough.len() < coarse.len());
    for page in [0, 1] {
        assert!(difference(&source, &fine, page) < 3.0);
        assert!(difference(&source, &coarse, page) < 4.0);
    }
    // A second pass has nothing left to win.
    let (again, report) = shrink(&coarse, 80, Some(144));
    assert_eq!(report.changed, 0);
    assert_eq!(stored(&again), stored(&coarse));
}

#[test]
fn pictures_that_need_exact_colors_stay() {
    let mut keyed = picture(100, 100, "DeviceRGB");
    keyed.set("Mask", vec![Object::from(0); 6]);
    let mut inverted = picture(100, 100, "DeviceGray");
    inverted.set("Decode", vec![Object::from(1), 0.into()]);
    let mut stencil = dictionary! { "Width" => 100, "Height" => 100, "ImageMask" => true };
    stencil.set("BitsPerComponent", 1);
    let source = document(vec![
        (keyed, photo(100, 100, 3)),
        (inverted, photo(100, 100, 1)),
        (picture(100, 100, "DeviceCMYK"), vec![90; 40_000]),
        (stencil, vec![0xA5; 1300]),
        // An icon, and a picture with less data than it promises.
        (picture(16, 16, "DeviceRGB"), photo(16, 16, 3)),
        (picture(100, 100, "DeviceRGB"), vec![1; 500]),
    ]);
    let (result, report) = shrink(&source, 30, Some(36));
    assert_eq!((report.pictures, report.changed), (2, 0));
    assert_eq!(stored(&result), stored(&source));
}

#[test]
fn a_transparent_picture_keeps_its_mask() {
    let source = document(vec![(picture(400, 400, "DeviceRGB"), photo(400, 400, 3))]);
    let mut pdf = Document::load_mem(&source).unwrap();
    let mask = (0..160_000).map(|at| if at % 400 < 200 { 0 } else { 255 });
    let mut dict = picture(400, 400, "DeviceGray");
    dict.set("Subtype", "Image");
    let mask = pdf.add_object(Stream::new(dict, mask.collect()));
    for object in pdf.objects.values_mut() {
        if let Ok(stream) = object.as_stream_mut()
            && stream
                .dict
                .get(b"ColorSpace")
                .and_then(Object::as_name)
                .ok()
                == Some(b"DeviceRGB")
        {
            stream.dict.set("SMask", mask);
        }
    }
    let mut source = Vec::new();
    pdf.save_to(&mut source).unwrap();
    let (result, report) = shrink(&source, 70, Some(72));
    assert_eq!((report.pictures, report.changed), (1, 1));
    assert_eq!(stored(&result)[0].0, 200);
    assert!(difference(&source, &result, 0) < 4.0);
    let kept = Document::load_mem(&result).unwrap();
    let kept = kept.get_object(mask).unwrap().as_stream().unwrap();
    assert_eq!(kept.dict.get(b"Width").unwrap().as_i64().unwrap(), 400);
}

#[test]
fn wrong_settings_and_signed_files_are_refused() {
    let source = document(vec![(picture(64, 64, "DeviceRGB"), photo(64, 64, 3))]);
    let mut pdf = PdfDocument::from_bytes(&source, None).unwrap();
    for (quality, dpi) in [(0, None), (101, None), (80, Some(10)), (80, Some(5000))] {
        assert!(shrink_pictures(&mut pdf, &source, Shrink { quality, dpi }).is_err());
    }
    let signed = include_bytes!("../../../tests/fixtures/pdfs/signed.pdf");
    let mut pdf = PdfDocument::from_bytes(signed, None).unwrap();
    let options = Shrink {
        quality: 80,
        dpi: None,
    };
    assert!(shrink_pictures(&mut pdf, signed, options).is_err());
}

#[test]
fn photos_that_are_jpegs_already_shrink_too() {
    let rgba: Vec<u8> = photo(800, 800, 3)
        .chunks(3)
        .flat_map(|dot| [dot[0], dot[1], dot[2], 255])
        .collect();
    let format = pdf_convert::PictureFormat::Jpeg(95);
    let jpeg = pdf_convert::encode_picture(&rgba, 800, 800, format, Some(288)).unwrap();
    // As this program writes it: with an explicit color transform.
    let ours = pdf_convert::images_to_pdf(&[&jpeg]).unwrap();
    let ours = ours.document.verified_bytes().unwrap();
    let mut dict = picture(800, 800, "DeviceRGB");
    dict.set("Filter", vec![Object::from("DCTDecode")]);
    let other = document(vec![(dict.clone(), jpeg.clone())]);
    for (source, dpi) in [(ours, 36), (other, 144)] {
        let (result, report) = shrink(&source, 60, Some(dpi));
        assert_eq!((report.pictures, report.changed), (1, 1));
        assert!(result.len() * 2 < source.len());
        assert!(difference(&source, &result, 0) < 4.0);
    }
    // Contradicting colors are left to the reader.
    dict.set("DecodeParms", dictionary! { "ColorTransform" => 0 });
    let (_, report) = shrink(&document(vec![(dict, jpeg)]), 60, Some(144));
    assert_eq!((report.pictures, report.changed), (1, 0));
}
