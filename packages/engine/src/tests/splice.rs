//! A part of a long PDF on its own, and back in the book.

use std::collections::BTreeSet;
use std::path::Path;

use mupdf::pdf::{PdfDestination, PdfDocument};
use mupdf::{Outline, Rect, Size};

use super::support::{at, goto, put, text_of};
use crate::ai_mark::is_marked;
use crate::drawing::page_swap::{add_links, links, remove_links};
use crate::pdf_store;
use crate::splice::{light_copy, splice_pages};

fn save(document: &PdfDocument, path: &Path) {
    let mut bytes = Vec::new();
    document.write_to(&mut bytes).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn open(path: &Path) -> PdfDocument {
    pdf_store::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

/// Five pages, each a point wider than the one before. The first has a link to the fourth, and so has the outline.
fn book(path: &Path) {
    let mut book = pdf_store::new();
    for page in 0..5 {
        book.new_page(Size::new(400.0 + page as f32, 600.0)).unwrap();
        put(&mut book, page, &[(50.0, 80.0, 11.0, &format!("Original page {}", page + 1))]);
    }
    let mut first = book.load_pdf_page(0).unwrap();
    assert_eq!(add_links(&mut book, &mut first, &[goto(3, Rect::new(50.0, 60.0, 150.0, 90.0))]), 0);
    book.set_outlines(&[Outline { title: "Four".into(), uri: None, dest: Some(at(3)), down: Vec::new() }]).unwrap();
    save(&book, path);
}

fn texts(path: &Path) -> Vec<String> {
    (0..5).map(|page| text_of(&open(path), page).join("|")).collect()
}

fn widths(path: &Path) -> Vec<f32> {
    (0..5).map(|page| open(path).load_page(page).unwrap().bounds().unwrap().x1.round()).collect()
}

#[test]
fn the_light_copy_has_every_page_and_only_the_wanted_text() {
    let folder = tempfile::tempdir().unwrap();
    let (source, light) = (folder.path().join("a.pdf"), folder.path().join("light.pdf"));
    book(&source);
    light_copy(&source, &BTreeSet::from([1, 3]), &light).unwrap();
    assert_eq!(texts(&light), ["", "Original page 2", "", "Original page 4", ""]);
    assert_eq!(widths(&light), [400.0, 401.0, 402.0, 403.0, 404.0]);
    assert!(open(&light).outlines().unwrap().is_empty());
    assert!(texts(&source).iter().all(|text| text.starts_with("Original page")), "the source is only read");
}

#[test]
fn translated_pages_go_into_the_book() {
    let folder = tempfile::tempdir().unwrap();
    let (base, new) = (folder.path().join("a.pdf"), folder.path().join("new.pdf"));
    book(&base);
    light_copy(&base, &BTreeSet::from([0, 3]), &new).unwrap();
    let mut translated = open(&new);
    put(&mut translated, 0, &[(50.0, 120.0, 11.0, "Trang 1")]);
    put(&mut translated, 3, &[(50.0, 120.0, 11.0, "Trang 4")]);
    let mut page = translated.load_pdf_page(0).unwrap();
    remove_links(&translated, &mut page, |_| true).unwrap(); // BabelDOC does
    let mut page = translated.load_pdf_page(3).unwrap();
    assert_eq!(add_links(&mut translated, &mut page, &[goto(1, Rect::new(50.0, 100.0, 90.0, 120.0))]), 0);
    save(&translated, &new);

    splice_pages(&base, &new, &BTreeSet::from([0, 3]), 5).unwrap();
    let expected = ["Original page 1|Trang 1", "Original page 2", "Original page 3", "Original page 4|Trang 4", "Original page 5"];
    assert_eq!(texts(&new), expected);
    assert_eq!(widths(&new), [400.0, 401.0, 402.0, 403.0, 404.0]);
    let book = open(&new);
    assert!(is_marked(&book), "a book from before translations were marked");
    assert_eq!(book.outlines().unwrap()[0].dest.unwrap().loc.page_number, 3);
    let targets = |page| links(&book.load_pdf_page(page).unwrap()).unwrap().iter().filter_map(|link| match link.action.destination() {
        Some(PdfDestination::Page { page, .. }) => Some(*page),
        _ => None,
    }).collect::<Vec<_>>();
    assert_eq!((targets(0), targets(3)), (vec![], vec![1]), "a new page has its own links, not those of the old one");
}

#[test]
fn another_number_of_pages_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let (base, new) = (folder.path().join("a.pdf"), folder.path().join("new.pdf"));
    book(&base);
    std::fs::copy(&base, &new).unwrap();
    for (pages, total) in [(0, 6), (5, 5)] {
        let error = splice_pages(&base, &new, &BTreeSet::from([pages]), total).unwrap_err();
        assert!(error.to_string().contains("số trang không khớp"), "{error}");
    }
    assert!(texts(&new)[0].starts_with("Original"), "nothing is written");
}
