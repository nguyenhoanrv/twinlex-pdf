//! Which engine translates a document, and what the command says when it cannot start.
//!
//! Whole translations are tested by the Python core's tests, which run this command when TWINLEX_TEST_ENGINE is `rust`.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use mupdf::pdf::PdfDocument;
use mupdf::shape::{Shape, TextOptions};
use mupdf::{Colorspace, InsertImageOptions, PageImageSource, Pixmap, Point, Rect, Size};
use serde_json::{Value, json};
use twinlex_engine::env::Env;
use twinlex_engine::{CHOICE, Engine, engine_for};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/golden/fixtures");

/// The engine for the fixture, with more arguments.
fn engine(choice: Option<&str>, fixture: &str, more: &[&str]) -> Engine {
    let mut variables = Env::default();
    if let Some(choice) = choice {
        variables.set(CHOICE, choice);
    }
    let pdf = format!("{FIXTURES}/{fixture}.pdf");
    let args: Vec<OsString> = ["translate", &pdf].iter().chain(more).map(Into::into).collect();
    engine_for(&args, &variables)
}

/// The Python core still gets scans, pictures and Japanese, unless the variable names one engine for everything.
#[test]
fn a_translation_goes_to_the_engine_for_its_document() {
    let rust = Some("rust");
    assert_eq!((engine(None, "text", &[]), engine(Some("python"), "text", &[])), (Engine::Rust, Engine::Python));
    let arguments = ["--out", "x", "--pages", "1", "--progress-json", "--port", "9", "--no-review", "--qps", "4", "--ocr", "skip"];
    assert_eq!((engine(rust, "text", &[]), engine(rust, "text", &arguments)), (Engine::Rust, Engine::Rust));
    let by_choice: [&[&str]; 4] = [&["--ocr", "force"], &["--image-mode", "overlay"], &["--source-lang", "ja"], &["--ocr-lang", "eng"]];
    for more in by_choice {
        assert_eq!((engine(None, "text", more), engine(rust, "text", more)), (Engine::Python, Engine::Rust), "{more:?}");
    }
    for fixture in ["scan", "slides", "ja"] {
        assert_eq!((engine(None, fixture, &[]), engine(rust, fixture, &[])), (Engine::Python, Engine::Rust), "{fixture}");
    }
    assert_eq!((engine(None, "text", &["--help"]), engine(Some("python"), "text", &["--help"])), (Engine::Rust, Engine::Python));
    let unreadable: [&[&str]; 3] = [&["--", "--x"], &["--khong-co"], &["--ocr-lang", "vie"]];
    for more in unreadable {
        assert_eq!(engine(rust, "text", more), Engine::Python, "{more:?}");
    }
    assert_eq!(engine(rust, "khong-co", &[]), Engine::Rust, "a file nobody can translate needs no other engine");
}

/// What a rebuild or an append works on is the translation that is there.
#[test]
fn a_change_of_a_translation_goes_to_the_engine_that_can_do_it() {
    let folder = tempfile::tempdir().unwrap();
    let out = folder.path().to_str().unwrap();
    let write = |name: &str, content: Value| std::fs::write(folder.path().join(name), content.to_string()).unwrap();
    let map = |kind: &str| json!({"version": 1, "paragraphs": [{"page": 1, "kind": kind}]});
    write("result.json", json!({"status": "ok", "finished_at": "t", "pages": null}));
    write("paragraphs.json", map("body"));
    let both = || [&["--rebuild", "--out", out][..], &["--append", "--pages", "1", "--out", out]].map(|more| engine(None, "text", more));
    assert_eq!(both(), [Engine::Rust; 2]);
    write("paragraphs.json", map("image"));
    assert_eq!(both(), [Engine::Python; 2], "text was drawn on pictures");
    write("paragraphs.json", map("body"));
    write("result.json", json!({"status": "ok", "finished_at": "t", "source_lang": "ja"}));
    assert_eq!(both(), [Engine::Python; 2], "a Japanese book");
}

/// A PDF with a picture of `side` points, with `text` over it.
fn picture(folder: &Path, side: f32, text: &str) -> String {
    let mut pdf = PdfDocument::new();
    pdf.new_page(Size::new(600.0, 800.0)).unwrap();
    let mut page = pdf.load_pdf_page(0).unwrap();
    let mut pixels = Pixmap::new_with_w_h(&Colorspace::device_rgb(), 40, 40, false).unwrap();
    pixels.clear_with(128).unwrap();
    let area = Rect::new(100.0, 300.0, 100.0 + side, 300.0 + side);
    page.insert_image(&mut pdf, area, PageImageSource::Pixmap(&pixels), InsertImageOptions::default()).unwrap();
    let mut shape = Shape::new(&mut page).unwrap();
    let prose = "A page with enough text of its own to be no scan and no picture, as most pages are.";
    shape.insert_text(Point::new(50.0, 100.0), prose, &TextOptions::default()).unwrap();
    shape.insert_text(Point::new(110.0, 320.0), text, &TextOptions::default()).unwrap();
    shape.commit(&mut pdf, true).unwrap();
    let path = folder.join(format!("{side}-{}.pdf", text.len()));
    let mut bytes = Vec::new();
    pdf.write_to(&mut bytes).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path.to_str().unwrap().to_owned()
}

/// Its text is translated by the Python core.
#[test]
fn a_document_with_a_picture_goes_to_the_python_core() {
    let folder = tempfile::tempdir().unwrap();
    let engine = |pdf: &str, choice: &str, more: &[&str]| {
        let mut variables = Env::default();
        variables.set(CHOICE, choice);
        engine_for(&["translate", pdf].iter().chain(more).map(Into::into).collect::<Vec<OsString>>(), &variables)
    };
    let diagram = picture(folder.path(), 200.0, "");
    assert_eq!(engine(&diagram, "", &[]), Engine::Python);
    assert_eq!((engine(&diagram, "", &["--no-figure-labels"]), engine(&diagram, "rust", &[])), (Engine::Rust, Engine::Rust));
    assert_eq!(engine(&picture(folder.path(), 60.0, ""), "", &[]), Engine::Rust, "a logo");
    assert_eq!(engine(&picture(folder.path(), 200.0, "its labels are text of the page"), "", &[]), Engine::Rust);
}

/// What goes wrong before the first step is told like everything else, and leaves nothing behind.
#[test]
fn a_translation_that_cannot_start_says_why() {
    let folder = tempfile::tempdir().unwrap();
    let pdf = folder.path().join("hỏng.pdf");
    std::fs::write(&pdf, "not a PDF").unwrap();
    let start = |more: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_twinlex"));
        command.arg("translate").arg(&pdf).args(more).env(CHOICE, "rust");
        command.output().unwrap()
    };
    let output = start(&["--progress-json"]);
    let (stdout, stderr) = (String::from_utf8(output.stdout).unwrap(), String::from_utf8(output.stderr).unwrap());
    let event: Value = serde_json::from_str(&stdout).expect("one event");
    assert_eq!((output.status.code(), &event["type"], &event["cancelled"]), (Some(1), &"error".into(), &false.into()));
    assert!(event["code"].is_string() && event["log_path"].is_null(), "{event}");
    assert_eq!(stderr.lines().last().unwrap(), format!("lỗi: {}", event["message"].as_str().unwrap()));
    assert_eq!(start(&[]).status.code(), Some(1));
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1, "no output folder");
}
