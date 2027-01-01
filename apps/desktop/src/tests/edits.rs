//! Changing the translation: what the core accepts, and what waits for a rebuild. The rules are the core's, whose cases these
//! tests read.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use desktop_core::contracts::overrides::OverrideItem;
use desktop_core::sidecar_files::UserTerm;
use serde_json::{Value, json};

use crate::edits::glossary::{Row, changed, in_text, merge, set};
use crate::edits::guard::{Problem, explain, norm_term, problem, readable, strip, token_label};
use crate::edits::pending::{Fate, fate, keys_with, not_of_the_machine};
use crate::edits::term_match::{Occurrence, occurrence, searchable};
use crate::reader::paragraph_map::ParagraphMap;
use crate::reader::preview::{paper_and_ink, plain};

fn cases(file: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/contracts/fixtures").join(file);
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn terms(rows: &[(&str, &str)]) -> Vec<UserTerm> {
    rows.iter().map(|(source, target)| UserTerm { source: (*source).into(), target: (*target).into() }).collect()
}

// ---------- The rules of the core ----------

#[test]
fn an_edit_is_refused_when_the_core_refuses_it() {
    let file = cases("override-guard-cases.json");
    assert!(list(&file["cases"]).len() > 50);
    for case in list(&file["cases"]) {
        let text = case["text"].as_str().unwrap();
        assert_eq!(strip(text), case["strip"].as_str().unwrap(), "{case}");
        let Some(source) = case["source"].as_str() else { continue };
        assert_eq!(problem(source, strip(text)).map(Problem::code), case["stripped"].as_str(), "{case}");
    }
}

#[test]
fn a_term_is_found_where_the_core_finds_it() {
    let file = cases("term-match-cases.json");
    for case in list(&file["cases"]) {
        let found = occurrence(case["term"].as_str().unwrap(), &searchable(case["text"].as_str().unwrap()));
        let found = found.map(|occurrence| if occurrence == Occurrence::Word { "word" } else { "inside" });
        assert_eq!(found, case["expected"].as_str(), "{case}");
    }
}

#[test]
fn what_waits_for_a_rebuild_is_what_the_core_would_rebuild() {
    let file = cases("pending-changes-cases.json");
    let memory: BTreeMap<String, String> = serde_json::from_value(file["memory"].clone()).unwrap();
    for case in list(&file["cases"]) {
        let records: Vec<Value> = list(&file["records"])
            .iter()
            .map(|record| {
                let mut record = record.clone();
                if let Some(text) = case["records_override"].get(record["id"].as_str().unwrap()) {
                    record["dst_raw"] = text.clone();
                }
                for (key, value) in [("kind", json!("body")), ("src_box", json!([0, 0, 1, 1])), ("dst_boxes", json!([])), ("dst_text", json!("")), ("src_text", json!(""))] {
                    record[key] = value;
                }
                record
            })
            .collect();
        let map = ParagraphMap::parse(&json!({"version": 1, "paragraphs": records})).unwrap();
        let edits: Vec<OverrideItem> = case["overrides"]
            .as_object()
            .unwrap()
            .values()
            .map(|edit| OverrideItem {
                source_key: edit["source_key"].as_str().unwrap().into(),
                src_text: String::new(),
                translation: edit["translation"].as_str().unwrap().into(),
            })
            .collect();
        let of = |key: &str| -> Vec<UserTerm> {
            list(&case[key]).iter().map(|term| UserTerm { source: term[0].as_str().unwrap().into(), target: term[1].as_str().unwrap().into() }).collect()
        };
        let keys: HashSet<&str> = edits.iter().map(|edit| edit.source_key.as_str()).collect();
        let edited: BTreeSet<String> = edits.iter().filter(|edit| fate(&map, edit) == Fate::Waits).map(|edit| edit.source_key.clone()).collect();
        let restored: BTreeSet<String> =
            not_of_the_machine(&map, &memory).into_iter().map(|(key, _)| key).filter(|key| !keys.contains(key.as_str())).collect();
        let changed = changed(&of("user_terms"), &of("applied_terms"));
        let with_term: BTreeSet<String> = keys_with(&map, &changed.iter().map(String::as_str).collect::<Vec<_>>()).into_iter().map(str::to_owned).collect();
        let expected = |key: &str| -> BTreeSet<String> { serde_json::from_value(case["expected"][key].clone()).unwrap() };
        assert_eq!(edited, expected("edited_keys"), "{case}");
        assert_eq!(restored, expected("restored_keys"), "{case}");
        assert_eq!(changed.into_iter().collect::<BTreeSet<_>>(), expected("terms"), "{case}");
        assert_eq!(with_term, expected("term_keys"), "{case}");
    }
}

#[test]
fn a_refusal_names_what_is_missing_and_what_is_too_much() {
    let source = "{v1}Value is 3.5 of 10 <b>here</b>";
    assert_eq!(explain(source, "{v1}Giá trị 3,5 trên 10 <b>đây</b>"), None);
    let why = explain(source, "Giá trị 3,5 trên 10 <b>đây</b> <i>").unwrap();
    assert!(why.contains("đang thiếu {v1}; có thêm <i>"), "{why}");
    let why = explain(source, "{v1}Giá trị 3,5 trên 11 <b>đây</b>").unwrap();
    assert!(why.starts_with("Thiếu số 10 có trong bản gốc; có thêm số 11 không có trong bản gốc."), "{why}");
    assert!(explain(source, " \n").unwrap().contains("đang trống"));
}

#[test]
fn the_core_s_words_are_made_readable() {
    assert_eq!(["{v12}", "<b>", "</b>", "<style id='2'>", "</style>"].map(token_label), ["ƒ12", "B", "/B", "kiểu 2", "/kiểu"]);
    assert_eq!(token_label("[[một dấu rất là dài của lõi]]"), "[[một dấu rất là …");
    assert_eq!(readable("Với {v1}  thì <style id='2'>đúng</style>"), "Với ƒ1 thì đúng");
    assert_eq!(norm_term("  Neural \n Network "), "neural network");
}

// ---------- Terms ----------

#[test]
fn the_user_s_terms_take_the_place_of_the_core_s() {
    let base = terms(&[("Attention", "chú ý"), ("layer", "lớp"), ("", "x")]);
    let rows = merge(&base, &terms(&[("attention", "sự chú ý"), ("token", "từ tố")]));
    let row = |source: &str, target: &str, base: Option<&str>, edited| Row { source: source.into(), target: target.into(), base: base.map(Into::into), edited };
    let expected = [row("attention", "sự chú ý", Some("chú ý"), true), row("layer", "lớp", Some("lớp"), false), row("token", "từ tố", None, true)];
    assert_eq!(rows, expected);

    // Back to what the core found: no line of the user's is needed.
    let user = set(&[], &base, "attention", "sự chú ý").unwrap();
    assert_eq!(user, terms(&[("Attention", "sự chú ý")]));
    assert_eq!(set(&user, &base, "ATTENTION", " chú ý "), Some(Vec::new()));
    assert_eq!(set(&user, &base, "attention", "  "), None);

    // Only the words of a text, not what stands inside others.
    let found = in_text("The factor of attention layers", &terms(&[("actor", "diễn viên"), ("layer", "lớp")]), &user);
    assert_eq!(found.iter().map(|row| row.target.as_str()).collect::<Vec<_>>(), ["lớp", "sự chú ý"]);
}

// ---------- The text over the page ----------

#[test]
fn a_new_text_takes_the_formulas_from_the_page() {
    let (raw, shown) = ("BERT{v1}(Ens.{v2}TriviaQA) <style id='3'>86.2 92.2</style>", "BERTLARGE (Ens. + TriviaQA) 86.2 92.2");
    assert_eq!(plain("Mô hình BERT{v1} cộng{v2}\n<style id='3'>86.2 92.2</style>", raw, shown), "Mô hình BERTLARGE cộng+ 86.2 92.2");
    assert_eq!(plain("Với {v1} bất kỳ", "Cho {v1} là số", "chữ khác hẳn"), "Với (công thức) bất kỳ");
    assert_eq!(plain("{v1} và {v2}", "{v1}{v2} là số", "xy là số"), "(công thức) và (công thức)");
    assert_eq!(plain("= {v1}", "{v1}", "x + y"), "= x + y");
}

#[test]
fn a_new_text_has_the_colours_of_the_old_one() {
    let look = |runs: &[(usize, [u8; 3])]| {
        let pixels = runs.iter().flat_map(|(n, pixel)| std::iter::repeat_n(*pixel, *n));
        let (paper, ink) = paper_and_ink(pixels);
        [paper, ink].map(|c| [c.b, c.g, c.r].map(|v| (v * 255.0).round() as u8))
    };
    assert_eq!(look(&[(90, [90, 40, 20]), (10, [255; 3])]), [[90, 40, 20], [255; 3]]);
    // No text there: whatever can be read.
    assert_eq!(look(&[(50, [255; 3])])[1], [0; 3]);
    assert_eq!(look(&[(50, [10; 3])])[1], [255; 3]);
}
