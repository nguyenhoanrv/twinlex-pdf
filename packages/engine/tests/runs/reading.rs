//! The command that gives a scan a text layer. Downloads the models for reading pictures when they are not there yet.

use std::path::Path;

use crate::command::twinlex;
use crate::documents::{Folder, add_pages, open, pages_of};

/// Runs `twinlex ocr`; returns the exit code, what it printed and its log.
fn ocr(pdf: &Path, out: &Path, more: &[&str]) -> (Option<i32>, String, String) {
    let ended = twinlex().arg("ocr").arg(pdf).arg(out).args(more).output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (ended.status.code(), text(ended.stdout), text(ended.stderr))
}

fn words(page: &str) -> String {
    page.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn only_pages_without_text_are_read() {
    let scan = Folder::fixture("scan");
    let mut document = open(&scan.pdf);
    add_pages(&mut document, &open(&Folder::fixture("text").pdf), 1..2);
    let both = scan.beside("both.pdf");
    document.save(both.to_str().unwrap()).unwrap();
    let out = scan.beside("có chữ.pdf");
    let (code, said, log) = ocr(&both, &out, &[]);
    assert_eq!(code, Some(0), "{log}");
    assert_eq!(said, format!("ghi {}; lớp chữ đã đưa lên trên ảnh ở 1 trang\n", out.display()));

    let (before, after) = (pages_of(&both), pages_of(&out));
    assert!(before[0].trim().is_empty() && words(&after[0]).contains("Sparse Routing for Efficient Document Translation"), "{}", after[0]);
    assert_eq!(after[1], before[1], "this page had text");

    let again = scan.beside("again.pdf");
    let (code, said, log) = ocr(&out, &again, &[]);
    assert!(code == Some(0) && said.ends_with(" ở 0 trang\n") && pages_of(&again) == after, "{said} {log}");
}

#[test]
fn what_cannot_be_read_is_an_error() {
    let folder = Folder::fixture("scan");
    let out = folder.beside("out.pdf");
    let (code, _, log) = ocr(&folder.pdf, &out, &["--lang", "vie"]);
    assert!(code == Some(2) && log.contains("jpn"), "{log}");
    let (code, said, log) = ocr(&folder.beside("khong-co.pdf"), &out, &[]);
    assert!(code == Some(1) && said.is_empty() && log.lines().last().unwrap().starts_with("lỗi: "), "{log}");
    assert!(!out.exists());
}
