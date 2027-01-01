//! The paragraph map and the memory that a translation leaves for the app.

use std::collections::HashSet;

use mupdf::pdf::PdfDocument;
use serde_json::{Value, json};
use twinlex_engine::drawing::area_of;
use twinlex_engine::memory::source_key;

use crate::command::Translate;
use crate::documents::{Folder, Results, contents_with_joined_numbers, open};
use crate::drawing::{PageText, holds_point, middle};
use crate::stub::Stub;

fn boxes(record: &Value) -> Vec<[f64; 4]> {
    let targets = record["dst_boxes"].as_array().unwrap();
    targets.iter().chain([&record["src_box"]]).map(|place| serde_json::from_value(place.clone()).unwrap()).collect()
}

/// The ids are unique, the boxes lie on the page, and the memory knows every paragraph.
fn assert_map(results: &Results) {
    let (records, remembered) = (results.records(), results.remembered());
    assert_eq!(records.iter().map(|record| record["id"].as_str().unwrap()).collect::<HashSet<_>>().len(), records.len());
    for record in &records {
        let id = record["id"].as_str().unwrap();
        assert!(id.starts_with(&format!("p{}-", record["page"])), "{id}");
        assert!(remembered.contains_key(record["source_key"].as_str().unwrap()), "{id} is not in the memory");
        assert!(["src_text", "dst_text", "src_raw", "dst_raw"].iter().all(|key| !record[key].as_str().unwrap().is_empty()), "{record}");
        for [x0, y0, x1, y1] in boxes(record) {
            assert!(0.0 <= x0 && x0 < x1 && x1 <= 1.0 && 0.0 <= y0 && y0 < y1 && y1 <= 1.0, "{record}");
        }
    }
}

/// The words of most paragraphs are really in their box on the original page.
fn assert_boxes_hold_their_text(pdf: &PdfDocument, records: &[Value]) {
    let long_words = |text: &str| -> HashSet<String> {
        text.to_lowercase().split(|c: char| !c.is_ascii_lowercase()).filter(|word| word.len() >= 4).map(str::to_owned).collect()
    };
    let is_elsewhere = |record: &&Value| {
        let page = pdf.load_pdf_page(record["page"].as_i64().unwrap() as i32 - 1).unwrap();
        let area = area_of(&page, &serde_json::from_value(record["src_box"].clone()).unwrap()).unwrap();
        let words = PageText::read(&page).unwrap().words();
        let inside = words.iter().filter(|word| holds_point(&area, middle(&word.bounds))).map(|word| word.text.as_str());
        let (found, wanted) = (long_words(&inside.collect::<Vec<_>>().join(" ")), long_words(record["src_text"].as_str().unwrap()));
        found.intersection(&wanted).count() * 2 < wanted.len()
    };
    let elsewhere: Vec<_> = records.iter().filter(is_elsewhere).map(|record| &record["id"]).collect();
    assert!(elsewhere.len() <= (records.len() / 20).max(1), "{elsewhere:?} of {}", records.len());
}

#[test]
fn a_translation_leaves_a_map_and_a_memory_of_its_paragraphs() {
    let (paper, provider) = (Folder::paper(), Stub::default().start());
    Translate::with(&paper, &provider).args(&["--pages", "1-2"]).succeed();
    let (results, result) = (paper.results(), paper.results().result());
    let records = results.records();
    assert!(records.len() > 12 && result["paragraph_count"] == records.len(), "{} {}", records.len(), result["paragraph_count"]);
    assert_eq!(result["paragraph_map_llm_items"], 0);
    assert!(result.get("paragraph_map_error").is_none());
    assert_eq!(records.iter().map(|record| record["page"].as_u64().unwrap()).collect::<HashSet<_>>(), HashSet::from([1, 2]));
    assert_map(&results);
    assert_boxes_hold_their_text(&open(&paper.pdf), &records);

    let of_a_run = ["run.log", "result.json", "runs.jsonl", "paragraphs.json", "translations.json", "glossary-user.applied.json"];
    let of_the_paper = ["paper.vi.mono.pdf", "paper.glossary.csv", "paper.glossary.report.json"];
    let names: Vec<String> = results.names().into_iter().collect();
    let mut wanted = [&of_a_run[..], &of_the_paper].concat();
    wanted.sort_unstable();
    assert_eq!(names, wanted, "nothing of the work is left");
    assert_eq!(result["outputs"], json!([dunce::canonicalize(results.translated()).unwrap()]));
    let text = results.text();
    assert!(!text.contains("paragraph[") && !text.contains("pagenumber:"), "no debugging text");
}

/// The engine only sees the chosen page, and still knows which one it is.
#[test]
fn a_page_in_the_middle_keeps_its_number() {
    let (paper, provider) = (Folder::paper(), Stub::default().start());
    Translate::with(&paper, &provider).args(&["--pages", "3"]).succeed();
    let records = paper.results().records();
    assert!(records.len() > 4 && records.iter().all(|record| record["page"] == 3));
    assert_map(&paper.results());
    assert_boxes_hold_their_text(&open(&paper.pdf), &records);
}

#[test]
fn the_rows_of_a_contents_page_are_its_paragraphs() {
    let provider = Stub::default().start();
    let contents = Folder::fixture("toc");
    Translate::with(&contents, &provider).succeed();
    let (records, result) = (contents.results().records(), contents.results().result());
    assert_eq!(result["toc"]["pages"], json!([1]));
    assert!(result["toc"].get("rows").is_none(), "the rows belong to the map");
    assert!(records.len() >= 10 && records.iter().all(|record| record["kind"] == "toc"), "{}", records.len());
    assert!(records.iter().any(|row| row["src_text"] == "Introduction" && row["source_key"] == source_key("Introduction")));
    assert!(records.iter().all(|row| row["dst_boxes"] == json!([row["src_box"]])), "drawn in its own place");
    assert_map(&contents.results());

    let joined = Folder::of("joined", &contents_with_joined_numbers());
    Translate::with(&joined, &provider).succeed();
    let rows = joined.results().records();
    let row = rows.iter().find(|row| row["src_text"] == "1 Introduction").expect("the number belongs to the title");
    assert!(row["dst_text"].as_str().unwrap().starts_with("1 "), "{row}");
    assert_eq!(row["source_key"], source_key("Introduction"), "the number is not translated");
}
