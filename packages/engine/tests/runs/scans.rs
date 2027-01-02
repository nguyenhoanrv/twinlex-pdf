//! Scans: pages of a book that are a picture each. They get hidden text, and are then translated like any other page.

use mupdf::pdf::PdfDocument;
use mupdf::{Rect, Size};
use serde_json::{Value, json};
use twinlex_engine::drawing::page_text::Word;
use twinlex_engine::pdf_store;
use twinlex_engine::picture::page::{draw_at, to_image};
use twinlex_engine::picture::warp::{affine, apply, rotation};

use crate::command::Translate;
use crate::documents::{Folder, contents_with_joined_numbers, open, pages_of};
use crate::drawing::PageText;
use crate::pictures::{draw_on_last, fixture, run};
use crate::stub::{Provider, Stub};

/// A page with few lines is taken for a slide unless the user says that it is a scan.
fn read(folder: &Folder, provider: &Provider) -> Translate {
    run(folder, provider).args(&["--ocr", "force"])
}

/// A scan of the first page of a document that lay a little crooked on the glass: turned by `degrees` to the left.
fn scan_of(document: &PdfDocument, degrees: f64) -> PdfDocument {
    let page = document.load_page(0).unwrap();
    let (whole, image) = (page.bounds().unwrap(), draw_at(&page, 200.0).unwrap());
    let (width, height) = (image.width, image.height);
    let image = affine(&image, &rotation((width as f64 / 2.0, height as f64 / 2.0), degrees), width, height);
    let image = to_image(&image).unwrap();
    let mut scan = pdf_store::new();
    scan.new_page(Size::new(whole.width(), whole.height())).unwrap();
    draw_on_last(&mut scan, |canvas| canvas.image(&image, &Rect::new(0.0, 0.0, whole.width(), whole.height())).unwrap());
    scan
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Where the paragraph that starts like this is in the map.
fn place_of(records: &[Value], start: &str) -> usize {
    let is_it = |record: &Value| record["src_text"].as_str().unwrap().starts_with(start);
    records.iter().position(is_it).unwrap_or_else(|| panic!("no paragraph {start:?}"))
}

/// The first of these words, which follow each other.
fn first_of<'a>(words: &'a [Word], wanted: &[&str]) -> &'a Word {
    let is_here = |some: &&[Word]| some.iter().map(|word| word.text.as_str()).eq(wanted.iter().copied());
    &words.windows(wanted.len()).find(is_here).unwrap_or_else(|| panic!("{wanted:?} is missing"))[0]
}

#[test]
fn a_scan_is_read_and_translated_like_a_page_with_text() {
    let (scan, provider) = (Folder::fixture("scan"), Stub::default().start());
    let ended = read(&scan, &provider).succeed();
    assert_eq!(ended.stages(), ["ocr", "glossary", "translate"]);
    ended.assert_progress("translate");
    ended.assert_costs();
    let (results, result) = (scan.results(), scan.results().result());
    assert!(result["ocr"].is_string() && result["image_pages"].is_null() && result["unread_pages"].is_null(), "{result}");
    assert!(result["retouch"].is_null() && result["figures"].is_null(), "these steps are for pages with text of their own: {result}");
    let records = results.records();
    assert!(records.len() >= 10 && records.iter().all(|record| record["kind"] == "body" && record["page"] == 1), "{records:?}");

    let (read, text) = (letters(&pages_of(&results.named("ocr.pdf"))[0]), letters(&results.text()));
    for start in ["Long technical", "Our approach", "Across forty", "Training minimises"] {
        let record = &records[place_of(&records, start)];
        let [source, translated] = ["src_text", "dst_text"].map(|key| letters(record[key].as_str().unwrap()));
        assert!(read.contains(&source), "the lines of {start:?} are mixed with those of the other column: {read}");
        assert!(text.contains(&translated), "the letters of {start:?} are mixed with those of another paragraph: {text}");
    }
}

/// The page is made level to be read. The app marks the paragraphs on the user's own page, which is as crooked as it was.
#[test]
fn the_paragraphs_of_a_crooked_scan_are_marked_where_they_are() {
    let source = fixture("text");
    let page = source.load_page(0).unwrap();
    let (whole, words) = (page.bounds().unwrap(), PageText::read(&page).unwrap().words());
    let (width, height) = (f64::from(whole.width()), f64::from(whole.height()));
    let provider = Stub::default().start();
    for degrees in [1.0, -1.0] {
        let scan = Folder::of("scan", &scan_of(&source, degrees));
        read(&scan, &provider).succeed();
        let records = scan.results().records();
        let turned = rotation((width / 2.0, height / 2.0), degrees);
        // far from the middle of the page, around which it is turned
        for start in ["Sparse Routing for", "3 Results", "Across forty reports"] {
            let word = first_of(&words, &start.split(' ').collect::<Vec<_>>()).bounds;
            let (x, y) = apply(&turned, (f64::from(word.x0), f64::from(word.y0 + word.y1) / 2.0));
            let place: [f64; 4] = serde_json::from_value(records[place_of(&records, start)]["src_box"].clone()).unwrap();
            let (left, top, bottom) = (place[0] * width, place[1] * height, place[3] * height);
            assert!((left - x).abs() < 4.0, "{degrees}: {start:?} begins at {x:.1}, not at {left:.1}");
            assert!(top < y && y < bottom && y - top < 18.0, "{degrees}: {start:?} is at {y:.1}, not at {top:.1} to {bottom:.1}");
        }
    }
}

/// The titles are drawn again on the picture of the page, in their rows, and the numbers of the picture follow them; also when it is crooked.
#[test]
fn a_scanned_contents_page_keeps_its_rows() {
    let source = contents_with_joined_numbers();
    let printed = PageText::read(&source.load_page(0).unwrap()).unwrap().words();
    let provider = Stub::default().start();
    for degrees in [0.0, 1.0] {
        let scan = Folder::of("contents", &scan_of(&source, degrees));
        read(&scan, &provider).succeed();
        let (results, result) = (scan.results(), scan.results().result());
        assert_eq!((&result["toc"]["pages"], &result["toc"]["scanned"]), (&json!([1]), &json!(true)), "{degrees}");
        let page = open(&results.translated()).load_page(0).unwrap();
        let (words, shown) = (PageText::read(&page).unwrap().words(), draw_at(&page, 72.0).unwrap());
        for title in ["Optimization Process", "Optimality Conditions", "Derivatives in Multiple Dimensions"] {
            let title: Vec<_> = title.split(' ').collect();
            let before = first_of(&printed, &title).bounds;
            let after = first_of(&words, &[&["[VI]"], &*title].concat()).bounds;
            assert!((before.y1 - after.y1).abs() < 5.0 && (before.x0 - after.x0).abs() < 5.0, "{degrees}: {title:?}: {before:?} {after:?}");
            let end = words.iter().filter(|word| (word.bounds.y1 - after.y1).abs() < 2.0).map(|word| word.bounds.x1).fold(0.0, f32::max);
            let number = shown.crop(end as usize + 8, after.y0 as usize, end as usize + 48, after.y1 as usize);
            let darkest = number.data.chunks(3).map(|pixel| pixel.iter().max().unwrap()).min().unwrap();
            assert!(*darkest < 160, "{degrees}: {title:?} has lost its page number");
        }
        let rows = results.records();
        assert!(rows.iter().filter(|row| row["kind"] == "toc").count() >= 10, "{degrees}: {rows:?}");
    }
}
