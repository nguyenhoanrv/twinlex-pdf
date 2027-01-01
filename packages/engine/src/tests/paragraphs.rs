use std::collections::{HashMap, HashSet};
use std::path::Path;

use chrono::Local;
use serde_json::{Value, json};

use crate::memory::source_key;
use crate::paragraphs::{Generator, SourcePage, SourceParagraph, Translation, place_of, records, title, write};

const CROP: [f64; 4] = [0.0, 0.0, 600.0, 800.0];

fn paragraph(id: &str, text: &str) -> SourceParagraph {
    SourceParagraph { id: id.into(), place: [0.1, 0.2, 0.5, 0.3], text: text.into(), layout_label: "text".into() }
}

fn page(number: u32, texts: &[&str]) -> SourcePage {
    let paragraphs = texts.iter().enumerate().map(|(i, text)| paragraph(&format!("{number}-{i}"), text)).collect();
    SourcePage { number, paragraphs }
}

fn translation(group: usize, source: &str, output: &str) -> Translation {
    Translation { group, source: source.into(), output: output.into(), page_text: source.into(), formulas: HashMap::new() }
}

fn made(pages: &[SourcePage], translations: &[Translation]) -> Vec<Value> {
    records(pages, translations, &HashMap::new())
}

fn column<'a>(records: &'a [Value], name: &str) -> Vec<&'a str> {
    records.iter().map(|record| record[name].as_str().unwrap()).collect()
}

#[test]
fn places_are_parts_of_the_crop_box_from_its_top_left_corner() {
    assert_eq!(place_of([60.0, 700.0, 300.0, 780.0], CROP), Some([0.1, 0.025, 0.5, 0.125]));
    assert_eq!(place_of([110.0, 110.0, 210.0, 210.0], [100.0, 100.0, 300.0, 500.0]), Some([0.05, 0.725, 0.55, 0.975]), "moved crop box");
    assert_eq!(place_of([-20.0, -5.0, 700.0, 900.0], CROP), Some([0.0, 0.0, 1.0, 1.0]), "what lies outside is cut off");
    assert_eq!(place_of([0.0, 0.0, 1.0, 1.0], [5.0, 5.0, 5.0, 9.0]), None, "a page without an area");
}

#[test]
fn every_translated_paragraph_is_in_the_map_with_its_own_translation() {
    // the same text twice on a page, a label nobody translated, a paragraph across two pages, and a text that is on both pages
    let pages = [page(0, &["Hello", "Table 1", "Table 1", "E"]), page(1, &["tail of para", "Hello"])];
    let translations = [
        translation(0, "Hello", "[VI] Xin chào"),
        translation(0, "Table 1", "[VI] Bảng 1"),
        translation(0, "Table 1", "[VI] Bảng 1"),
        translation(1, "Hello", "[VI] Chào lại"),
        translation(1, "tail of para", "[VI] đoạn vắt trang"),
    ];
    let drawn = HashMap::from([("0-0".to_owned(), [0.1, 0.2, 0.3, 0.25]), ("0-1".into(), [0.1, 0.4, 0.3, 0.45])]);
    let records = records(&pages, &translations, &drawn);
    assert_eq!(column(&records, "src_text"), ["Hello", "Table 1", "Table 1", "tail of para", "Hello"]);
    let translated = ["[VI] Xin chào", "[VI] Bảng 1", "[VI] Bảng 1", "[VI] đoạn vắt trang", "[VI] Chào lại"];
    assert_eq!(column(&records, "dst_text"), translated);
    let ids: HashSet<&str> = column(&records, "id").into_iter().collect();
    assert_eq!(ids.len(), 5, "the same text has two ids: {ids:?}");
    assert!(records[1]["id"].as_str().unwrap().starts_with("p1-02-") && records[4]["id"].as_str().unwrap().starts_with("p2-02-"));
    let first = &records[0];
    assert_eq!((&first["page"], &first["kind"], &first["layout_label"]), (&json!(1), &json!("body"), &json!("text")));
    assert_eq!(first["source_key"], source_key("Hello"));
    assert_eq!((&first["src_box"], &first["dst_boxes"]), (&json!([0.1, 0.2, 0.5, 0.3]), &json!([[0.1, 0.2, 0.3, 0.25]])));
    assert_eq!(records[2]["dst_boxes"], json!([records[2]["src_box"]]), "a translation nobody saw on the page lies where its source was");
}

#[test]
fn paragraphs_keep_their_id_from_run_to_run() {
    let run = || made(&[page(2, &["Table 1", "Table 1"])], &[translation(0, "Table 1", "a"), translation(0, "Table 1", "b")]);
    assert_eq!(column(&run(), "id"), column(&run(), "id"));
    assert_eq!(run()[0]["page"], 3, "a map of page 3 alone says page 3");
}

#[test]
fn a_paragraph_whose_characters_changed_their_order_is_still_found() {
    let with_page_text = |source: &str| Translation { page_text: source.into(), ..translation(0, source, "vi") };
    let moved = made(&[page(0, &["5 vol. 25, no. 1, 2001", "0.12"]), page(1, &["0.12"])], &[
        with_page_text("5 vol. 25, 2001 1, no."),
        Translation { group: 0, ..with_page_text("0.21") },
    ]);
    assert_eq!(moved.iter().filter(|record| record["page"] == 1).count(), 2);
    let exact = made(&[page(0, &["0.12", "0.21"])], &[with_page_text("0.21")]);
    assert_eq!(column(&exact, "id").len(), 1, "a paragraph that was not translated does not take the entry of another");
    assert!(exact[0]["id"].as_str().unwrap().starts_with("p1-01-"));
}

#[test]
fn the_translation_reads_like_the_page_and_keeps_its_raw_text() {
    let source = "{v1}<style id='2'>Value</style> {v2}";
    let output = " [VI] {v1}<style id='2'>Giá  trị</style> {v2}{v9} ";
    let formulas = HashMap::from([("1".to_owned(), "x+y".to_owned()), ("2".into(), "]".into())]);
    let record = made(&[page(0, &["x+yValue ]"])], &[Translation { page_text: "x+yValue ]".into(), formulas, ..translation(0, source, output) }]);
    assert_eq!(record[0]["dst_text"], "[VI] x+yGiá trị ]", "an unknown placeholder disappears");
    assert_eq!((&record[0]["src_raw"], &record[0]["dst_raw"]), (&json!(source), &json!(output.trim())));
    assert_eq!(record[0]["source_key"], source_key(source), "the key is that of the text with its placeholders");
}

#[test]
fn the_title_is_the_first_titles_of_page_one() {
    let record = |page: u32, label: &str, text: &str| json!({"page": page, "kind": "body", "layout_label": label, "src_text": text, "dst_text": format!("vi {text}")});
    let all = [record(1, "abandon", "arXiv"), record(1, "title", "A Study"), record(1, "title", "of Maps"), record(1, "text", "x"), record(1, "title", "1 Intro")];
    assert_eq!(title(&all), Some(("A Study of Maps".into(), "vi A Study vi of Maps".into())));
    assert_eq!(title(&[record(2, "title", "Late")]), None);
}

#[test]
fn the_file_names_its_pdf_and_the_rules_that_found_the_paragraphs() {
    let folder = tempfile::tempdir().unwrap();
    let path = write(folder.path(), "doc.pdf", &[json!({"id": "p1-01-a"})], Local::now(), Generator::Engine).unwrap();
    let map: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!((&map["version"], &map["source_pdf"], &map["paragraphs"][0]["id"]), (&json!(1), &json!("doc.pdf"), &json!("p1-01-a")));
    assert_eq!(map["generator"], Generator::Engine.text());
    assert!(chrono::DateTime::parse_from_rfc3339(map["run_started_at"].as_str().unwrap()).is_ok());
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1, "no temporary file stays");
}

#[test]
fn a_document_keeps_the_rules_that_found_its_paragraphs() {
    let with = |files: &[(&str, Value)]| {
        let folder = tempfile::tempdir().unwrap();
        files.iter().for_each(|(name, content)| std::fs::write(folder.path().join(name), content.to_string()).unwrap());
        Generator::of_translation(folder.path())
    };
    let (old, new) = (json!({"generator": "twinlex 0.1.0"}), json!({"generator": "twinlex-engine 0.1.0"}));
    let partial = |version: &str| json!({"fingerprint": {"version": version}});
    let good = json!({"status": "ok"});
    assert_eq!(Generator::of_translation(Path::new("/none")), Generator::Engine);
    assert_eq!(with(&[("paragraphs.json", old), ("result.json", good.clone())]), Generator::PythonCore);
    assert_eq!(with(&[("paragraphs.json", new.clone()), ("result.json", good.clone())]), Generator::Engine);
    assert_eq!(with(&[("result.json", good)]), Generator::PythonCore, "a translation without a map");
    assert_eq!(with(&[("result.json", json!({}))]), Generator::PythonCore, "a result from before there was a status");
    assert_eq!(with(&[("result.json", json!({"status": "error"}))]), Generator::Engine, "nothing was translated");
    assert_eq!(with(&[(".resume.json", partial("0.1.0"))]), Generator::PythonCore, "unfinished work of the Python core");
    assert_eq!(with(&[(".resume.json", partial("twinlex-engine 0.1.0"))]), Generator::Engine);
    assert_eq!(with(&[("paragraphs.json", new), (".resume.json", partial("0.1.0"))]), Generator::Engine, "the map counts first");
}
