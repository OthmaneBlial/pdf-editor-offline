#![allow(clippy::unwrap_used)]
use pdf_core::{PageText, PageTextEdit, TextEdit, TextReplacement};
use pdf_worker::document::{DocumentResult, Mutation, Operation};
use pdf_worker::{Limits, PayloadKind, Reply, Request};

const SAMPLE: &[u8] = include_bytes!("../../../examples/sample_pdfs/demo-basic.pdf");

fn execute(operation: &Operation, bytes: &[u8]) -> Reply {
    pdf_worker::execute(
        std::path::Path::new(env!("CARGO_BIN_EXE_pdf-editor-offline-worker")),
        &[],
        Request {
            control: serde_json::to_value(operation).unwrap(),
            payload: bytes.to_vec(),
        },
        Limits::default(),
    )
    .unwrap()
}

fn read(bytes: &[u8]) -> PageText {
    let reply = execute(&Operation::PageText { page: 1 }, bytes);
    assert_eq!(reply.kind, PayloadKind::None);
    match serde_json::from_value(reply.control).unwrap() {
        DocumentResult::PageText { text } => text,
        other => panic!("unexpected reply {other:?}"),
    }
}

#[test]
fn a_child_process_reads_edits_and_replaces_page_text() {
    let text = read(SAMPLE);
    let block = &text.blocks[0];
    assert!(block.editable);
    let edit = |digest| Operation::Edit {
        mutation: Mutation::PageText {
            edit: PageTextEdit {
                page: 1,
                digest,
                edits: vec![TextEdit {
                    block: block.id,
                    expected: block.text(),
                    text: "Edited in a child".into(),
                    ..Default::default()
                }],
            },
        },
    };
    let refused = execute(&edit([7; 32]), SAMPLE);
    assert_eq!(refused.control["ok"], false);
    assert!(refused.payload.is_empty());
    let edited = execute(&edit(text.digest), SAMPLE);
    assert_eq!(edited.kind, PayloadKind::Pdf);
    assert_eq!(read(&edited.payload).blocks[0].text(), "Edited in a child");

    let replace = |find: &str| Operation::ReplaceText {
        request: TextReplacement {
            find: find.into(),
            replace: "by a worker".into(),
            ..Default::default()
        },
    };
    let changed = execute(&replace("IN A CHILD"), &edited.payload);
    assert_eq!(changed.kind, PayloadKind::Pdf);
    assert_eq!(
        read(&changed.payload).blocks[0].text(),
        "Edited by a worker"
    );
    let nothing = execute(&replace("nowhere to be found"), SAMPLE);
    assert_eq!(nothing.kind, PayloadKind::None);
    assert_eq!(nothing.control["report"]["replaced"], 0);
}
