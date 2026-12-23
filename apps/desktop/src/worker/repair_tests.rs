#![allow(clippy::unwrap_used)]
use super::*;

const LETTER: &[u8] = include_bytes!("../../../../examples/sample_pdfs/letter.pdf");

/// A damaged file opens as unsaved work, is rendered, and is saved as an intact copy.
#[test]
fn a_damaged_file_is_repaired_when_it_opens() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("damaged.pdf");
    let damaged = &LETTER[..LETTER.len() - 60];
    std::fs::write(&input, damaged).unwrap();
    let mut journal = Journal::open(temp.path().join("journal")).unwrap();
    let mut documents = HashMap::new();
    let mut run = |command| process_with_journal(&mut documents, command, Some(&mut journal));
    let Event::Loaded { status, .. } = run(Command::Load {
        id: 1,
        path: input.clone(),
    })
    .unwrap() else {
        panic!("not loaded");
    };
    assert!(status.dirty && status.info.repaired);
    let output = temp.path().join("whole.pdf");
    run(Command::Save {
        id: 1,
        path: output.clone(),
    })
    .unwrap();
    let saved = pdf_core::PdfDocument::open(&output, None).unwrap();
    assert!(!saved.info().unwrap().repaired);
    assert!(saved.extract_text(&[1]).unwrap().contains("Alex Morgan"));
    assert_eq!(std::fs::read(input).unwrap(), damaged);
}
