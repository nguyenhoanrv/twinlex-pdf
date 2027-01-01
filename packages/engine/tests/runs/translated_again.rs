//! A translation that the user opens as if it were a document: nothing is paid for it a second time.

use serde_json::json;

use crate::command::{MODEL, Translate};
use crate::documents::Folder;
use crate::stub::Stub;

fn assert_refused(fixture: &str, args: &[&str]) {
    let (folder, provider) = (Folder::fixture(fixture), Stub::default().start());
    Translate::with(&folder, &provider).args(args).variables(&[("TWINLEX_IMAGE_OCR", "rapid")]).succeed();
    let (paid, out) = (provider.count(), folder.beside("again"));
    let refused = Translate::at(&folder.results().translated(), &out, &provider.url(), MODEL).run();
    refused.assert_failed("đã là một bản dịch");
    assert_eq!((&refused.last()["code"], provider.count(), out.exists()), (&json!("pdf_translated"), paid, false));
}

#[test]
#[ignore = "the engine does not mark the PDFs that BabelDOC writes yet"]
fn a_translation_is_not_translated_again() {
    assert_refused("text", &["--pages", "1"]);
}

#[test]
fn a_document_that_was_drawn_again_is_not_translated_again() {
    assert_refused("slides", &["--source-lang", "en"]);
}
