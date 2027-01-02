use std::path::Path;
use std::sync::Mutex;

use serde_json::{Value, json};

use super::models::Script;
use crate::glossary::document::{chunks, flatten, split_references};
use crate::glossary::table::{Terms, add_terms, for_babeldoc, read_rows, write_rows};
use crate::glossary::terms::{apply_review, merge};
use crate::glossary::{Job, fingerprint, is_reusable, merge_reports, report_path, sha256_hex, sha256_of};
use crate::resume::Resume;

fn core_table() -> &'static str {
    crate::source_lang::core_table("en")
}

fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(source, target)| ((*source).to_owned(), (*target).to_owned())).collect()
}

#[test]
fn the_list_of_references_gives_no_terms() {
    let body = ["Intro text. ".repeat(30) + "\nMore body.\n", "Method text. ".repeat(30) + "\nResults here.\n"];
    let with = |more: &[&str]| -> Vec<String> { body.iter().cloned().chain(more.iter().map(|page| (*page).to_owned())).collect() };
    let (kept, removed) = split_references(&with(&["References\n[1] A. Author. A paper. 2017.\n[2] B. Author. 2018.\n"]), "en");
    assert!(kept.len() == 3 && !kept.concat().contains("Author") && removed.contains("Author") && kept[1].contains("Results here"));

    let (kept, _) =
        split_references(&with(&["References\n[1] A. Author. 2017.\n", "A Additional Details\nMore appendix words here.\n"]), "en");
    assert!(kept.concat().contains("More appendix words") && !kept.concat().contains("A. Author"), "an appendix stays");

    let in_a_sentence = vec!["We discuss the References section later. ".repeat(3) + "\nbody\n"];
    let nothing_else = vec!["References\nonly refs\n".to_owned()];
    for pages in [in_a_sentence, nothing_else, vec![body[0].clone() + "References\n[1] A. Author. 2017.\n", body[1].clone()]] {
        assert_eq!(split_references(&pages, "en"), (pages.clone(), String::new()));
    }
}

#[test]
fn chunks_hold_whole_sentences_of_one_page() {
    let page = "First one. Second one! Third?".to_owned() + &" A longer sentence of this page.".repeat(200);
    let all = chunks(&[flatten(&page), "Too short.".into()], "en");
    assert!(all.len() > 2 && all.iter().all(|chunk| chunk.chars().count() <= 2400 && chunk.ends_with('.')));
    assert_eq!(all.join(" "), page);
}

#[test]
fn spellings_and_plurals_are_one_term() {
    let raw = pairs(&[("Layers", "lớp"), ("layer", "tầng"), ("layer", "lớp"), ("Absent", "vắng"), ("masks", "mặt nạ")]);
    let core: Terms = [("mask".to_owned(), ("mask".to_owned(), "mặt nạ (core)".to_owned()))].into_iter().collect();
    let mut merged = merge(&raw, "A layer and two layers under one mask.", &core);
    assert_eq!((merged.absent, merged.in_core), (1, 1));
    let rows: Vec<Value> = merged.entries.iter().map(|entry| entry.json()).collect();
    assert_eq!(
        rows,
        [
            json!({"src": "layer", "tgt": "lớp", "count": 2, "origin": "doc", "votes": 2, "alternatives": 2}),
            json!({"src": "mask", "tgt": "mặt nạ (core)", "count": 1, "origin": "core"}),
        ]
    );
    let answer = [json!({"src": "LAYER", "tgt": "layer", "action": "fix"})];
    let changes = apply_review(&mut merged.entries, &answer);
    assert_eq!(changes[0]["action"], "rejected-fix", "Vietnamese is not corrected into English");
    let answer = [json!({"src": "layer", "tgt": "tầng", "action": "fix", "note": "chuẩn"}), json!({"src": "mask", "action": "drop"})];
    let changes = apply_review(&mut merged.entries, &answer);
    assert_eq!(changes[0], json!({"src": "layer", "from": "lớp", "to": "tầng", "action": "fix", "note": "chuẩn"}));
    assert!(merged.entries[0].target == "tầng" && merged.entries[1].dropped);
}

#[test]
fn tables_are_csv_as_python_writes_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("new/table.csv");
    let rows = pairs(&[("a, b", "một \"hai\""), ("c", "")]);
    write_rows(&path, &rows).unwrap();
    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(written, "source,target,tgt_lng\r\n\"a, b\",\"một \"\"hai\"\"\",vi\r\nc,,vi\r\n");
    assert_eq!(read_rows(&path).unwrap(), rows);
    std::fs::write(&path, "\u{feff}source,target\n x , y \n\nz\n").unwrap();
    assert_eq!(read_rows(&path).unwrap(), pairs(&[("x", "y"), ("z", "")]));
}

fn run(folder: &Path, name: &str, model: &Script, resume: Option<&Resume>) -> Value {
    run_with(folder, name, model, resume, true)
}

fn run_with(folder: &Path, name: &str, model: &Script, resume: Option<&Resume>, review: bool) -> Value {
    let pages: Vec<String> = (0..3)
        .map(|n| format!("Section {n}. ") + &"The masked language model objective trains a deep encoder on large corpora. ".repeat(6))
        .collect();
    let (out, steps) = (folder.join(name), Mutex::new(Vec::new()));
    Job {
        pdf: Path::new("doc.pdf"),
        pages: &pages,
        selected: None,
        core: core_table(),
        out: &out,
        model,
        workers: 1,
        review,
        source_lang: "en",
        resume,
        fingerprint: json!({"model": "fake/model"}),
        log: &|_| {},
        progress: &|done, total| steps.lock().unwrap().push((done, total)),
    }
    .run()
    .unwrap();
    assert_eq!(steps.into_inner().unwrap(), [(1, 3), (2, 3), (3, 3)]);
    serde_json::from_str(&std::fs::read_to_string(report_path(&out)).unwrap()).unwrap()
}

#[test]
fn the_next_run_does_not_ask_again() {
    let folder = tempfile::tempdir().unwrap();
    let resume = Resume::new(folder.path(), json!({"g": 1}));
    let found = r#"[{"src": "masked language model", "tgt": "mô hình ngôn ngữ che"}]"#;
    let first = Script::of(&[r#"{"domain": "AI", "summary": "Tóm tắt."}"#, found, found, found, "[]"]);
    let report = run(folder.path(), "g1.csv", &first, Some(&resume));
    assert_eq!((first.calls(), &report["chunks"], &report["domain"]), (5, &json!(3), &json!("AI")));
    assert!(first.prompts()[1].contains("ngành") || first.prompts()[1].contains("field: AI"));
    resume.save(true).unwrap();

    let again = Resume::new(folder.path(), json!({"g": 1}));
    again.open(false).unwrap();
    let second = Script::of(&["[]"]); // only the review of the table
    let repeated = run(folder.path(), "g2.csv", &second, Some(&again));
    assert_eq!((&repeated["domain"], &repeated["entries"]), (&report["domain"], &report["entries"]));
    assert_eq!(read_rows(&folder.path().join("g1.csv")).unwrap(), read_rows(&folder.path().join("g2.csv")).unwrap());
}

#[test]
fn a_table_may_go_without_the_review() {
    let folder = tempfile::tempdir().unwrap();
    let found = r#"[{"src": "masked language model", "tgt": "mô hình ngôn ngữ che"}]"#;
    let model = Script::of(&[r#"{"domain": "AI", "summary": "Tóm tắt."}"#, found, found, found]);
    let report = run_with(folder.path(), "g.csv", &model, None, false);
    assert_eq!((model.calls(), &report["review_changes"], &report["entries"][0]["src"]), (4, &json!([]), &json!("masked language model")));
}

#[test]
fn a_table_is_used_again_only_for_the_same_work() {
    let folder = tempfile::tempdir().unwrap();
    let (pdf, table) = (Path::new(super::support::TEXT_PDF), folder.path().join("doc.glossary.csv"));
    let pdf = sha256_of(pdf).unwrap();
    let of_model = |model| fingerprint(&pdf, None, core_table(), model, true, "en");
    let keys: Vec<String> = of_model("a").as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["pdf_sha256", "pages", "core_sha256", "model", "review", "chunk_tokens", "version"], "as in existing reports");
    let written = serde_json::to_string(&fingerprint("p", Some("1-2"), "", "a", true, "ja")).unwrap();
    let (empty, version) = (sha256_hex(b""), crate::glossary::VERSION);
    assert_eq!(
        written,
        format!(
            r#"{{"pdf_sha256":"p","pages":"1-2","core_sha256":"{empty}","model":"a","review":true,"chunk_tokens":600,"version":"{version}","source_lang":"ja"}}"#
        ),
        "paid work is found by these bytes"
    );
    assert_eq!(fingerprint("p", None, "", "a", false, "en")["review"], false);
    write_rows(&table, &pairs(&[("a", "b")])).unwrap();
    let save = |failed| std::fs::write(report_path(&table), json!({"fingerprint": of_model("a"), "failed_calls": failed}).to_string()).unwrap();
    save(0);
    assert!(is_reusable(&table, &of_model("a"), &[]) && !is_reusable(&table, &of_model("b"), &[]));
    assert!(is_reusable(&table, &of_model("b"), &["a".into()]), "a model whose unfinished translation goes on");
    save(1);
    assert!(!is_reusable(&table, &of_model("a"), &[]), "a call had failed");
    save(0);
    std::fs::remove_file(&table).unwrap();
    assert!(!is_reusable(&table, &of_model("a"), &[]));
}

#[test]
fn a_table_without_the_columns_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.csv");
    let read = |text: &str| {
        std::fs::write(&path, text).unwrap();
        for_babeldoc(&path)
    };
    for good in ["source,target\nrouter,bộ định tuyến\n", "\u{feff}\"source\",\"target\",\"tgt_lng\"\r\nrouter,bộ định tuyến,vi\r\n"] {
        assert!(read(good).is_ok(), "{good}");
    }
    for bad in ["source;target;tgt_lng\nrouter;bộ định tuyến;vi\n", "source\nrouter\n", ""] {
        let Err(error) = read(bad) else { panic!("{bad:?} was taken") };
        assert!(error.to_string().contains("source,target"), "{error}");
    }
}

#[test]
fn an_append_adds_terms_and_keeps_those_of_the_book() {
    let folder = tempfile::tempdir().unwrap();
    let (book, new) = (folder.path().join("book.csv"), folder.path().join("new.csv"));
    std::fs::write(&book, "source,target,tgt_lng\nRouter,bộ định tuyến,vi\n").unwrap();
    std::fs::write(&new, "source,target,tgt_lng\nrouter,bộ khác,vi\nlayer,lớp,vi\n").unwrap();
    add_terms(&book, &new, &new).unwrap();
    assert_eq!(read_rows(&new).unwrap(), pairs(&[("Router", "bộ định tuyến"), ("layer", "lớp")]));

    let entry = |source: &str, target: &str| json!({"src": source, "tgt": target});
    let old = json!({"domain": "AI", "entries": [entry("Router", "a")], "review_changes": [1], "fingerprint": {"pages": "1", "model": "m"}});
    let part = json!({"domain": "B", "model": "n", "usage": {"calls": 1}, "entries": [entry("router", "b"), entry("layer", "c")], "review_changes": [2]});
    let all = merge_reports(old, part.clone(), "3-4");
    assert_eq!(all["entries"], json!([entry("Router", "a"), entry("layer", "c")]));
    assert_eq!((&all["merged"], &all["review_changes"], &all["domain"]), (&json!(2), &json!([1, 2]), &json!("AI")));
    assert_eq!(all["fingerprint"], json!({"pages": null, "model": "m"}), "the table is for the whole book now");
    assert_eq!(all["appended"], json!([{"pages": "3-4", "model": "n", "domain": "B", "usage": {"calls": 1}, "failed_calls": 0}]));
    assert_eq!(merge_reports(json!({}), part.clone(), "1"), part, "the book has no report");
}
