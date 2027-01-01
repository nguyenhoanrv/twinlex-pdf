//! A provider that stops answering in the middle of a first translation: the run says why, keeps what was paid for, and the next one
//! translates only the rest.

use std::path::Path;

use serde_json::json;

use crate::command::{Ended, Translate};
use crate::documents::{Folder, Results};
use crate::stub::{Provider, Stub, extracts};

const TERMS: &[&str] = &["router"];
const QPS: usize = 4;
const ONE: &str = "openai/one";
const OTHER: &str = "openai/other";

/// Every batch is a call of its own, so that a limit falls into the middle of the translation.
fn translate(pdf: &Path, out: &Path, provider: &Provider, model: &str, more: &[&str]) -> Ended {
    let pages: &[&str] = if more.contains(&"--pages") { &[] } else { &["--pages", "1-3"] };
    let run = Translate::at(pdf, out, &provider.url(), model).args(&["--qps", "4"]).args(pages).args(more);
    run.variables(&[("TWINLEX_MERGE_BATCHES", "1")]).run()
}

/// How many requests the whole translation needs, and the paragraphs that go to the model.
fn whole(paper: &Folder, terms: &'static [&'static str]) -> (usize, u64) {
    let (provider, out) = (Stub { terms, ..Stub::default() }.start(), paper.beside("whole"));
    assert_eq!(translate(&paper.pdf, &out, &provider, ONE, &[]).code, Some(0));
    (provider.count(), Results::of(&out, &paper.pdf).result()["proxy_stats"]["llm_items"].as_u64().unwrap())
}

#[test]
fn another_model_translates_the_rest_when_the_money_is_used_up() {
    let paper = Folder::paper();
    let (requests, paragraphs) = whole(&paper, TERMS);
    let limit = requests - 3;
    let broke = Stub { tag: "motlan", terms: TERMS, fails_after: Some((limit, 402)), ..Stub::default() }.start();
    let ended = translate(&paper.pdf, &paper.out, &broke, ONE, &[]);
    ended.assert_failed("402");
    let results = paper.results();
    assert_eq!((&ended.last()["code"], &results.result()["status"]), (&json!("billing"), &json!("error")));
    assert_eq!(results.result()["error_code"], "billing");
    let refused = broke.count() - limit;
    assert!((1..=QPS).contains(&refused), "only calls already on their way were refused after the first: {refused}");
    assert_eq!(results.runs().iter().map(|run| &run["status"]).collect::<Vec<_>>(), ["error"]);
    let kept = results.unfinished();
    assert!(!kept.is_empty() && results.json(".resume.json")["stopped"] == "billing");

    let normal = Stub { tag: "hailan", terms: TERMS, ..Stub::default() }.start();
    let ended = translate(&paper.pdf, &paper.out, &normal, OTHER, &[]);
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let (result, remembered) = (results.result(), results.remembered());
    assert!(kept.iter().all(|(key, item)| remembered[key] == *item), "paid paragraphs stay as they are");
    let count = |name: &str| result["proxy_stats"][name].as_u64().unwrap();
    assert!(count("resume") >= kept.len() as u64 && (1..paragraphs).contains(&count("llm_items")), "{}", result["proxy_stats"]);
    assert!(result["glossary_reused"] == true && !normal.requests().iter().any(|request| extracts(request)), "the terms are paid for too");
    assert_eq!(result["models"], json!([ONE, OTHER]));
    assert!(!results.path(".resume.json").exists());
}

#[test]
fn the_next_run_fills_the_gaps_of_an_outage() {
    let paper = Folder::paper();
    let (requests, _) = whole(&paper, &[]);
    let down = Stub { tag: "motlan", fails_after: Some((requests - 2, 503)), ..Stub::default() }.start();
    let ended = translate(&paper.pdf, &paper.out, &down, ONE, &[]);
    let results = paper.results();
    assert_eq!((ended.code, &ended.last()["code"]), (Some(1), &json!("network")), "{}", ended.last());
    assert_eq!((&results.result()["status"], &results.result()["error_code"]), (&json!("error"), &json!("network")));
    let kept = results.unfinished();
    assert!(!kept.is_empty());

    let normal = Stub { tag: "hailan", ..Stub::default() }.start();
    assert_eq!(translate(&paper.pdf, &paper.out, &normal, ONE, &[]).code, Some(0));
    let mut remembered = results.remembered();
    assert!(kept.iter().all(|(key, item)| remembered.remove(key).as_ref() == Some(item)), "paid paragraphs stay as they are");
    assert!(remembered.values().any(|(_, text)| text.contains("hailan")), "the gaps are filled: {remembered:?}");
    assert!((1..requests).contains(&normal.count()), "{} of {requests}", normal.count());
    assert!(!results.path(".resume.json").exists());
}

/// The first paid calls are those for the terms.
#[test]
fn the_reason_is_known_when_the_terms_cannot_be_paid() {
    let (paper, broke) = (Folder::paper(), Stub { terms: TERMS, fails_after: Some((2, 402)), ..Stub::default() }.start());
    let ended = translate(&paper.pdf, &paper.out, &broke, ONE, &[]);
    let results = paper.results();
    assert_eq!((ended.code, &ended.last()["code"], &results.result()["error_code"]), (Some(1), &json!("billing"), &json!("billing")));
    assert_eq!(results.json(".resume.json")["stopped"], "billing", "another model may go on");
}

#[test]
fn what_an_unfinished_run_has_paid_for_wins_over_the_older_translation() {
    let paper = Folder::paper();
    let results = paper.results();
    let first = Stub { tag: "motlan", terms: TERMS, ..Stub::default() }.start();
    assert_eq!(translate(&paper.pdf, &paper.out, &first, ONE, &["--pages", "1-2"]).code, Some(0));
    let old = results.remembered();

    let limit = whole(&paper, TERMS).0 - 2;
    let broke = Stub { tag: "hailan", terms: TERMS, fails_after: Some((limit, 402)), ..Stub::default() }.start();
    assert_eq!(translate(&paper.pdf, &paper.out, &broke, ONE, &["--ignore-cache"]).code, Some(1));
    let kept = results.unfinished();
    assert!(kept.iter().any(|(key, item)| old.get(key).is_some_and(|before| before != item)), "some are translated anew");

    let normal = Stub { tag: "balan", terms: TERMS, ..Stub::default() }.start();
    assert_eq!(translate(&paper.pdf, &paper.out, &normal, ONE, &[]).code, Some(0));
    let remembered = results.remembered();
    let lost: Vec<_> = kept.iter().filter(|(key, item)| remembered.get(*key) != Some(item)).collect();
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn paragraphs_with_the_terms_of_another_table_are_translated_again() {
    let (paper, first) = (Folder::paper(), Stub { tag: "motlan", terms: TERMS, ..Stub::default() }.start());
    let table = paper.write("terms.csv", "source,target,tgt_lng\nrouter,bộ chọn đường,vi\n"); // older than the translation
    assert_eq!(translate(&paper.pdf, &paper.out, &first, ONE, &[]).code, Some(0));
    let second = Stub { tag: "hailan", ..Stub::default() }.start();
    let ended = translate(&paper.pdf, &paper.out, &second, ONE, &["--glossary", table.to_str().unwrap()]);
    assert_eq!(ended.code, Some(0), "{}", ended.stderr);
    let remembered = paper.results().remembered();
    let with_term: Vec<_> = remembered.values().filter(|(source, _)| source.to_lowercase().contains("router")).collect();
    assert!(!with_term.is_empty() && with_term.iter().all(|(_, text)| text.contains("hailan")), "{with_term:?}");
}

/// An answer cut at the model's length limit is no translation, and does not keep the document from being finished.
#[test]
fn a_paragraph_whose_answer_is_cut_stays_in_the_source_language() {
    const WORDS: &str = "belong apart"; // in some paragraphs of pages 3 and 4
    let (paper, provider) = (Folder::paper(), Stub { cut: Some(WORDS), ..Stub::default() }.start());
    Translate::with(&paper, &provider).args(&["--pages", "3-4"]).succeed();
    let (results, result) = (paper.results(), paper.results().result());
    assert!(result["status"] == "ok" && result["proxy_stats"]["truncated"].as_u64() > Some(0), "{}", result["proxy_stats"]);
    let remembered = results.remembered();
    assert!(remembered.values().all(|(source, _)| !source.contains(WORDS)));
    assert!(!remembered.is_empty() && remembered.values().all(|(_, text)| text.starts_with("[VI]")));
}
