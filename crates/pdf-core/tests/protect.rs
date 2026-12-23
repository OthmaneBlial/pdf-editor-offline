#![allow(clippy::unwrap_used)]
use pdf_core::{Error, PdfDocument, Protection};

const FILES: [&[u8]; 4] = [
    include_bytes!("../../../tests/fixtures/pdfs/forms.pdf"),
    include_bytes!("../../../tests/fixtures/pdfs/bookmarks.pdf"),
    include_bytes!("../../../tests/fixtures/pdfs/attachment.pdf"),
    include_bytes!("../../../tests/fixtures/pdfs/layers-transparency.pdf"),
];

fn protection(open: &str, owner: &str) -> Protection {
    Protection {
        open_password: open.into(),
        owner_password: owner.into(),
        allow_printing: true,
        allow_copying: true,
        allow_changes: true,
    }
}

#[test]
fn a_protected_copy_opens_with_its_password_only_and_unlocks_to_the_same_document() {
    for (bytes, password) in FILES
        .into_iter()
        .zip(["secret", "pass phrase", "é€漢字", "x"])
    {
        let document = PdfDocument::from_bytes(bytes, None).unwrap();
        {
            let locked = document.protected_bytes(&protection(password, "")).unwrap();
            assert!(matches!(
                PdfDocument::from_bytes(&locked, Some("")),
                Err(error) if error.is_invalid_password()
            ));
            assert!(matches!(
                PdfDocument::from_bytes(&locked, Some("Secret")),
                Err(error) if error.is_invalid_password()
            ));
            let opened = PdfDocument::from_bytes(&locked, Some(password)).unwrap();
            assert!(opened.info().unwrap().encrypted);
            let copy = opened.unprotected(password).unwrap();
            assert!(!copy.info().unwrap().encrypted);
            let pages = (1..=document.page_count() as u32).collect::<Vec<_>>();
            assert_eq!(
                copy.extract_text(&pages).unwrap(),
                document.extract_text(&pages).unwrap()
            );
            assert_eq!(
                pdf_render::render_page(&copy.verified_bytes().unwrap(), 0, 0.5).unwrap(),
                pdf_render::render_page(bytes, 0, 0.5).unwrap()
            );
        }
    }
}

#[test]
fn restrictions_need_the_owner_password_to_be_removed() {
    let document = PdfDocument::from_bytes(FILES[1], None).unwrap();
    let mut wanted = protection("reader", "owner");
    wanted.allow_changes = false;
    wanted.allow_copying = false;
    let locked = document.protected_bytes(&wanted).unwrap();
    let reader = PdfDocument::from_bytes(&locked, Some("reader")).unwrap();
    let report = reader.inspect_security().unwrap().encryption.unwrap();
    assert!(report.print && !report.modify && !report.copy && !report.annotate);
    assert!(matches!(
        reader.unprotected("reader"),
        Err(Error::Refused(_))
    ));
    let owner = PdfDocument::from_bytes(&locked, Some("owner")).unwrap();
    assert!(owner.unprotected("owner").is_ok());
    // No password to open, one to change.
    wanted.open_password.clear();
    let locked = document.protected_bytes(&wanted).unwrap();
    let reader = PdfDocument::from_bytes(&locked, None).unwrap();
    assert!(matches!(reader.unprotected(""), Err(Error::Refused(_))));
    assert!(reader.unprotected("owner").is_ok());
}

#[test]
fn impossible_requests_are_refused() {
    let document = PdfDocument::from_bytes(FILES[0], None).unwrap();
    assert!(document.protected_bytes(&protection("", "")).is_err());
    assert!(
        document
            .protected_bytes(&protection(&"x".repeat(128), ""))
            .is_err()
    );
    for owner in ["", "same"] {
        let mut wanted = protection("same", owner);
        wanted.allow_printing = false;
        assert!(document.protected_bytes(&wanted).is_err());
    }
    assert!(document.unprotected("").is_err());
    let signed = PdfDocument::from_bytes(
        include_bytes!("../../../tests/fixtures/pdfs/signed.pdf"),
        None,
    )
    .unwrap();
    assert!(signed.protected_bytes(&protection("secret", "")).is_err());
    let locked = document.protected_bytes(&protection("secret", "")).unwrap();
    let opened = PdfDocument::from_bytes(&locked, Some("secret")).unwrap();
    assert!(opened.protected_bytes(&protection("other", "")).is_err());
    assert!(!format!("{:?}", protection("secret", "")).contains("secret"));
}
