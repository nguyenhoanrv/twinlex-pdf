//! Slides: pages that are a picture each, which are painted over and written again.

use std::collections::BTreeSet;
use std::time::Duration;

use mupdf::pdf::PdfDocument;
use mupdf::{Point, Rect};
use serde_json::{Value, json};
use twinlex_engine::drawing::{Face, Run};
use twinlex_engine::pdf_store;

use crate::command::{MODEL, Translate};
use crate::documents::{Folder, Results, add_pages, marked, open};
use crate::drawing::PageText;
use crate::pictures::{READER, SANS, SLIDE, add_picture, draw_on_last, fixture, photograph, run, slides, sources};
use crate::stub::Stub;

fn pages_with(records: &[Value], kind: &str) -> BTreeSet<u64> {
    records.iter().filter(|record| record["kind"] == kind).map(|record| record["page"].as_u64().unwrap()).collect()
}

/// The two pages of `text.pdf` and a slide.
fn mixed() -> PdfDocument {
    let mut document = pdf_store::new();
    add_pages(&mut document, &fixture("text"), 0..2);
    add_pages(&mut document, &slides(&["Quarterly revenue report"]), 0..1);
    document
}

fn assert_map_of_pictures(results: &Results) {
    let (records, remembered) = (results.records(), results.remembered());
    let ids: BTreeSet<_> = records.iter().map(|record| record["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), records.len());
    for record in records.iter().filter(|record| record["kind"] == "image") {
        assert!(remembered.contains_key(record["source_key"].as_str().unwrap()), "not in the memory: {record}");
        let boxes: Vec<[f64; 4]> = [&record["src_box"], &record["dst_boxes"][0]].map(|place| serde_json::from_value(place.clone()).unwrap()).into();
        for [x0, y0, x1, y1] in boxes {
            assert!(0.0 <= x0 && x0 < x1 && x1 <= 1.0 && 0.0 <= y0 && y0 < y1 && y1 <= 1.0, "{record}");
        }
        assert!(record["dst_text"].as_str().is_some_and(|text| !text.is_empty() && !text.contains("<b>")), "{record}");
    }
}

#[test]
fn a_deck_is_written_again_in_vietnamese() {
    let (deck, provider) = (Folder::fixture("slides"), Stub::default().start());
    let ended = run(&deck, &provider).succeed();
    assert_eq!(ended.stages(), ["ocr", "glossary", "translate"]);
    ["ocr", "glossary", "translate"].iter().for_each(|stage| ended.assert_progress(stage));
    ended.assert_costs();

    let (results, result) = (deck.results(), deck.results().result());
    assert_eq!((&result["image_pages"], &result["image_mode"]), (&json!([1, 2]), &json!("auto")));
    assert_eq!(result["layout_warnings"], json!([]));
    assert!(result["timing"]["vision_s"].is_f64() && result["timing"]["render_s"].is_f64(), "{}", result["timing"]);
    let records = results.records();
    assert_eq!((pages_with(&records, "image"), records.len()), (BTreeSet::from([1, 2]), 8), "nothing else is on these pages");
    assert_eq!(result["paragraph_count"], 8);
    assert!(result.get("paragraph_map_llm_items").is_none(), "the other engine had nothing to do");
    assert_map_of_pictures(&results);
    for (page, line) in [(0, "[VI] Why route paragraphs?"), (0, "[VI] Captions and tables need different"), (1, "[VI] Results at a glance")] {
        assert!(results.pages()[page].contains(line), "{line}: {}", results.pages()[page]);
    }

    let (before, after) = (open(&deck.pdf), open(&results.translated()));
    assert_eq!(after.page_count().unwrap(), 2);
    for page in 0..2 {
        let [before, after] = [&before, &after].map(|document| document.load_page(page).unwrap().bounds().unwrap());
        assert!((before.width() - after.width()).abs() < 0.01 && (before.height() - after.height()).abs() < 0.01, "{before:?} {after:?}");
    }
    // a page without text of its own is easily taken for a document nobody has translated
    let again = Folder::of("slides", &open(&results.translated()));
    run(&again, &provider).run().assert_failed("đã là một bản dịch");
}

/// The lines of a paragraph are one text for the model, and the letters look like those in the picture.
#[test]
fn a_slide_keeps_its_paragraphs_and_the_look_of_its_letters() {
    let serif = Face { is_serif: true, is_bold: true };
    let bold = Face { is_bold: true, ..SANS };
    let mut drawn = pdf_store::new();
    drawn.new_page(SLIDE).unwrap();
    draw_on_last(&mut drawn, |canvas| {
        canvas.fill(&Rect::new(0.0, 0.0, SLIDE.width, SLIDE.height), [0.98, 0.98, 0.95]);
        let mut put = |x: f32, y: f32, size: f32, text: &str, face| canvas.text(&Run::new(text, Point::new(x, y), size, face, [0.1, 0.1, 0.2])).unwrap();
        put(70.0, 100.0, 40.0, "A river without water", serif);
        put(70.0, 220.0, 24.0, "The villages near the river have moved their", SANS);
        put(70.0, 252.0, 24.0, "fields twice, and every family keeps enough", SANS);
        put(70.0, 284.0, 24.0, "grain for a year.", SANS);
        put(70.0, 420.0, 24.0, "Warning signs come early", bold);
    });
    let image = photograph(&drawn);
    let mut deck = pdf_store::new();
    deck.new_page(SLIDE).unwrap();
    draw_on_last(&mut deck, |canvas| canvas.image(&image, &Rect::new(0.0, 0.0, SLIDE.width, SLIDE.height)).unwrap());
    let (deck, provider) = (Folder::of("river", &deck), Stub::default().start());
    run(&deck, &provider).succeed();
    let results = deck.results();
    let body = "The villages near the river have moved their fields twice, and every family keeps enough grain for a year.";
    assert_eq!(sources(&results.records(), 1), ["A river without water", body, "Warning signs come early"]);

    let text = PageText::read(&open(&results.translated()).load_page(0).unwrap()).unwrap();
    let style = |word: &str| {
        let span = text.spans().find(|span| span.text.contains(word)).unwrap_or_else(|| panic!("{word} is missing"));
        (span.font.clone(), span.size)
    };
    for (word, font, size) in [("river without", "NotoSerifBold", 40.0), ("villages", "NotoSans", 24.0), ("Warning", "NotoSansBold", 24.0)] {
        let (found, found_size) = style(word);
        assert!(found.ends_with(font), "{word}: {found}");
        assert!((0.7 * size..=1.15 * size).contains(&found_size), "{word}: {found_size}");
    }
}

/// What the first run has paid for is used by the next ones, also when the user changes a text.
#[test]
fn a_deck_is_rebuilt_with_an_edit_for_nothing() {
    let (deck, provider) = (Folder::of("slides", &slides(&["Quarterly revenue report", "Plans for the winter"])), Stub::default().start());
    run(&deck, &provider).succeed();
    let (results, sent) = (deck.results(), provider.count());
    run(&deck, &provider).succeed();
    let records = results.records();
    assert_eq!(results.result()["proxy_stats"]["llm_items"], 0);
    assert_map_of_pictures(&results);
    let record = records.iter().find(|record| record["page"] == 2).unwrap();
    results.edit(&[(record, &marked(record, "[SUATAY]"))]);
    run(&deck, &provider).args(&["--rebuild"]).succeed();
    let after = results.records();
    let changed = after.iter().find(|other| other["id"] == record["id"]).unwrap();
    assert!(changed["dst_text"].as_str().unwrap().starts_with("[SUATAY]"), "{changed}");
    let pages = results.pages();
    assert!(pages[1].contains("[SUATAY]") && !pages[0].contains("[SUATAY]") && pages[0].contains("[VI]"), "{pages:?}");
    let asked_twice = provider.requests()[sent..].iter().filter(|request| request.contains("Quarterly")).count();
    assert_eq!(asked_twice, 0, "only the table of terms may be asked for again");

    let before = provider.count();
    run(&deck, &provider).args(&["--ignore-cache"]).succeed();
    assert!(provider.requests()[before..].iter().any(|request| request.contains("Quarterly")), "the user wants a new translation");
}

#[test]
fn text_and_slides_in_one_document_are_both_translated() {
    let (folder, provider) = (Folder::of("mixed", &mixed()), Stub::default().start());
    let ended = run(&folder, &provider).succeed();
    assert_eq!(ended.stages(), ["ocr", "glossary", "translate"]);
    ended.assert_progress("translate");
    let results = folder.results();
    let assert_both = || {
        let (result, records, pages) = (results.result(), results.records(), results.pages());
        assert_eq!((&result["image_pages"], &result["paragraph_map_llm_items"]), (&json!([3]), &json!(0)));
        assert_eq!((pages_with(&records, "body"), pages_with(&records, "image")), (BTreeSet::from([1, 2]), BTreeSet::from([3])));
        assert_map_of_pictures(&results);
        assert_eq!(pages.len(), 3);
        for (page, words) in [(0, "Sparse Routing"), (1, "The router makes mistakes"), (2, "Customers of region")] {
            assert!(pages[page].contains(words) && pages[page].contains("[VI]"), "page {}: {}", page + 1, pages[page]);
        }
        results.assert_tidy();
    };
    assert_both();
    let (sent, records) = (provider.count(), results.records());
    let slide = records.iter().find(|record| record["page"] == 3).unwrap();
    results.edit(&[(&results.paragraph(1), "Đoạn SUAMOT"), (slide, "Khối SUAHAI")]);
    run(&folder, &provider).args(&["--rebuild"]).succeed();
    assert_both();
    assert_eq!(provider.count(), sent);
    assert!(results.pages()[0].contains("SUAMOT") && results.pages()[2].contains("SUAHAI"));
}

#[test]
fn a_slide_joins_the_book_it_belongs_to() {
    let (folder, provider) = (Folder::of("mixed", &mixed()), Stub { tag: "ZALPHA", ..Stub::default() }.start());
    run(&folder, &provider).args(&["--pages", "1-2"]).succeed();
    provider.tag("ZBETA");
    run(&folder, &provider).args(&["--append", "--pages", "3"]).succeed();
    let (results, result) = (folder.results(), folder.results().result());
    assert_eq!((&result["image_pages"], &result["pages"]), (&json!([3]), &Value::Null), "the whole book is translated");
    let records = results.records();
    assert_eq!((pages_with(&records, "body"), pages_with(&records, "image")), (BTreeSet::from([1, 2]), BTreeSet::from([3])));
    let pages = results.pages();
    assert!(pages[0].contains("ZALPHA") && pages[2].contains("ZBETA") && !pages[2].contains("ZALPHA"), "{pages:?}");
    results.assert_tidy();

    let (sent, slide) = (provider.count(), records.iter().find(|record| record["page"] == 3).unwrap());
    results.edit(&[(slide, "Khối SUATAY")]);
    run(&folder, &provider).args(&["--rebuild"]).succeed();
    assert!(results.pages()[2].contains("SUATAY") && results.pages()[2].contains("ZBETA"));
    assert_eq!(provider.count(), sent, "the page that was added is known too");
}

#[test]
fn a_text_whose_answer_is_cut_stays_as_it_was() {
    let deck = Folder::of("slides", &slides(&["Quarterly revenue report"]));
    run(&deck, &Stub { cut: Some("Customers"), ..Stub::default() }.start()).succeed();
    let results = deck.results();
    let (text, records) = (results.text().replace('\n', " "), results.records());
    assert!(text.contains("[VI] Quarterly revenue report"), "the other texts of the page are translated: {text}");
    assert!(!text.contains("[VI] Customers"), "{text}");
    let remembered = results.remembered();
    assert!(!remembered.values().any(|(source, _)| source.contains("Customers")), "half an answer is not remembered");
    assert!(records.iter().all(|record| !record["dst_raw"].as_str().unwrap().contains("[VI] Customers")));
}

/// A provider that fails does not leave a page half in English: the run ends, and the next one goes on with what is paid for.
#[test]
fn a_deck_goes_on_where_the_provider_failed() {
    let deck = Folder::of("slides", &slides(&["Quarterly revenue report", "Plans for the winter"]));
    let failing = Stub { fails_at: Some("Plans for the winter"), ..Stub::default() }.start();
    let table = deck.write("terms.csv", "source,target,tgt_lng\nrevenue,doanh thu,vi\n");
    let ended = run(&deck, &failing).args(&["--qps", "1"]).file("--glossary", &table).run();
    assert_eq!((ended.code, &ended.last()["type"]), (Some(1), &json!("error")), "{}", ended.stderr);
    assert!(!deck.results().translated().exists());
    let provider = Stub::default().start();
    run(&deck, &provider).file("--glossary", &table).succeed();
    let asked = provider.requests().join("\n");
    assert!(asked.contains("Plans for the winter") && !asked.contains("Quarterly revenue report"), "{asked}");
    let pages = deck.results().pages();
    assert!(pages[0].contains("[VI] Quarterly") && pages[1].contains("[VI] Plans"), "{pages:?}");
}

#[test]
fn a_deck_that_is_cancelled_stops_at_once() {
    let titles = ["Quarterly revenue report", "Plans for the winter", "People and places", "What comes next"];
    let (deck, slow) = (Folder::of("slides", &slides(&titles)), Stub { delay: Duration::from_secs(2), ..Stub::default() }.start());
    for stage in ["ocr", "translate"] {
        let out = deck.beside(stage);
        // one page after another, so that the work is not over before the signal
        let mut running = Translate::at(&deck.pdf, &out, &slow.url(), MODEL)
            .args(&["--source-lang", "en", "--qps", "1"])
            .variables(&READER)
            .start();
        running.until_progress(stage);
        running.cancel();
        let results = Results::of(&out, &deck.pdf);
        assert_eq!(results.result()["status"], "cancelled", "{stage}");
        results.assert_tidy();
    }
}

/// Japanese has no spaces between words, and lines of a paragraph are joined without one.
#[test]
fn a_japanese_slide_is_read_and_translated() {
    let mut document = pdf_store::new();
    add_picture(&mut document, SLIDE, &[(70.0, 110.0, 36.0, "機械学習の設計"), (70.0, 260.0, 24.0, "文章の品質を保ちながら計算量を"), (70.0, 292.0, 24.0, "半分以下に抑えることができた。")]);
    let (deck, provider) = (Folder::of("slides", &document), Stub::default().start());
    Translate::with(&deck, &provider).args(&["--source-lang", "ja"]).variables(&READER).succeed();
    let results = deck.results();
    assert_eq!(sources(&results.records(), 1), ["機械学習の設計", "文章の品質を保ちながら計算量を半分以下に抑えることができた。"]);
    assert!(provider.requests().iter().any(|request| request.contains("Hepburn") && request.contains("機械学習の設計")));
    assert!(results.text().contains("[VI] 機械学習の設計"), "{}", results.text());
}
