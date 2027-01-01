//! Documents whose pages are pictures: slides, scans and text with figures.

use mupdf::pdf::PdfDocument;
use mupdf::{Point, Rect, Size};
use serde_json::Value;
use twinlex_engine::drawing::{Canvas, Face, Faces, Run};
use twinlex_engine::picture::page::{draw_at, to_image};

use crate::command::Translate;
use crate::documents::{Folder, contents_with_joined_numbers, add_pages, pages_of, open, FIXTURES};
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

const PAPER: Size = Size { width: 612.0, height: 792.0 };

/// A page of prose, as a scan shows it. `subject` tells its sentences from those of other pages.
fn add_scanned(document: &mut PdfDocument, subject: &str) {
    let sentences = [
        "The report describes how {} was measured over a period of ten years,",
        "and compares the numbers with those of earlier studies in the field.",
        "Most of the changes in {} can be explained by the weather alone.",
        "A careful reading of the tables shows that the rest is much smaller,",
        "and that {} recovers within a few months after every dry season.",
        "The authors thank the people who wrote down the numbers every week.",
        "Without their patience the history of {} would not be known today.",
        "Later chapters explain the instruments and the errors they can make.",
    ];
    let lines: Vec<String> = (0..44).map(|n| sentences[n % sentences.len()].replace("{}", subject)).collect();
    let place = |(n, line): (usize, &String)| (72.0, 70.0 + 13.5 * n as f32 + 10.0 * (n / 8) as f32, 11.0, line.clone());
    let lines: Vec<(f32, f32, f32, String)> = lines.iter().enumerate().map(place).collect();
    add_picture(document, PAPER, &lines.iter().map(|(x, y, size, line)| (*x, *y, *size, line.as_str())).collect::<Vec<_>>());
}

/// Only the pages that were read are a scan. A contents page that has text keeps its numbers, and text its bold words.
#[test]
fn pages_with_text_beside_scanned_ones_are_no_scan() {
    let mut document = PdfDocument::new();
    add_pages(&mut document, &contents_with_joined_numbers(), 0..1);
    add_scanned(&mut document, "the water level");
    add_pages(&mut document, &open(&std::path::Path::new(FIXTURES).join("text.pdf")), 0..2);
    let (folder, provider) = (Folder::of("book", &document), Stub::default().start());
    run(&folder, &provider).succeed();
    let (results, result) = (folder.results(), folder.results().result());
    let pages = results.pages();
    assert!(result["ocr"].is_string() && result["image_pages"].is_null(), "the picture is read like a page of a book: {result}");
    assert_eq!(result["toc"]["pages"], serde_json::json!([1]));
    for line in ["[VI] Derivatives and Gradients", "1.7", "14", "23", "25", "contents"] {
        assert!(pages[0].contains(line), "{line:?} is missing: {}", pages[0]);
    }
    assert!(pages[1].contains("[VI]"), "{}", pages[1]);
    assert!(result["figures"].is_object(), "figures of pages with text are looked at");
    let records = results.records();
    for page in 1..=4 {
        assert!(records.iter().any(|record| record["page"] == page), "page {page}");
    }
    let alone = Folder::fixture("text");
    run(&alone, &provider).succeed();
    let alone = alone.results();
    let letters = |text: &str| text.replace("-\n", "").split_whitespace().collect::<String>();
    for page in 0..2 {
        assert_eq!(letters(&pages[2 + page]), letters(&alone.pages()[page]), "a page with text is translated as in a document without scans");
    }
    let sources = |records: &[Value], page: u64| {
        let of_page = records.iter().filter(|record| record["page"] == page);
        of_page.map(|record| record["src_raw"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(sources(&records, 3), sources(&alone.records(), 1), "with the marks of bold and italic words");
}
