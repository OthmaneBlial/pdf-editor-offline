#![allow(clippy::unwrap_used)]
use super::reader::PageContent;
use super::*;
use crate::PdfDocument;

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
