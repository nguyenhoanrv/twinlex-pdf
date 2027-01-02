//! Chapters added to the translation of a book.

use std::collections::{BTreeMap, HashMap, HashSet};

use mupdf::pdf::{PdfDocument, PdfObject};
use serde_json::{Value, json};
use twinlex_engine::edits::{APPLIED_FILE, changed_terms, load_applied, load_user_glossary};
use twinlex_engine::glossary::sha256_of;
use twinlex_engine::pdf_store;

use crate::command::{MODEL, Translate};
use crate::documents::{ALL_TERMS, FIXTURES, Folder, LATE_TERM, PAGES, Results, TERMS, add_pages, marked, open, pages_of};
use crate::stub::{Provider, Stub, summarises};

/// A paper whose pages 1 and 2 are translated with the tag ZALPHA.
fn book() -> (Folder, Provider) {
    let (paper, provider) = (Folder::paper(), Stub { tag: "ZALPHA", terms: &ALL_TERMS, ..Stub::default() }.start());
    Translate::with(&paper, &provider).args(&["--pages", "1-2"]).succeed();
    (paper, provider)
}

fn parts(result: &Value) -> Vec<&str> {
    result["segments"].as_array().unwrap().iter().map(|part| part["pages"].as_str().unwrap()).collect()
}

#[test]
fn new_pages_join_the_book_and_the_old_ones_stay() {
    let (paper, provider) = book();
    let results = paper.results();
    let (first, old_pages, old_records) = (results.result(), results.pages(), results.records());
    assert_eq!((&first["pages"], parts(&first)), (&json!("1-2"), vec!["1-2"]));
    let translated = |pages: &[String], tag: &str| -> Vec<usize> { (1..=PAGES).filter(|page| pages[page - 1].contains(tag)).collect() };
    assert_eq!(translated(&old_pages, "ZALPHA"), [1, 2], "the others are still English");
    let table = results.glossary();
    assert!(TERMS.iter().all(|term| table.contains(&format!("{term}-ZALPHA"))) && !table.contains(LATE_TERM), "{table}");

    // Changes that wait for a rebuild, and what killed processes left.
    let edited = results.paragraph(1);
    results.edit(&[(&edited, &marked(&edited, "[SUATAY]"))]);
    results.edit_terms(&[(TERMS[1], "bi che")]);
    let is_waiting = || !changed_terms(&load_user_glossary(&paper.out), &load_applied(&paper.out)).is_empty();
    assert!(is_waiting());
    for name in [".paper-vi.append-dead", ".paper-vi.rebuild-dead"] {
        std::fs::create_dir(paper.beside(name)).unwrap();
        std::fs::write(paper.beside(name).join("x"), "x").unwrap();
    }
    let (before, log) = (results.files(), std::fs::read_to_string(results.path("run.log")).unwrap());

    provider.tag("ZBETA");
    let sent = provider.count();
    Translate::with(&paper, &provider).args(&["--append", "--pages", "3-4"]).succeed();
    let (result, pages, records) = (results.result(), results.pages(), results.records());
    assert_eq!((&result["status"], &result["pages"], &result["appended"]), (&json!("ok"), &json!("1-4"), &json!("3-4")));
    assert_eq!((&result["book_rev"], parts(&result)), (&json!(1), vec!["1-2", "3-4"]));
    assert_eq!((&result["total_pages"], &result["source_sha256"]), (&json!(PAGES), &json!(sha256_of(&paper.pdf).unwrap())));
    assert_eq!((&result["first_run"]["model"], &result["first_run"]["cost_usd"]), (&json!(MODEL), &first["cost_usd"]));
    for key in ["model", "finished_at", "translate_s", "setup_s", "glossary_usd", "translate_usd"] {
        assert!(result["segments"][1].get(key).is_some(), "a part has {key}, for the estimate of the next one");
    }

    assert_eq!(pages[..2], old_pages[..2], "old pages are not touched");
    assert_eq!((translated(&pages, "ZALPHA"), translated(&pages, "ZBETA")), (vec![1, 2], vec![3, 4]));
    let (source, target) = (open(&paper.pdf), open(&results.translated())); // closed below: Windows replaces no file that is open
    let outlines = |pdf: &PdfDocument| format!("{:?}", pdf.outlines().unwrap());
    assert_eq!(outlines(&target), outlines(&source));
    assert!(outlines(&source).contains("Footnotes"));
    let sizes = |pdf: &PdfDocument| pdf.into_iter().map(|page| page.unwrap().bounds().unwrap()).collect::<Vec<_>>();
    assert_eq!(sizes(&target), sizes(&source));
    drop((source, target));

    // Only the new pages went to the model.
    let text_of = |records: &[Value], wanted: fn(u64) -> bool| -> HashSet<String> {
        let chosen = records.iter().filter(|record| wanted(record["page"].as_u64().unwrap()));
        chosen.map(|record| record["src_raw"].as_str().unwrap().to_owned()).collect()
    };
    let (old, new) = (text_of(&records, |page| page <= 2), text_of(&records, |page| page > 2));
    let requests: Vec<String> = provider.requests().split_off(sent).into_iter().filter(|request| !summarises(request)).collect();
    assert!(!requests.is_empty());
    for source in old.difference(&new).filter(|source| source.len() > 60) {
        assert!(!requests.iter().any(|request| request.contains(source)), "sent again: {source}");
    }

    assert_eq!(results.json("paragraphs.json")["book_rev"], 1);
    assert_eq!(records[..old_records.len()], old_records, "old paragraphs keep their places");
    assert!(records[old_records.len()..].iter().all(|record| record["page"] == 3 || record["page"] == 4));
    let (remembered, memory) = (results.remembered(), results.memory());
    assert!(records.iter().all(|record| remembered.contains_key(record["source_key"].as_str().unwrap())));
    assert_eq!(memory.model.as_deref(), Some(MODEL));

    let table = results.glossary();
    assert!(TERMS.iter().all(|term| table.contains(&format!("{term}-ZALPHA"))), "known terms keep their translation: {table}");
    assert!(table.contains(&format!("{LATE_TERM}-ZBETA")) && !table.replace(&format!("{LATE_TERM}-ZBETA"), "").contains("ZBETA"), "{table}");
    let report = results.json("paper.glossary.report.json");
    assert!(report["fingerprint"]["pages"].is_null() && report["appended"].as_array().unwrap().len() == 1, "{report}");

    let after = results.files();
    for name in ["overrides.json", "glossary-user.csv", APPLIED_FILE] {
        assert_eq!(after[name], before[name], "{name} belongs to the app");
    }
    assert!(is_waiting() && !results.text().contains("SUATAY"), "the changes still wait");
    results.assert_tidy();
    let longer = std::fs::read_to_string(results.path("run.log")).unwrap();
    assert!(longer.starts_with(&log) && longer.len() > log.len(), "the log goes on");

    // A third part with a gap, and the rest of the book.
    provider.tag("ZGAMMA");
    Translate::with(&paper, &provider).args(&["--append", "--pages", "5-6,9"]).succeed();
    let (result, third) = (results.result(), results.pages());
    assert_eq!((&result["pages"], parts(&result).len(), &result["book_rev"]), (&json!("1-6,9"), 3, &json!(2)));
    assert_eq!((&third[..4], translated(&third, "ZGAMMA")), (&pages[..4], vec![5, 6, 9]));
    Translate::with(&paper, &provider).args(&["--append", "--pages", "1-10"]).succeed();
    let result = results.result();
    assert_eq!((&result["pages"], parts(&result).len()), (&Value::Null, 4), "the whole book");
}

/// Nothing is paid for and no file changes.
#[test]
fn what_does_not_belong_to_the_book_is_refused() {
    let (paper, provider) = book();
    let results = paper.results();
    Translate::with(&paper, &provider).args(&["--append", "--pages", "3"]).succeed();
    let (good, sent) = (results.result(), provider.count());
    let refused = |run: Translate, more: &[&str], why: &str| {
        let before = results.files();
        run.args(more).run().assert_failed(why);
        assert_eq!((results.files(), provider.count()), (before, sent), "{why}");
        results.assert_tidy();
    };
    for (more, why) in [
        (&["--append", "--pages", ""][..], "cần --pages"),
        (&["--append", "--pages", "1-3"], "đã được dịch rồi"),
        (&["--append", "--pages", "99-120"], "không có trang nào"),
        (&["--append", "--pages", "5", "--rebuild"], "không đi cùng"),
        (&["--append", "--pages", "5", "--ignore-cache"], "không đi cùng"),
        (&["--pages", "1-2"], "--append"), // a new translation would lose page 3
    ] {
        refused(Translate::with(&paper, &provider), more, why);
    }

    let add = ["--append", "--pages", "5"];
    let with = |pdf: &std::path::Path| Translate::at(pdf, &paper.out, &provider.url(), MODEL);
    let other = open(&paper.pdf);
    let mut info = other.new_dict().unwrap();
    info.dict_put("Title", PdfObject::new_string("khác").unwrap()).unwrap();
    other.trailer().unwrap().dict_put("Info", info).unwrap();
    std::fs::create_dir(paper.beside("other")).unwrap();
    let path = paper.beside("other/paper.pdf");
    other.save(path.to_str().unwrap()).unwrap();
    refused(with(&path), &add, "không phải cuốn sách");

    let mut short = pdf_store::new();
    add_pages(&mut short, &open(&paper.pdf), 0..5);
    short.save(path.to_str().unwrap()).unwrap();
    let change = |key: &str, value: Value| {
        let mut changed = good.clone();
        changed[key] = value;
        std::fs::write(results.path("result.json"), changed.to_string()).unwrap();
    };
    change("input", json!(dunce::canonicalize(&path).unwrap()));
    refused(with(&path), &add, "5 trang");
    change("source_sha256", json!("0".repeat(64)));
    refused(Translate::with(&paper, &provider), &add, "sha256");
    change("book_rev", json!(7));
    refused(Translate::with(&paper, &provider), &add, "không cùng một lần");
    change("book_rev", good["book_rev"].clone());

    for (name, why) in [("translations.json", "bộ nhớ dịch"), ("paragraphs.json", "bản đồ đoạn")] {
        let (path, aside) = (results.path(name), paper.beside("aside"));
        std::fs::rename(&path, &aside).unwrap();
        refused(Translate::with(&paper, &provider), &add, why);
        std::fs::rename(&aside, &path).unwrap();
    }
    refused(Translate::at(&paper.pdf, &paper.beside("none"), &provider.url(), MODEL), &add, "chưa có bản dịch");
}

#[test]
fn a_contents_page_in_a_new_part_is_drawn_again() {
    let (paper, mut mixed) = (Folder::paper(), pdf_store::new());
    add_pages(&mut mixed, &open(&paper.pdf), 0..2);
    add_pages(&mut mixed, &open(&std::path::Path::new(FIXTURES).join("toc.pdf")), 0..1);
    add_pages(&mut mixed, &open(&paper.pdf), 2..4);
    let (book, provider) = (Folder::of("mixed", &mixed), Stub { tag: "ZALPHA", terms: &ALL_TERMS, ..Stub::default() }.start());
    Translate::with(&book, &provider).args(&["--pages", "1-2"]).succeed();
    provider.tag("ZBETA");
    Translate::with(&book, &provider).args(&["--append", "--pages", "3-5"]).succeed();
    let results: Results = book.results();
    assert_eq!(results.result()["toc"]["pages"], json!([3]));
    let mut kinds: BTreeMap<u64, HashSet<String>> = BTreeMap::new();
    for record in results.records() {
        kinds.entry(record["page"].as_u64().unwrap()).or_default().insert(record["kind"].as_str().unwrap().to_owned());
    }
    let only = |kind: &str| HashSet::from([kind.to_owned()]);
    let wanted = HashMap::from([(1, only("body")), (2, only("body")), (3, only("toc")), (4, only("body")), (5, only("body"))]);
    assert_eq!(kinds.into_iter().collect::<HashMap<_, _>>(), wanted);
    let pages = pages_of(&results.translated());
    assert!(pages[0].contains("ZALPHA") && pages[3].contains("ZBETA"));
    results.assert_tidy();
}
