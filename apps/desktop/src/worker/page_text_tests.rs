#![allow(clippy::unwrap_used)]
use super::*;
use pdf_core::{PageTextEdit, TextEdit, TextReplacement};

#[test]
fn page_text_edits_keep_history_journal_and_the_original_file() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("original.pdf");
    let source = include_bytes!("../../../../examples/sample_pdfs/demo-basic.pdf");
    std::fs::write(&input, source).unwrap();
    let mut journal = Journal::open(temp.path().join("journal")).unwrap();
    let mut documents = HashMap::new();
    let load = Command::Load {
        id: 1,
        path: input.clone(),
    };
    process_with_journal(&mut documents, load, Some(&mut journal)).unwrap();
    let read = |documents: &HashMap<u64, WorkingDocument>, revision, page| {
        let key = TextKey {
            tab: 1,
            revision,
            page,
        };
        match view(documents, Job::Blocks(key))? {
            Event::Blocks { text, .. } => Ok(text),
            _ => Err(String::from("another event")),
        }
    };
    let text = read(&documents, 0, 0).unwrap();
    assert!(read(&documents, 1, 0).is_err() && read(&documents, 0, 999).is_err());
    let old = text.blocks[0].text();
    let edit = |revision, digest, page| Command::Edit {
        id: 1,
        edit: Edit::PageText {
            revision,
            edit: PageTextEdit {
                page,
                digest,
                edits: vec![TextEdit {
                    block: 0,
                    expected: old.clone(),
                    text: "New words".into(),
                    ..Default::default()
                }],
            },
        },
    };
    let before = documents[&1].current.bytes.clone();
    for wrong in [
        edit(3, text.digest, 1),
        edit(0, [0; 32], 1),
        edit(0, text.digest, 0),
        edit(0, text.digest, 99),
    ] {
        assert!(process_with_journal(&mut documents, wrong, Some(&mut journal)).is_err());
        assert_eq!(documents[&1].current.bytes, before);
        assert!(documents[&1].undo.is_empty());
    }
    let event =
        process_with_journal(&mut documents, edit(0, text.digest, 1), Some(&mut journal)).unwrap();
    let Event::Updated {
        status,
        selected_page: None,
        ..
    } = event
    else {
        panic!("the view should stay where it is");
    };
    assert!(status.dirty && status.can_undo);
    assert_eq!(
        read(&documents, 1, 0).unwrap().blocks[0].text(),
        "New words"
    );
    let recovered = journal.recover().unwrap();
    assert_eq!(recovered[0].current.bytes, documents[&1].current.bytes);

    let replace = |revision, find: &str| Command::Edit {
        id: 1,
        edit: Edit::ReplaceText {
            revision,
            request: TextReplacement {
                find: find.into(),
                replace: "old letters".into(),
                ..Default::default()
            },
        },
    };
    assert!(process_with_journal(&mut documents, replace(0, "new"), Some(&mut journal)).is_err());
    let nothing = process_with_journal(
        &mut documents,
        replace(1, "absent text"),
        Some(&mut journal),
    );
    let Event::TextReplaced { status, report, .. } = nothing.unwrap() else {
        panic!("replacement report");
    };
    assert_eq!((status.revision, report.replaced), (1, 0));
    let event = process_with_journal(&mut documents, replace(1, "new words"), Some(&mut journal));
    let Event::TextReplaced { status, report, .. } = event.unwrap() else {
        panic!("replacement report");
    };
    assert_eq!((status.revision, report.replaced), (2, 1));

    let output = temp.path().join("saved.pdf");
    let save = Command::Save {
        id: 1,
        path: output.clone(),
    };
    process_with_journal(&mut documents, save, Some(&mut journal)).unwrap();
    let saved = pdf_core::PdfDocument::open(&output, None).unwrap();
    assert_eq!(saved.page_text(1).unwrap().blocks[0].text(), "old letters");
    assert_eq!(std::fs::read(&input).unwrap(), source);
    for _ in 0..2 {
        let undo = Command::Edit {
            id: 1,
            edit: Edit::Undo,
        };
        process_with_journal(&mut documents, undo, Some(&mut journal)).unwrap();
    }
    assert_eq!(documents[&1].current.bytes, before);
}
