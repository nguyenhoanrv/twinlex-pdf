//! Changes by hand, and the translation that is built again with them.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};
use twinlex_engine::edits::{APPLIED_FILE, changed_terms, load_applied, load_user_glossary};
use twinlex_engine::glossary::table::norm;
use twinlex_engine::pages::to_spec;

use crate::command::{MODEL, Translate};
use crate::documents::{Folder, LATE_TERM, PAGES, Results, TERMS, marked};
use crate::stub::{Provider, Stub};

/// In many paragraphs of the first pages.
const TERM: &str = TERMS[0];
const BUSY_TERM: &str = "model";
const OTHER_MODEL: &str = "openai/other";

fn count(result: &Value, name: &str) -> u64 {
    result["proxy_stats"][name].as_u64().unwrap()
}

/// Why changes were not used, by the id of their paragraph.
fn refused<'a>(result: &'a Value, id: &Value) -> Option<&'a str> {
    let refused = result["override_rejected"].as_array()?;
    refused.iter().find(|refused| refused["id"] == *id)?["reason"].as_str()
}

/// A paper whose pages 1 to 3 are translated.
fn book() -> (Folder, Provider, Results) {
    let (paper, provider) = (Folder::paper(), Stub::default().start());
    Translate::with(&paper, &provider).args(&["--pages", "1-3"]).succeed();
    let results = paper.results();
    (paper, provider, results)
}

#[test]
fn a_change_by_hand_is_built_in_without_the_model() {
    let (paper, provider, results) = book();
    let (first, records, sent) = (results.result(), results.records(), provider.count());
    assert!(count(&first, "llm_items") > 16 && count(&first, "override") == 0 && count(&first, "memory") == 0, "{first}");
    assert!(!results.path("overrides.json").exists());
    let (edited, log) = (results.paragraph(1), std::fs::read_to_string(results.path("run.log")).unwrap());
    let text = marked(&edited, "[SUATAY]");
    results.edit(&[(&edited, &text)]);
    let changes = results.json("overrides.json");

    let ended = Translate::with(&paper, &provider).args(&["--rebuild"]).succeed();
    let result = results.result();
    assert_eq!((count(&result, "llm_items"), provider.count()), (0, sent), "nothing is paid for");
    assert!(count(&result, "override") >= 1 && count(&result, "memory") > 5, "{result}");
    assert_eq!((&result["cost_usd"], &result["paragraph_map_llm_items"]), (&json!(0), &json!(0)));
    assert_eq!((&result["rebuild"], &result["pages"]), (&json!(true), &json!("1-3")), "the pages of the translation that is there");
    let real = dunce::canonicalize(&paper.out).unwrap();
    assert_eq!(result["out_dir"], json!(real));
    assert!(result["outputs"].as_array().unwrap().iter().all(|path| path.as_str().unwrap().starts_with(real.to_str().unwrap())));
    assert!(!ended.last().to_string().contains(".rebuild-"), "the folder of the work is not named");
    let of_first = result["first_run"].as_object().unwrap();
    assert!(!of_first.is_empty() && of_first.iter().all(|(key, value)| first[key] == *value), "{of_first:?}");

    assert!(results.text().contains("[SUATAY]"));
    let rebuilt = results.records();
    let ids = |records: &[Value]| records.iter().map(|record| record["id"].clone()).collect::<Vec<_>>();
    assert_eq!(ids(&rebuilt), ids(&records), "paragraphs keep their ids");
    let of_edited = rebuilt.iter().find(|record| record["source_key"] == edited["source_key"]).unwrap();
    assert!(of_edited["dst_text"].as_str().unwrap().starts_with("[SUATAY]"));
    assert_eq!(results.json("overrides.json"), changes, "the file belongs to the app");
    let longer = std::fs::read_to_string(results.path("run.log")).unwrap();
    assert!(longer.starts_with(&log) && longer.len() > log.len(), "the log goes on");
    results.assert_tidy();
}

/// A translation that lost a formula or has another number would be wrong in the PDF.
#[test]
fn a_change_that_breaks_the_paragraph_is_refused_with_the_reason() {
    let (paper, provider, results) = book();
    let records = results.records();
    let (good, raw) = (results.paragraph(1), |record: &Value, key: &str| record[key].as_str().unwrap().to_owned());
    let formula = records.iter().find(|record| raw(record, "src_raw").contains("{v")).expect("a paragraph with a formula");
    let has_number = |record: &&Value| {
        let source = raw(record, "src_raw");
        source.contains(|c: char| c.is_ascii_digit()) && !source.contains(['{', '<']) && source.len() < 80 && raw(record, "dst_raw").starts_with("[VI]")
    };
    let number = records.iter().find(has_number).expect("a short paragraph with a number");
    let broken = {
        let text = marked(formula, "[SUAHONG]");
        let start = text.find("{v").unwrap();
        let end = start + text[start..].find('}').unwrap();
        format!("{}{}", &text[..start], &text[end + 1..])
    };
    let change = |record: &Value, text: String| json!({"source_key": record["source_key"], "src_text": "", "translation": text});
    let mut changes = serde_json::Map::new();
    for (record, text) in [(&good, marked(&good, "[SUATAY]")), (formula, broken), (number, raw(number, "dst_raw") + " 99999")] {
        changes.insert(raw(record, "id"), change(record, text));
    }
    changes.insert("malformed".into(), json!({"source_key": 5, "translation": "x"}));
    changes.insert("empty".into(), json!({"source_key": "k", "translation": "   "}));
    results.write_edits(changes);

    // A rebuild checks them before it starts; a new translation has no memory yet, and finds out with each paragraph.
    for more in [&["--rebuild"][..], &["--pages", "1-3", "--ignore-cache"]] {
        Translate::with(&paper, &provider).args(more).succeed();
        let result = results.result();
        assert!(refused(&result, &formula["id"]).is_some_and(|reason| reason.contains("placeholder")), "{more:?}: {result}");
        assert!(refused(&result, &number["id"]).is_some_and(|reason| reason.contains("số")), "{more:?}: {result}");
        assert!(refused(&result, &json!("malformed")).is_some() && refused(&result, &json!("empty")).is_some(), "{more:?}: {result}");
        assert_eq!(refused(&result, &good["id"]), None);
        let text = results.text();
        assert!(text.contains("[SUATAY]") && !text.contains("SUAHONG") && !text.contains("99999"), "{more:?}");
        if more == ["--rebuild"] {
            assert_eq!(count(&result, "llm_items"), 0, "the memory answers instead");
        }
    }
}

#[test]
fn a_changed_term_sends_only_its_paragraphs_to_the_model() {
    let (paper, provider, results) = book();
    let with_term = |source: &str| source.to_lowercase().contains(TERM);
    let edited = results.paragraph(1);
    let text = marked(&edited, "[SUATAY]");
    results.edit(&[(&edited, &text)]);
    let affected = results.remembered().iter().filter(|(key, (source, _))| with_term(source) && edited["source_key"] != key.as_str()).count();
    assert!(affected >= 3, "{affected}");
    let (table, sent) = (results.glossary(), provider.count());
    results.edit_terms(&[(TERM, "hai hướng")]);
    Translate::with(&paper, &provider).args(&["--rebuild"]).succeed();
    let result = results.result();
    assert_eq!((count(&result, "llm_items"), &result["glossary_terms_changed"]), (affected as u64, &json!([TERM])));
    assert!(provider.count() > sent);
    let in_effect = || std::fs::read_to_string(results.named("glossary.effective.csv")).unwrap();
    assert!(in_effect().starts_with("source,target,tgt_lng") && in_effect().contains(&format!("{TERM},hai hướng,vi")), "{}", in_effect());
    assert_eq!(results.glossary(), table, "the table of pass 0 is not changed");

    // A new translation by another model keeps both changes.
    let again = |model: &str, more: &[&str]| {
        Translate::at(&paper.pdf, &paper.out, &provider.url(), model).args(&["--pages", "1-3"]).args(more).succeed();
        let result = results.result();
        assert!(results.text().contains("[SUATAY]") && count(&result, "override") >= 1, "{model} {more:?}: {result}");
        assert_eq!((&result["model"], &results.json("translations.json")["model"]), (&json!(model), &json!(model)));
        result
    };
    let result = again(OTHER_MODEL, &["--ignore-cache"]);
    assert!(count(&result, "memory") == 0 && count(&result, "llm_items") > 16, "{result}");
    assert!(in_effect().contains(&format!("{TERM},hai hướng,vi")));
    assert_eq!(results.json("overrides.json")["items"][edited["id"].as_str().unwrap()]["translation"], text);
    // The memory answers for the same model only.
    let sent = provider.count();
    let result = again(OTHER_MODEL, &[]);
    assert_eq!((count(&result, "llm_items"), provider.count()), (0, sent), "{result}");
    assert!(count(&again(MODEL, &[]), "llm_items") > 16);
}

#[test]
fn a_rebuild_that_does_not_finish_changes_nothing() {
    let (paper, provider, results) = book();
    let slow = Stub { delay: Duration::from_millis(300), ..Stub::default() }.start();
    results.edit_terms(&[(BUSY_TERM, "máy biến áp")]); // the model has much to do
    // The table with the user's terms is made for each run from two files that stay.
    let files = || results.files().into_iter().filter(|(name, _)| !name.ends_with("glossary.effective.csv")).collect::<Vec<_>>();
    let good = files();
    let cancel = |more: &[&str]| {
        let mut running = Translate::with(&paper, &slow).args(more).start();
        running.until_progress("translate");
        running.cancel();
        assert_eq!((files(), &results.json("last-run.json")["status"]), (good.clone(), &json!("cancelled")), "{more:?}");
        results.assert_tidy();
    };
    cancel(&["--rebuild"]);
    cancel(&["--pages", "1-3", "--ignore-cache"]);
    std::fs::remove_file(results.path(".resume.json")).unwrap();

    let unreachable = Translate::at(&paper.pdf, &paper.out, "http://127.0.0.1:1/v1", MODEL).args(&["--rebuild"]).run();
    unreachable.assert_failed("bị lỗi");
    assert_eq!((files(), &results.json("last-run.json")["status"]), (good, &json!("error")));
    results.assert_tidy();
    assert!(!load_applied(&paper.out).contains_key(&norm(BUSY_TERM)), "the term still waits");

    for (name, why) in [("translations.json", "bộ nhớ dịch"), ("paper.glossary.csv", "bảng thuật ngữ")] {
        let aside = paper.beside("aside");
        std::fs::rename(results.path(name), &aside).unwrap();
        let before = results.files();
        Translate::with(&paper, &provider).args(&["--rebuild"]).run().assert_failed(why);
        assert_eq!(results.files(), before, "{name}");
        std::fs::rename(&aside, results.path(name)).unwrap();
    }
    let empty = paper.beside("empty");
    std::fs::create_dir(&empty).unwrap();
    Translate::at(&paper.pdf, &empty, &provider.url(), MODEL).args(&["--rebuild"]).run().assert_failed("chưa có bản dịch tốt");
    assert!(Results::of(&empty, &paper.pdf).names().is_subset(&BTreeSet::from(["run.log".to_owned()])));
}

#[test]
fn rows_of_a_contents_page_can_be_changed() {
    let (contents, provider) = (Folder::fixture("toc"), Stub::default().start());
    let run = |more: &[&str]| Translate::with(&contents, &provider).args(more).succeed();
    run(&[]);
    let results = contents.results();
    let rows = results.records();
    let row = rows.iter().find(|row| row["src_text"] == "Introduction").unwrap();
    results.edit(&[(row, "TOCSUA giới thiệu")]);
    let sent = provider.count();
    run(&["--rebuild"]);
    let result = results.result();
    assert_eq!((count(&result, "llm_items"), provider.count(), &result["toc"]["pages"]), (0, sent, &json!([1])));
    assert!(results.text().contains("TOCSUA"));
    let of_row = results.records().into_iter().find(|record| record["source_key"] == row["source_key"]).unwrap();
    assert!(of_row["dst_text"].as_str().unwrap().starts_with("TOCSUA"), "{of_row}");
    run(&["--ignore-cache"]);
    assert!(results.text().contains("TOCSUA"), "a new translation keeps it");

    let other = rows.iter().find(|other| other["src_text"] != "Introduction" && other["src_raw"] == other["src_text"]).unwrap();
    results.edit_terms(&[(&other["src_text"].as_str().unwrap().to_lowercase(), "THUATNGU")]);
    let sent = provider.count();
    run(&["--rebuild"]);
    assert!(count(&results.result(), "llm_items") >= 1 && provider.count() > sent, "titles with a changed term are translated again");
}

/// Only the pages with a change run again, and those beside them: a paragraph can begin on one page and end on the next.
#[test]
fn a_rebuild_of_a_book_runs_only_the_pages_it_has_to() {
    let (paper, provider) = (Folder::paper(), Stub { tag: "ZALPHA", terms: &[LATE_TERM, TERMS[1]], ..Stub::default() }.start());
    let results = paper.results();
    Translate::with(&paper, &provider).args(&["--pages", "1-2"]).succeed();
    provider.tag("ZBETA");
    Translate::with(&paper, &provider).args(&["--append", "--pages", "3-4"]).succeed();
    let rebuild = |tag| {
        provider.tag(tag);
        Translate::with(&paper, &provider).args(&["--rebuild"]).succeed();
        (results.result(), results.pages())
    };
    let (book, original, records) = (results.result(), results.pages(), results.records());
    let pages_around = |record: &Value| -> String {
        let with_text = records.iter().filter(|other| other["source_key"] == record["source_key"]).map(|other| other["page"].as_u64().unwrap() as usize);
        to_spec(&with_text.flat_map(|page| [page - 1, page, page + 1]).filter(|page| (1..=4).contains(page)).map(|page| page - 1).collect())
    };
    let (first, third) = (results.paragraph(1), results.paragraph(3));
    let (first_text, third_text) = (marked(&first, "[SUATAY]"), marked(&third, "[SUATAYC]"));

    results.edit(&[(&first, &first_text)]);
    let (result, edited) = rebuild("ZGAMMA");
    assert_eq!((&result["rebuilt_pages"], count(&result, "llm_items")), (&json!(pages_around(&first)), 0));
    assert!(edited[0].contains("[SUATAY]") && edited[2].contains("ZBETA"));
    assert_eq!(edited[2..], original[2..], "the others are not touched");
    assert_eq!((&result["pages"], &result["rebuild"], edited.len()), (&json!("1-4"), &json!(true), PAGES));
    assert_eq!((&result["segments"], &result["first_run"]), (&book["segments"], &book["first_run"]));
    assert_eq!(result["book_rev"], json!(book["book_rev"].as_u64().unwrap() + 1));
    assert_eq!(results.json("paragraphs.json")["book_rev"], result["book_rev"]);
    let of_later_pages = |records: &[Value]| records.iter().filter(|record| record["page"].as_u64() >= Some(3)).cloned().collect::<Vec<_>>();
    assert_eq!(results.records().len(), records.len());
    assert_eq!(of_later_pages(&results.records()), of_later_pages(&records));
    results.assert_tidy();

    // Another change: page 1 already has its own.
    results.edit(&[(&first, &first_text), (&third, &third_text)]);
    let (result, both) = rebuild("ZDELTA");
    assert_eq!(result["rebuilt_pages"], json!(pages_around(&third)));
    assert!(both[2].contains("[SUATAYC]") && both[0] == edited[0]);

    // A change taken back.
    results.edit(&[(&third, &third_text)]);
    let (_, restored) = rebuild("ZEPSILON");
    assert!(!restored[0].contains("SUATAY") && restored[2] == both[2]);

    // Nothing to do.
    let (sent, pdf) = (provider.count(), std::fs::read(results.translated()).unwrap());
    let (result, _) = rebuild("ZETA");
    assert_eq!((&result["rebuilt_pages"], provider.count()), (&json!(""), sent));
    assert_eq!((&result["rebuild"], &result["pages"], &result["first_run"]), (&json!(true), &json!("1-4"), &book["first_run"]));
    assert!(std::fs::read(results.translated()).unwrap() == pdf, "the PDF is the same file");

    // A term of the later pages.
    results.edit_terms(&[(LATE_TERM, "mảnh từ")]);
    let (result, pages) = rebuild("ZTHETA");
    assert_eq!(result["rebuilt_pages"], "2-4");
    assert!(pages[0] == restored[0] && count(&result, "llm_items") > 0);
    assert!(results.path(APPLIED_FILE).is_file() && !load_applied(&paper.out).is_empty());
    assert!(changed_terms(&load_user_glossary(&paper.out), &load_applied(&paper.out)).is_empty(), "the term is in effect");

    // Without the map nobody knows which pages: all that are translated.
    std::fs::remove_file(results.path("paragraphs.json")).unwrap();
    let (result, pages) = rebuild("ZIOTA");
    assert!(result.get("rebuilt_pages").is_none() && result["pages"] == "1-4" && pages[2].contains("[SUATAYC]"), "{result}");
    assert_eq!(results.json("paragraphs.json")["book_rev"], result["book_rev"]);
    assert_eq!(result["segments"].as_array().unwrap().len(), 2);
}
