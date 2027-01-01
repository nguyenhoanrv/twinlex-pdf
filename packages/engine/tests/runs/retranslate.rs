//! Pages of a book that are translated once more.

use std::collections::HashSet;

use serde_json::{Value, json};
use twinlex_engine::glossary::sha256_of;

use crate::command::Translate;
use crate::documents::{ALL_TERMS, Folder, marked};
use crate::stub::{Stub, summarises};

fn text<'a>(record: &'a Value, key: &str) -> &'a str {
    record[key].as_str().unwrap()
}

#[test]
fn a_page_is_laid_out_again_or_translated_afresh() {
    let (paper, provider) = (Folder::paper(), Stub { tag: "ZALPHA", terms: &ALL_TERMS, ..Stub::default() }.start());
    let results = paper.results();
    let again = |pages: &str, mode: &str| Translate::with(&paper, &provider).args(&["--append", "--pages", pages, "--retranslate", mode]);
    let count = |page: &str, tag: &str| page.matches(tag).count();
    let sent_since = |before: usize| {
        provider.requests()[before..].iter().filter(|request| !summarises(request)).cloned().collect::<Vec<_>>().join("\n")
    };
    Translate::with(&paper, &provider).args(&["--pages", "1-4"]).succeed();
    let (before, records) = (results.pages(), results.records());
    let on = |records: &[Value], is_third: bool| -> HashSet<String> {
        records.iter().filter(|record| (record["page"] == 3) == is_third).map(|record| text(record, "src_raw").to_owned()).collect()
    };

    // Page 3 from the memory, together with a new page.
    provider.tag("ZBETA");
    let requests = provider.count();
    again("3,5", "reuse").succeed();
    let result = results.result();
    assert_eq!((&result["retranslated"], &result["retranslate_mode"], &result["appended"]), (&json!("3"), &json!("reuse"), &json!("5")));
    assert_eq!(result["pages"], "1-5");
    assert_eq!(result["segments"].as_array().unwrap().iter().map(|part| &part["pages"]).collect::<Vec<_>>(), ["1-4", "5"]);
    let pages = results.pages();
    assert_eq!([0, 1, 3].map(|page| &pages[page]), [0, 1, 3].map(|page| &before[page]));
    assert!(count(&pages[2], "ZALPHA") > count(&pages[2], "ZBETA") && pages[4].contains("ZBETA"));
    let sent = sent_since(requests);
    let only_there: HashSet<String> = on(&records, true).difference(&on(&records, false)).cloned().collect();
    let again_sent: Vec<_> = only_there.iter().filter(|source| source.len() > 60 && sent.contains(*source)).collect();
    assert!(again_sent.len() <= 1, "a paragraph at the end of the page may look different now: {again_sent:?}");
    assert_eq!(results.records().iter().map(|record| record["page"].as_u64().unwrap()).collect::<HashSet<_>>(), (1..=5).collect());

    // Page 3 with new sentences. A change by hand stays, and the memory keeps what the machine said there.
    let edited = results.paragraph(3);
    let key = text(&edited, "source_key").to_owned();
    results.edit(&[(&edited, &marked(&edited, "[SUATAY]"))]);
    let (machine, table, parts) = (results.remembered()[&key].clone(), sha256_of(&results.named("glossary.csv")).unwrap(), result["segments"].clone());
    let before = results.pages();
    provider.tag("ZGAMMA");
    again("3", "fresh").succeed();
    let result = results.result();
    assert_eq!((&result["retranslated"], &result["retranslate_mode"], &result["pages"]), (&json!("3"), &json!("fresh"), &json!("1-5")));
    assert!(result["appended"].is_null() && result["segments"] == parts, "no new part: {result}");
    let pages = results.pages();
    assert_eq!([0, 1, 3, 4].map(|page| &pages[page]), [0, 1, 3, 4].map(|page| &before[page]));
    assert!(count(&pages[2], "ZGAMMA") > count(&pages[2], "ZALPHA") && pages[2].contains("[SUATAY]"), "{}", pages[2]);
    assert_eq!((sha256_of(&results.named("glossary.csv")).unwrap(), &results.remembered()[&key]), (table, &machine));

    // From the memory again, after a term was changed: only the paragraphs with it go to the model.
    let records = results.records();
    let elsewhere: HashSet<&str> = records.iter().filter(|record| record["page"] != 3).map(|record| text(record, "source_key")).collect();
    let (term, affected) = records
        .iter()
        .filter(|record| record["page"] == 3 && !elsewhere.contains(text(record, "source_key")) && record["source_key"] != edited["source_key"])
        .find_map(|record| {
            let is_new = |word: &&str| word.len() > 6 && word.chars().all(char::is_alphabetic) && !text(&edited, "src_raw").to_lowercase().contains(&word.to_lowercase());
            text(record, "src_raw").split_whitespace().find(is_new).map(|word| (word, record))
        })
        .expect("a word that the edited paragraph does not have");
    results.edit_terms(&[(term, "THUATNGUMOI")]);
    let requests = provider.count();
    again("3", "reuse").succeed();
    let sent = sent_since(requests);
    let beginning = |record: &Value| text(record, "src_raw").chars().take(60).collect::<String>();
    assert!(sent.contains(&beginning(affected)) && !sent.contains(&beginning(&edited)), "{term}");

    Translate::with(&paper, &provider).args(&["--pages", "3", "--retranslate", "reuse"]).run().assert_failed("--retranslate");
}
