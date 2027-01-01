//! What is refused before anything is paid for, and documents that need care.

use mupdf::Size;
use mupdf::pdf::{Encryption, PdfWriteOptions};
use serde_json::json;
use twinlex_engine::pdf_store;

use crate::command::{MODEL, Translate, twinlex};
use crate::documents::Folder;
use crate::server::Writer;
use crate::stub::Stub;

#[test]
fn a_document_that_cannot_be_translated_has_a_code_and_leaves_nothing() {
    let (folder, provider) = (Folder::fixture("text"), Stub::default().start());
    let mut options = PdfWriteOptions::default();
    options.set_encryption(Encryption::Aes256).set_owner_password("owner").set_user_password("secret");
    let locked = folder.beside("locked.pdf");
    pdf_store::open(folder.pdf.to_str().unwrap()).unwrap().save_with_options(locked.to_str().unwrap(), options).unwrap();
    let out = folder.beside("locked-vi");
    let ended = Translate::at(&locked, &out, &provider.url(), MODEL).run();
    ended.assert_failed("mật khẩu");
    assert_eq!((&ended.last()["code"], provider.count(), out.exists()), (&json!("pdf_password"), 0, false));
}

/// Wrong arguments end with the code of a wrong call, and the message names what is possible.
#[test]
fn languages_nobody_reads_are_refused() {
    let folder = Folder::fixture("text");
    for (argument, value, possible) in [("--source-lang", "fr", "auto"), ("--ocr-lang", "vie", "eng")] {
        let output = twinlex().arg("translate").arg(&folder.pdf).args([argument, value]).output().unwrap();
        let message = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.code() == Some(2) && message.contains(possible), "{argument}: {:?} {message}", output.status);
    }
}

/// A list without gaps is one block of the layout model, and still several paragraphs.
#[test]
fn a_list_reaches_the_model_item_by_item() {
    const ITEMS: [&str; 5] = ["Preparatory research for the team", "Secondary research", "Autoethnography", "Online ethnography", "Focus groups"];
    let mut writer = Writer::new(1, Size::new(595.0, 842.0));
    writer.text(60.0, 90.0, "Research methods of the library", "tiro", 20.0);
    for (row, item) in ITEMS.iter().enumerate() {
        let y = 160.0 + 16.0 * row as f32;
        writer.text(70.0, y, &(row + 1).to_string(), "tiro", 10.0);
        writer.text(90.0, y, item, "tiro", 10.0);
    }
    let (list, provider) = (Folder::of("list", &writer.document), Stub::default().start());
    Translate::with(&list, &provider).succeed();
    let remembered = list.results().remembered();
    let sources: Vec<&str> = remembered.values().map(|(source, _)| source.as_str()).collect();
    for item in ITEMS {
        assert_eq!(sources.iter().filter(|source| source.contains(item)).count(), 1, "{item}: {sources:?}");
    }
    assert_eq!(sources.iter().filter(|source| ITEMS.iter().any(|item| source.contains(item))).count(), ITEMS.len(), "{sources:?}");
}
