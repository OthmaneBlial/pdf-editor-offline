#![allow(clippy::unwrap_used)]
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn cli(args: &[&str], secret: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pdf-editor-offline"))
        .args(args)
        .args(secret.map(|_| "--password-stdin"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input
        .write_all(secret.unwrap_or_default().as_bytes())
        .unwrap();
    drop(input);
    child.wait_with_output().unwrap()
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/pdfs")
        .join(name)
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn a_password_is_added_and_removed_without_changing_the_document() {
    let place = tempfile::tempdir().unwrap();
    let input = fixture("bookmarks.pdf");
    let locked = place.path().join("locked.pdf");
    let open = place.path().join("open.pdf");
    let arguments = ["protect", text(&input), "-o", text(&locked), "--no-changes"];
    // No password, and limits without an owner password.
    assert!(!cli(&arguments, None).status.success());
    assert!(!cli(&arguments, Some("reader\n")).status.success());
    assert!(!locked.exists());
    let done = cli(&arguments, Some("reader\nowner\n"));
    assert!(done.status.success(), "{done:?}");
    assert!(!String::from_utf8_lossy(&done.stdout).contains("reader"));
    let bytes = std::fs::read(&locked).unwrap();
    assert!(!cli(&arguments, Some("reader\nowner\n")).status.success());
    assert_eq!(std::fs::read(&locked).unwrap(), bytes, "never replaced");

    let arguments = ["unprotect", text(&locked), "-o", text(&open)];
    for wrong in ["reader", "other"] {
        assert!(!cli(&arguments, Some(wrong)).status.success());
        assert!(!open.exists());
    }
    assert!(cli(&arguments, Some("owner")).status.success());
    let before = pdf_core::PdfDocument::open(&input, None).unwrap();
    let after = pdf_core::PdfDocument::open(&open, None).unwrap();
    assert_eq!(
        before.extract_text(&[1, 2, 3]).unwrap(),
        after.extract_text(&[1, 2, 3]).unwrap()
    );
}

#[test]
fn pages_become_pictures_with_the_wanted_size() {
    let place = tempfile::tempdir().unwrap();
    let folder = place.path().join("pages");
    let input = fixture("bookmarks.pdf");
    for (format, first) in [("png", &b"\x89PNG"[..]), ("jpeg", &b"\xff\xd8\xff"[..])] {
        let arguments = [
            "export-pages",
            text(&input),
            "--pages",
            "1,3",
            "--dpi",
            "36",
            "--format",
            format,
            "--output-dir",
            text(&folder),
        ];
        assert!(cli(&arguments, None).status.success());
        assert!(!cli(&arguments, None).status.success(), "folder exists");
        let mut names = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        names.sort();
        assert_eq!(names.len(), 2);
        assert!(std::fs::read(&names[1]).unwrap().starts_with(first));
        std::fs::rename(&folder, place.path().join(format)).unwrap();
    }
    for wrong in [["--dpi", "35"], ["--dpi", "601"], ["--quality", "0"]] {
        let mut arguments = vec!["export-pages", text(&input), "--output-dir", text(&folder)];
        arguments.extend(wrong);
        assert!(!cli(&arguments, None).status.success());
        assert!(!folder.exists());
    }
}

#[test]
fn pictures_put_into_a_pdf_come_out_with_the_same_pixels() {
    let place = tempfile::tempdir().unwrap();
    let (width, height) = (31u32, 17u32);
    let mut paths = Vec::new();
    let mut pictures = Vec::new();
    for shift in [0u32, 90] {
        let pixels = (0..width * height)
            .flat_map(|at| [at * 7 + shift, at * 3, at + shift].map(|value| value as u8))
            .collect::<Vec<_>>();
        let path = place.path().join(format!("{shift}.png"));
        let mut encoder = png::Encoder::new(std::fs::File::create(&path).unwrap(), width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
        paths.push(path);
        pictures.push(pixels);
    }
    let pdf = place.path().join("pictures.pdf");
    let folder = place.path().join("out");
    // The first picture twice: it must come out once.
    let made = cli(
        &[
            "images-to-pdf",
            text(&paths[0]),
            text(&paths[1]),
            text(&paths[0]),
            "-o",
            text(&pdf),
        ],
        None,
    );
    assert!(made.status.success(), "{made:?}");
    let arguments = ["extract-images", text(&pdf), "--output-dir", text(&folder)];
    assert!(cli(&arguments, None).status.success());
    let mut names = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names.len(), 2);
    for (name, pixels) in names.iter().zip(&pictures) {
        let file = std::io::BufReader::new(std::fs::File::open(name).unwrap());
        let mut reader = png::Decoder::new(file).read_info().unwrap();
        let mut found = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut found).unwrap();
        assert_eq!((frame.width, frame.height), (width, height));
        assert_eq!(&found, pixels);
    }
}

#[test]
fn text_is_saved_as_markdown_or_plain_text() {
    let place = tempfile::tempdir().unwrap();
    let input = fixture("bookmarks.pdf");
    for format in ["markdown", "plain"] {
        let output = place.path().join(format);
        let arguments = [
            "export-text",
            text(&input),
            "--format",
            format,
            "--pages",
            "2-3",
            "-o",
            text(&output),
        ];
        assert!(cli(&arguments, None).status.success());
        let saved = std::fs::read_to_string(&output).unwrap();
        assert!(saved.contains("Synthetic chapter 2\n\nSynthetic chapter 3\n"));
        assert!(!saved.contains("chapter 1"));
        assert!(!cli(&arguments, None).status.success(), "never replaced");
    }
}

#[test]
fn a_watermark_goes_on_the_chosen_pages() {
    let place = tempfile::tempdir().unwrap();
    let output = place.path().join("draft.pdf");
    let input = fixture("bookmarks.pdf");
    let mut arguments = vec!["watermark", text(&input), "-o", text(&output)];
    arguments.extend(["--text", "DRAFT\\ncopy", "--pages", "2", "--angle", "-30"]);
    let done = cli(&arguments, None);
    assert!(done.status.success(), "{done:?}");
    let saved = pdf_core::PdfDocument::open(&output, None).unwrap();
    assert!(!saved.extract_text(&[1, 3]).unwrap().contains("DRAFT"));
    assert!(saved.extract_text(&[2]).unwrap().contains("DRAFT"));
    arguments.extend(["--opacity", "0"]);
    assert!(!cli(&arguments, None).status.success());
}

#[test]
fn a_flat_form_has_no_fields() {
    let place = tempfile::tempdir().unwrap();
    let output = place.path().join("flat.pdf");
    let input = fixture("forms.pdf");
    let arguments = ["flatten", text(&input), "-o", text(&output)];
    let done = cli(&arguments, None);
    assert!(done.status.success(), "{done:?}");
    let saved = pdf_core::PdfDocument::open(&output, None).unwrap();
    assert!(saved.list_form_fields().unwrap().is_empty());
}

#[test]
fn redaction_by_area_and_by_words_leaves_nothing_behind() {
    let place = tempfile::tempdir().unwrap();
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/pdfs/bookmarks.pdf"
    );
    let text = |path: &std::path::Path| {
        let bytes = std::fs::read(path).unwrap();
        pdf_render::page_layout(&bytes, 0).unwrap().text()
    };
    let word = text(input.as_ref())
        .split_whitespace()
        .find(|word| word.len() > 3)
        .unwrap()
        .to_owned();
    let output = place.path().join("redacted.pdf");
    let run = |arguments: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_pdf-editor-offline"))
            .args(["redact-areas", input, "-o"])
            .arg(&output)
            .args(arguments)
            .output()
            .unwrap()
    };
    for wrong in [
        &["--find", "not in this file"][..],
        &["--area", "1:10,10,10,10"],
        &["--area", "99:10,10,20,20"],
        &["--area", "10,10,20,20"],
        &[],
    ] {
        assert!(!run(wrong).status.success(), "{wrong:?}");
        assert!(!output.exists());
    }
    let done = run(&["--find", &word, "--area", "2:10,10,50,50", "--dpi", "100"]);
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&done.stdout).unwrap();
    assert!(report["found"].as_u64().unwrap() > 0);
    assert!(!text(&output).contains(&word));
}

/// A program that speaks like Tesseract and always sees the same two words.
#[cfg(unix)]
#[test]
fn a_scan_is_read_with_the_installed_program() {
    use std::os::unix::fs::PermissionsExt;
    let place = tempfile::tempdir().unwrap();
    let program = place.path().join("tesseract");
    let script = r#"#!/bin/sh
if [ "$1" = --list-langs ]; then printf 'List (1):\neng\n'; exit; fi
cat > /dev/null
printf 'head\n5\t1\t1\t1\t1\t1\t300\t300\t200\t50\t95\tRecognizable\n5\t1\t1\t1\t1\t2\t520\t300\t200\t50\t95\thandwriting\n'
"#;
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/pdfs/image-scan.pdf"
    );
    let output = place.path().join("read.pdf");
    let run = |input: &std::path::Path, output: &std::path::Path, extra: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_pdf-editor-offline"))
            .env("PATH", place.path())
            .args(["--json", "ocr"])
            .arg(input)
            .arg("-o")
            .arg(output)
            .args(extra)
            .output()
            .unwrap()
    };
    let refused = run(input.as_ref(), &output, &["--languages", "xyz"]);
    assert_eq!(refused.status.code(), Some(4));
    let done = run(input.as_ref(), &output, &[]);
    let report: serde_json::Value = serde_json::from_slice(&done.stdout).unwrap();
    assert_eq!(report["ok"], true, "{report}");
    assert_eq!(report["data"]["words"], 2);
    let bytes = std::fs::read(&output).unwrap();
    let text = pdf_render::page_layout(&bytes, 0).unwrap().text();
    assert_eq!(text.trim(), "Recognizable handwriting");
    // Existing files stay, and pages with text are left alone.
    assert!(!run(input.as_ref(), &output, &[]).status.success());
    let again = run(&output, &place.path().join("again.pdf"), &[]);
    let report: serde_json::Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(report["ok"], false);
    assert!(!place.path().join("again.pdf").exists());
}
