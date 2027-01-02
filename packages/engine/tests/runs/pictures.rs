//! Pictures with known text, and what slides, scans and figures have in common.

use std::path::Path;

use mupdf::pdf::PdfDocument;
use mupdf::{Image, Point, Rect, Size};
use serde_json::{Value, json};
use twinlex_engine::memory::source_key;
use twinlex_engine::pdf_store;
use twinlex_engine::drawing::{Canvas, Face, Faces, Run};
use twinlex_engine::picture::page::{draw_at, to_image};

use crate::command::Translate;
use crate::documents::{FIXTURES, Folder, Results, add_pages, contents_with_joined_numbers, open, pages_of};
use crate::stub::{Provider, Stub};

pub const SLIDE: Size = Size { width: 960.0, height: 540.0 };
pub const SANS: Face = Face { is_serif: false, is_bold: false };

/// Every system reads with the same engine; Apple Vision is only on a Mac.
pub const READER: [(&str, &str); 1] = [("TWINLEX_IMAGE_OCR", "rapid")];

pub type Lines<'a> = [(f32, f32, f32, &'a str)];

/// Adds a page that is a picture of `lines`, each with its place and font size.
pub fn add_picture(document: &mut PdfDocument, size: Size, lines: &Lines<'_>) {
    let image = picture_of(size, lines);
    document.new_page(size).unwrap();
    draw_on_last(document, |canvas| canvas.image(&image, &Rect::new(0.0, 0.0, size.width, size.height)).unwrap());
}

pub fn draw_on_last(document: &mut PdfDocument, draw: impl FnOnce(&mut Canvas<'_>)) {
    let faces = Faces::with_signs(&std::env::home_dir().unwrap()).unwrap();
    let mut page = document.load_pdf_page(document.page_count().unwrap() - 1).unwrap();
    let mut canvas = Canvas::new(document, &mut page, &faces).unwrap();
    draw(&mut canvas);
    canvas.commit().unwrap();
}

pub fn picture_of(size: Size, lines: &Lines<'_>) -> Image {
    let (mut drawn, faces) = (pdf_store::new(), Faces::with_signs(&std::env::home_dir().unwrap()).unwrap());
    drawn.new_page(size).unwrap();
    let mut page = drawn.load_pdf_page(0).unwrap();
    let mut canvas = Canvas::new(&mut drawn, &mut page, &faces).unwrap();
    canvas.fill(&Rect::new(0.0, 0.0, size.width, size.height), [0.98, 0.98, 0.95]);
    for (x, y, font_size, text) in lines {
        canvas.text(&Run::new(*text, Point::new(*x, *y), *font_size, SANS, [0.1, 0.1, 0.2])).unwrap();
    }
    canvas.commit().unwrap();
    photograph(&drawn)
}

/// A picture of the first page.
pub fn photograph(document: &PdfDocument) -> Image {
    to_image(&draw_at(&document.load_page(0).unwrap(), 150.0).unwrap()).unwrap()
}

pub fn slides(pages: &[&str]) -> PdfDocument {
    let mut document = pdf_store::new();
    for (n, title) in pages.iter().enumerate() {
        let body = format!("Customers of region number {} renewed early", ["one", "two", "three", "four"][n]);
        let more = "The plan for the next year is to open new offices and to hire more people";
        add_picture(&mut document, SLIDE, &[(70.0, 110.0, 34.0, title), (70.0, 260.0, 22.0, &body), (70.0, 400.0, 20.0, more)]);
    }
    document
}

pub fn run(folder: &Folder, provider: &Provider) -> Translate {
    Translate::with(folder, provider).args(&["--source-lang", "en"]).variables(&READER)
}

/// An empty page has nothing to read: a letter with one is no scan whose language nobody can tell.
#[test]
fn an_empty_page_in_a_short_document_is_no_scan() {
    let mut document = pdf_store::new();
    document.new_page(PAPER).unwrap();
    draw_on_last(&mut document, |canvas| {
        canvas.text(&Run::new("The meeting is on Monday morning. Please bring your notes.", Point::new(72.0, 90.0), 12.0, SANS, [0.0; 3])).unwrap();
    });
    document.new_page(PAPER).unwrap();
    let (folder, provider) = (Folder::of("letter", &document), Stub::default().start());
    Translate::with(&folder, &provider).variables(&READER).succeed();
    assert!(folder.results().text().contains("[VI] The meeting"));
    assert!(folder.results().result()["unread_pages"].is_null());
}

/// The user's text counts as long as it is there. Without it the translation of the model is back, and nobody has to pay for it again.
#[test]
fn an_edit_of_a_slide_is_never_taken_for_the_models_translation() {
    let (folder, provider) = (Folder::of("slides", &slides(&["Quarterly revenue report"])), Stub::default().start());
    run(&folder, &provider).succeed();
    let (results, sent) = (folder.results(), provider.count());
    let record = results.records().remove(0);
    assert!(record["dst_raw"].as_str().unwrap().contains("Quarterly"));
    // a translation of an older program may not know the texts of pictures
    let mut memory = results.json("translations.json");
    assert!(memory["items"].as_object_mut().unwrap().remove(record["source_key"].as_str().unwrap()).is_some());
    std::fs::write(results.path("translations.json"), memory.to_string()).unwrap();
    results.edit(&[(&record, "Báo cáo SUATAY")]);
    run(&folder, &provider).args(&["--rebuild"]).succeed();
    assert!(results.text().contains("SUATAY"));
    for name in ["translations.json", "imagepage-cache.json"] {
        let file = std::fs::read_to_string(results.path(name)).unwrap_or_default();
        assert!(!file.contains("SUATAY"), "{name}: {file}");
    }
    std::fs::remove_file(results.path("overrides.json")).unwrap();
    run(&folder, &provider).args(&["--rebuild"]).succeed();
    let text = results.text().replace('\n', " ");
    assert!(text.contains("Quarterly revenue report") && !text.contains("SUATAY"), "{text}");
    assert!(provider.count() > sent, "the lost memory is paid for, and nothing else");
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

pub fn fixture(name: &str) -> PdfDocument {
    open(&Path::new(FIXTURES).join(format!("{name}.pdf")))
}

pub const PAPER: Size = Size { width: 612.0, height: 792.0 };

/// A page of prose, as a scan shows it. `subject` tells its sentences from those of other pages.
pub fn add_scanned(document: &mut PdfDocument, subject: &str) {
    with_prose(subject, |lines| add_picture(document, PAPER, lines));
}

/// The same as a page that is stored on its side.
fn add_scanned_on_side(document: &mut PdfDocument, subject: &str) {
    document.new_page(Size::new(PAPER.height, PAPER.width)).unwrap();
    let mut object = document.load_pdf_page(document.page_count().unwrap() - 1).unwrap().object();
    object.dict_put("Rotate", document.new_int(90).unwrap()).unwrap();
    let image = with_prose(subject, |lines| picture_of(PAPER, lines));
    draw_on_last(document, |canvas| canvas.image(&image, &Rect::new(0.0, 0.0, PAPER.width, PAPER.height)).unwrap());
}

fn with_prose<T>(subject: &str, draw: impl FnOnce(&Lines<'_>) -> T) -> T {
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
    let season = |n: usize| format!("{subject} in {}", ["spring", "summer", "autumn", "winter", "March", "June"][n / sentences.len()]);
    let lines: Vec<String> = (0..44).map(|n| sentences[n % sentences.len()].replace("{}", &season(n))).collect();
    let place = |(n, line): (usize, &String)| (72.0, 70.0 + 13.5 * n as f32 + 10.0 * (n / 8) as f32, 11.0, line.clone());
    let lines: Vec<(f32, f32, f32, String)> = lines.iter().enumerate().map(place).collect();
    draw(&lines.iter().map(|(x, y, size, line)| (*x, *y, *size, line.as_str())).collect::<Vec<_>>())
}

/// Only the pages that were read are a scan. A contents page that has text keeps its numbers, and text its bold words.
#[test]
fn pages_with_text_beside_scanned_ones_are_no_scan() {
    let mut document = pdf_store::new();
    add_pages(&mut document, &contents_with_joined_numbers(), 0..1);
    add_scanned(&mut document, "the water level");
    add_pages(&mut document, &fixture("text"), 0..2);
    let (folder, provider) = (Folder::of("book", &document), Stub::default().start());
    run(&folder, &provider).succeed();
    let (results, result) = (folder.results(), folder.results().result());
    let pages = results.pages();
    assert!(result["ocr"].is_string() && result["image_pages"].is_null(), "the picture is read like a page of a book: {result}");
    assert_eq!(result["toc"]["pages"], json!([1]));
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
    assert_eq!(sources(&records, 3), sources(&alone.records(), 1), "with the marks of bold and italic words");
}

/// What the model was asked to translate on a page.
pub fn sources(records: &[Value], page: u64) -> Vec<String> {
    let of_page = records.iter().filter(|record| record["page"] == page);
    of_page.map(|record| record["src_raw"].as_str().unwrap().to_owned()).collect()
}

/// A few letters over the picture, such as the stamp of an archive, do not make a page one with text. They are not written twice.
#[test]
fn a_scanned_page_is_read_when_it_has_a_stamp_or_lies_on_its_side() {
    const STAMP: &str = "Archive copy 1";
    let mut document = pdf_store::new();
    add_scanned(&mut document, "the water level");
    draw_on_last(&mut document, |canvas| canvas.text(&Run::new(STAMP, Point::new(430.0, 40.0), 14.0, SANS, [0.0; 3])).unwrap());
    add_scanned_on_side(&mut document, "the harvest");
    add_pages(&mut document, &fixture("text"), 0..2);
    let (folder, provider) = (Folder::of("book", &document), Stub::default().start());
    run(&folder, &provider).succeed();
    let (results, result) = (folder.results(), folder.results().result());
    let records = results.records();
    let read = sources(&records, 1).join(" ");
    assert!(read.contains("the water level") && read.matches("Archive").count() <= 1, "{read}");
    let layer = pages_of(&results.named("ocr.pdf"));
    assert_eq!(layer[0].matches("Archive").count(), 1, "{}", layer[0]);
    assert!(sources(&records, 2).join(" ").contains("the harvest"), "{:?}", sources(&records, 2));
    assert!(result["unread_pages"].is_null(), "{result}");
    assert!(results.pages()[1].contains("[VI]"));
}

#[test]
fn a_page_that_nobody_read_is_reported() {
    let mut document = pdf_store::new();
    add_scanned_on_side(&mut document, "the harvest");
    add_pages(&mut document, &fixture("text"), 0..2);
    let (folder, provider) = (Folder::of("book", &document), Stub::default().start());
    let unread = || folder.results().result()["unread_pages"].clone();
    run(&folder, &provider).args(&["--ocr", "skip", "--pages", "1-2"]).succeed();
    assert_eq!(unread(), json!([1]));
    run(&folder, &provider).args(&["--append", "--pages", "3"]).succeed();
    assert_eq!(unread(), json!([1]), "the page is still not read");
    folder.results().edit(&[(&folder.results().paragraph(3), "Đoạn SUATAY")]);
    run(&folder, &provider).args(&["--rebuild"]).succeed();
    assert_eq!(unread(), json!([1]));
}

/// Nothing is missing when a picture has no text.
#[test]
fn a_photo_on_a_page_of_its_own_is_no_unread_page() {
    let mut document = pdf_store::new();
    add_picture(&mut document, PAPER, &[]);
    add_pages(&mut document, &fixture("text"), 0..2);
    let (folder, provider) = (Folder::of("book", &document), Stub::default().start());
    run(&folder, &provider).succeed();
    assert!(folder.results().result()["unread_pages"].is_null());
    folder.results().edit(&[(&folder.results().paragraph(2), "Đoạn SUATAY")]);
    run(&folder, &provider).args(&["--rebuild"]).succeed();
    assert!(folder.results().text().contains("SUATAY") && folder.results().result()["unread_pages"].is_null());
}

/// The user asks for every page to be read: pictures in a page with text give theirs, and the text that is there is not written twice.
#[test]
fn reading_a_page_with_text_adds_only_what_it_lacks() {
    let mut document = pdf_store::new();
    add_pages(&mut document, &fixture("text"), 0..1);
    let size = Size::new(300.0, 40.0);
    let image = picture_of(size, &[(10.0, 25.0, 12.0, "Written in the picture of a pump")]);
    draw_on_last(&mut document, |canvas| canvas.image(&image, &Rect::new(70.0, 20.0, 370.0, 60.0)).unwrap());
    let (folder, provider) = (Folder::of("text", &document), Stub::default().start());
    run(&folder, &provider).args(&["--ocr", "force"]).succeed();
    let layer = pages_of(&folder.results().named("ocr.pdf")).remove(0);
    let before = pages_of(&folder.pdf).remove(0);
    assert!(layer.contains("picture of a pump"), "{layer}");
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).count();
    assert_eq!(letters(&layer), letters(&before) + letters("Written in the picture of a pump"));
}

/// Writes the translation as if the paragraph had been read with other letters, as an older program did: under another key everywhere.
fn as_read_before(results: &Results, record: &Value, read: impl Fn(&str) -> String) -> Value {
    let (key, mut old) = (record["source_key"].as_str().unwrap(), record.clone());
    for name in ["src_text", "src_raw"] {
        old[name] = read(record[name].as_str().unwrap()).into();
    }
    assert_ne!(old["src_raw"], record["src_raw"]);
    let old_key = source_key(old["src_raw"].as_str().unwrap());
    old["source_key"] = old_key.as_str().into();
    let mut map = results.json("paragraphs.json");
    let records = map["paragraphs"].as_array_mut().unwrap();
    *records.iter_mut().find(|other| other["id"] == record["id"]).unwrap() = old.clone();
    std::fs::write(results.path("paragraphs.json"), map.to_string()).unwrap();
    let mut memory = results.json("translations.json");
    let items = memory["items"].as_object_mut().unwrap();
    let mut item = items.remove(key).unwrap();
    item["src"] = old["src_raw"].clone();
    items.insert(old_key, item);
    std::fs::write(results.path("translations.json"), memory.to_string()).unwrap();
    old
}

fn on_page(records: &[Value], page: u64) -> Vec<Value> {
    records.iter().filter(|record| record["page"] == page).cloned().collect()
}

/// Reading a page again finds other letters here and there. What was paid for and what the user wrote belong to the paragraph all the same;
/// where that is not certain, the user is told, and keeps the edit.
#[test]
fn paragraphs_that_are_read_differently_keep_their_edits_and_translations() {
    let mut document = pdf_store::new();
    add_scanned(&mut document, "the water level");
    let (scan, deck) = (Folder::of("scan", &document), Folder::of("slides", &slides(&["Quarterly revenue report"])));
    let provider = Stub::default().start();
    for (folder, layer) in [(&scan, Some("ocr.pdf")), (&deck, None)] {
        run(folder, &provider).succeed();
        let results = folder.results();
        let records = on_page(&results.records(), 1);
        assert!(records.len() >= 3, "{records:?}");
        let misread = |text: &str| text.replacen('e', "c", 1);
        let edited = as_read_before(&results, &records[0], misread);
        let other = as_read_before(&results, &records[1], misread);
        if let Some(layer) = layer {
            std::fs::remove_file(results.named(layer)).unwrap();
        } else {
            std::fs::remove_file(results.path("imagepage-cache.json")).unwrap();
        }
        results.edit(&[(&edited, "Đoạn SUATAY của người đọc")]);
        let (edits, sent) = (results.json("overrides.json"), provider.count());
        for _ in 0..2 {
            // the second time the page is known as it is read now
            run(folder, &provider).args(&["--rebuild"]).succeed();
            assert_eq!(provider.count(), sent, "nothing is paid for again");
            assert!(results.text().contains("SUATAY"), "{}", results.text());
            let now = results.records();
            for old in [&edited, &other] {
                let same = now.iter().find(|record| record["id"] == old["id"]).unwrap_or_else(|| panic!("{} is gone", old["id"]));
                assert_eq!((&same["source_key"], &same["src_text"]), (&old["source_key"], &old["src_text"]));
            }
            assert!(results.result()["override_rejected"].is_null());
            results.edit(&[(&edited, "Đoạn SUATAY của người đọc, lần hai")]);
        }
        results.edit(&[(&edited, "Đoạn SUATAY của người đọc")]);
        assert_eq!(results.json("overrides.json"), edits);

        // a text that is another one
        let lost = as_read_before(&results, &results.records()[2], |_| "Something that stands nowhere on this page".into());
        results.edit(&[(&lost, "SUAMAT")]);
        if let Some(layer) = layer {
            std::fs::remove_file(results.named(layer)).unwrap();
        }
        run(folder, &provider).args(&["--rebuild"]).succeed();
        let refused = results.result()["override_rejected"].clone();
        assert!(refused[0]["id"] == lost["id"] && refused[0]["reason"].as_str().unwrap().contains("trang 1"), "{refused}");
        assert!(!results.text().contains("SUAMAT"));
        assert_eq!(results.json("overrides.json")["items"][lost["id"].as_str().unwrap()]["translation"], "SUAMAT");
    }
}
