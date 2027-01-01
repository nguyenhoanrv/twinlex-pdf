//! Documents whose pages are pictures: slides, scans and text with figures.

use mupdf::pdf::PdfDocument;
use mupdf::{Point, Rect, Size};
use serde_json::Value;
use twinlex_engine::drawing::{Canvas, Face, Faces, Run};
use twinlex_engine::picture::page::{draw_at, to_image};

use crate::command::Translate;
use crate::documents::{Folder, pages_of};
use crate::stub::{Provider, Stub};

const SLIDE: Size = Size { width: 960.0, height: 540.0 };
const SANS: Face = Face { is_serif: false, is_bold: false };

/// Every system reads with the same engine; Apple Vision is only on a Mac.
const READER: [(&str, &str); 1] = [("TWINLEX_IMAGE_OCR", "rapid")];

/// Adds a page that is a picture of `lines`, each with its place and font size.
fn add_picture(document: &mut PdfDocument, size: Size, lines: &[(f32, f32, f32, &str)]) {
    let (mut drawn, faces) = (PdfDocument::new(), Faces::load().unwrap());
    drawn.new_page(size).unwrap();
    let mut page = drawn.load_pdf_page(0).unwrap();
    let mut canvas = Canvas::new(&mut drawn, &mut page, &faces).unwrap();
    canvas.fill(&Rect::new(0.0, 0.0, size.width, size.height), [0.98, 0.98, 0.95]);
    for (x, y, font_size, text) in lines {
        canvas.text(&Run::new(*text, Point::new(*x, *y), *font_size, SANS, [0.1, 0.1, 0.2])).unwrap();
    }
    canvas.commit().unwrap();
    let image = to_image(&draw_at(&drawn.load_page(0).unwrap(), 150.0).unwrap()).unwrap();
    document.new_page(size).unwrap();
    let mut page = document.load_pdf_page(document.page_count().unwrap() - 1).unwrap();
    let mut canvas = Canvas::new(document, &mut page, &faces).unwrap();
    canvas.image(&image, &Rect::new(0.0, 0.0, size.width, size.height)).unwrap();
    canvas.commit().unwrap();
}

fn slides(pages: &[&str]) -> PdfDocument {
    let mut document = PdfDocument::new();
    for (n, title) in pages.iter().enumerate() {
        let body = format!("Customers of region number {} renewed early", ["one", "two", "three", "four"][n]);
        let more = "The plan for the next year is to open new offices and to hire more people";
        add_picture(&mut document, SLIDE, &[(70.0, 110.0, 34.0, title), (70.0, 260.0, 22.0, &body), (70.0, 400.0, 20.0, more)]);
    }
    document
}

fn run(folder: &Folder, provider: &Provider) -> Translate {
    Translate::with(folder, provider).args(&["--source-lang", "en"]).variables(&READER)
}

/// The fonts of the letters lack most signs: they come from another font, and never as an empty box.
#[test]
fn signs_the_letters_have_no_font_for_are_drawn_all_the_same() {
    const SIGNS: &str = "≤ ≥ → ≠ ✓ 漢字「案」";
    let (folder, provider) = (Folder::of("slides", &slides(&["Quarterly revenue report"])), Stub { adds: " ≤ ≥ → ≠ ✓ 漢字「案」", ..Stub::default() }.start());
    run(&folder, &provider).succeed();
    let results = folder.results();
    let text = pages_of(&results.translated()).join(" ").replace('\n', " ");
    assert_eq!(text.matches(SIGNS).count(), 3, "{text}");
    let result = results.result();
    assert_eq!(result["layout_warnings"], Value::Array(Vec::new()));
    let size = std::fs::metadata(results.translated()).unwrap().len();
    assert!(size < 2_000_000, "only the letters that are used are in the file: {size} bytes");
}
