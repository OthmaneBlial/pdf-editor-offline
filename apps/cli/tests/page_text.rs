#![allow(clippy::unwrap_used)]
use serde_json::Value;
use std::path::Path;
use std::process::Command;

fn run(args: &[&str]) -> (Option<i32>, Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_pdf-editor-offline"))
        .args(args)
        .arg("--json")
        .output()
        .unwrap();
    let report = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    (output.status.code(), report)
}

fn sample(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/sample_pdfs");
    path.join(name).to_str().unwrap().into()
}

fn words(file: &str) -> String {
    let (code, report) = run(&["list-text", file, "--page", "1"]);
    assert_eq!(code, Some(0));
    let blocks = report["data"]["blocks"].as_array().unwrap();
    let lines = blocks
        .iter()
        .flat_map(|block| block["lines"].as_array().unwrap())
        .map(|line| line["text"].as_str().unwrap().to_owned());
    lines.collect::<Vec<_>>().join("\n")
}

#[test]
fn text_is_listed_edited_and_replaced_in_a_new_file() {
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let input = sample("demo-basic.pdf");
    let before = std::fs::read(&input).unwrap();
    let text = words(&input);
    let word = text
        .split_whitespace()
        .find(|word| word.len() > 4 && text.matches(word).count() == 1)
        .unwrap()
        .to_owned();

    let output = file("edited.pdf");
    let edit = |extra: &[&str]| {
        let mut args = vec!["edit-text", &input, "--page", "1", "--find", &word];
        args.extend(extra);
        args.extend(["-o", &output]);
        run(&args)
    };
    let (code, _) = edit(&["--replace", "Žluťoučký", "--dry-run"]);
    assert_eq!(code, Some(0));
    assert!(!Path::new(&output).exists());
    assert_eq!(edit(&["--color", "blue"]).0, Some(2));
    assert_eq!(edit(&["--delete", "--size", "9"]).0, Some(2));
    let (code, report) = edit(&[
        "--replace",
        "Žluťoučký",
        "--color",
        "#ff0000",
        "--bold",
        "true",
    ]);
    assert_eq!(code, Some(0), "{report}");
    assert!(words(&output).contains("Žluťoučký"));
    // An existing file is never overwritten.
    assert_ne!(edit(&["--replace", "Other"]).0, Some(0));
    assert_eq!(std::fs::read(&input).unwrap(), before);

    let again = file("again.pdf");
    let replace = |find: &str, output: &str| {
        run(&[
            "replace-text",
            &file("edited.pdf"),
            "--find",
            find,
            "--replace",
            &word,
            "-o",
            output,
        ])
    };
    let (code, report) = replace("žluťoučký", &again);
    assert_eq!(code, Some(0), "{report}");
    assert_eq!(report["data"]["report"]["replaced"], 1);
    assert!(words(&again).contains(&word));
    assert_eq!(replace("not in this file", &file("none.pdf")).0, Some(4));
    assert!(!Path::new(&file("none.pdf")).exists());
}
