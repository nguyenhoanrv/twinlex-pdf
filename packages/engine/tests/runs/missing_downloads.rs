//! A file that has to be downloaded and cannot be: the user reads which one, before anything is paid for.

use std::path::Path;

use mupdf::{Rect, Size};
use serde_json::json;
use twinlex_engine::cancel::CancellationToken;
use twinlex_engine::downloads::{self, LAYOUT_MODEL, Package};

use crate::command::Translate;
use crate::documents::{FIXTURES, Folder, open};
use crate::first_run::{provide, shipped_fonts, without_network};
use crate::pictures::{draw_on_last, picture_of};
use crate::stub::{Provider, Stub};

/// Every system reads with the same engine; Apple Vision needs no model.
const READER: [(&str, &str); 1] = [("TWINLEX_IMAGE_OCR", "rapid")];
const FIRST_OCR_MODEL: &str = "PP-OCRv6_det_small.onnx";

/// A translation on a machine that has the fonts of the app and `packages`, and no network.
fn offline(folder: &Folder, provider: &Provider, packages: &[Package], args: &[&str]) -> Translate {
    let home = folder.beside("home");
    provide(&home, "fonts", &shipped_fonts()).unwrap();
    for package in packages {
        let real = std::env::home_dir().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(downloads::ensure(package, &real, &mut |_, _| {}, &CancellationToken::new())).unwrap();
        let names: Vec<String> = package.files.iter().map(|file| file.name.to_owned()).collect();
        provide(&home, package.folder.rsplit_once('/').unwrap().1, &names).unwrap();
    }
    without_network(Translate::with(folder, provider).args(args).variables(&READER), &home)
}

/// `missing` is the file the error names.
fn assert_misses(folder: &Folder, packages: &[Package], args: &[&str], missing: &str) {
    let provider = Stub::default().start();
    let ended = offline(folder, &provider, packages, args).run();
    ended.assert_failed(missing);
    assert_eq!((&ended.last()["code"], provider.count()), (&json!("asset_download"), 0), "{missing}");
    let first = &ended.events[0];
    assert_eq!((&first["type"], &first["stage"]), (&json!("stage"), &json!("prepare")));
}

/// Nobody has said the language of the scan, so the models that read it come first of all.
#[test]
fn a_scan_needs_the_models_that_read_it() {
    assert_misses(&Folder::fixture("scan"), &[], &[], FIRST_OCR_MODEL);
}

/// Pictures with text are read when the text is translated and paid for; their models must be there before.
#[test]
fn a_document_with_a_figure_needs_the_models_too() {
    let mut document = open(&Path::new(FIXTURES).join("text.pdf"));
    document.new_page(Size::new(612.0, 792.0)).unwrap();
    let figure = picture_of(Size::new(300.0, 200.0), &[(40.0, 60.0, 14.0, "Request router"), (40.0, 130.0, 14.0, "Token counter")]);
    draw_on_last(&mut document, |canvas| canvas.image(&figure, &Rect::new(100.0, 100.0, 400.0, 300.0)).unwrap());
    let folder = Folder::of("figure", &document);
    assert_misses(&folder, &[LAYOUT_MODEL], &[], FIRST_OCR_MODEL);
    for args in [&["--no-figure-labels"][..], &["--ignore-cache", "--pages", "1-2"]] {
        offline(&folder, &Stub::default().start(), &[LAYOUT_MODEL], args).succeed();
    }
}

/// Most documents have no picture to read: nobody must download 31 MB for them.
#[test]
fn a_document_without_pictures_needs_no_models_that_read() {
    offline(&Folder::fixture("text"), &Stub::default().start(), &[LAYOUT_MODEL], &[]).succeed();
}

#[test]
fn a_japanese_document_needs_its_fonts() {
    assert_misses(&Folder::fixture("ja"), &[LAYOUT_MODEL], &["--no-figure-labels"], downloads::JAPANESE_FONTS.files[0].name);
}
