//! The records of what was done to a translation: `runs.jsonl`, the log of the review, and the runs in `result.json`.

use std::time::Duration;

use serde_json::{Value, json};

use crate::command::{MODEL, Translate};
use crate::documents::{ALL_TERMS, Folder, Results, TITLE, marked};
use crate::stub::{Provider, Stub, extracts};

fn stub() -> Stub {
    Stub { terms: &ALL_TERMS, ..Stub::default() }
}

/// The last line of `runs.jsonl` is the `count`th, and says the same as the result of that run.
fn assert_last_run(results: &Results, count: usize, kind: &str, status: &str, result: &Value) -> Value {
    let runs = results.runs();
    let last = runs.last().unwrap().clone();
    assert_eq!((runs.len(), &last["kind"], &last["status"]), (count, &json!(kind), &json!(status)));
    for key in ["run_id", "cost_usd", "usage"] {
        assert!(!last[key].is_null() && last[key] == result[key], "{key}: {last} {result}");
    }
    last
}

#[test]
fn every_change_of_a_translation_is_recorded() {
    let (paper, provider) = (Folder::paper(), stub().start());
    let results = paper.results();
    let run = |more: &[&str]| Translate::with(&paper, &provider).args(more);

    run(&["--pages", "1-2"]).reviewed().succeed().assert_costs();
    let result = results.result();
    let line = assert_last_run(&results, 1, "translate", "ok", &result);
    assert!(result["cost_usd"].as_f64() > Some(0.0) && line["chars"].as_u64() > Some(1000), "{line}");
    assert_eq!((&line["pages"], &line["page_count"]), (&json!("1-2"), &json!(2)));
    assert_eq!((&line["model"], &line["review_model"]), (&json!(MODEL), &json!(MODEL)));
    assert!(line["reviewed_items"].as_u64() > Some(0));
    for key in ["reviewed_items", "changed_items"] {
        assert_eq!(line[key], result["proxy_stats"][key], "{key}");
    }
    assert!(line["timing"]["translate_s"].is_number() && line["timing"]["map_s"].is_number(), "{line}");
    let mut ids = vec![result["run_id"].clone()];
    assert_eq!(result["run_ids"], json!(ids));
    let reviewed = results.lines("review.jsonl");
    assert!(!reviewed.is_empty() && reviewed.iter().all(|line| line["run_id"] == ids[0]));
    let records = results.records();
    assert!(records.iter().all(|record| record.get("layout_label").is_some()));
    assert!(records.iter().any(|record| record["layout_label"] == "title" && record["page"] == 1));
    assert!(result["title"].as_str().unwrap().contains(TITLE) && result["title_vi"].as_str().unwrap().starts_with("[VI]"), "{result}");

    // A rebuild adds a run, and keeps the log of the review. So does one of some pages, and a new part.
    let first = results.paragraph(1);
    let first_text = marked(&first, "[SUA]");
    results.edit(&[(&first, &first_text)]);
    run(&["--rebuild"]).succeed().assert_costs();
    let result = results.result();
    assert!(result["rebuild"] == true && result.get("rebuilt_pages").is_none(), "the whole translation: {result}");
    assert_last_run(&results, 2, "rebuild", "ok", &result);
    ids.push(result["run_id"].clone());
    assert_eq!((&result["run_ids"], &results.lines("review.jsonl")), (&json!(ids), &reviewed));

    let ended = run(&["--append", "--pages", "3-4"]).reviewed().succeed();
    ended.assert_costs();
    let joins = |event: &Value| event["type"] == "progress" && event["message"].as_str().is_some_and(|message| message.contains("Ghép"));
    assert!(ended.events.iter().any(joins), "joining the pages is told too");
    let result = results.result();
    let line = assert_last_run(&results, 3, "append", "ok", &result);
    assert_eq!((&line["pages"], &line["page_count"]), (&json!("3-4"), &json!(2)));
    ids.push(result["run_id"].clone());
    assert_eq!(result["run_ids"], json!(ids));
    let longer = results.lines("review.jsonl");
    let (old, new) = longer.split_at(reviewed.len());
    assert!(old == reviewed && !new.is_empty() && new.iter().all(|line| line["run_id"] == result["run_id"]));
    assert!(result["title"].as_str().unwrap().contains(TITLE), "page 1 was not in this run");

    let fourth = results.paragraph(4);
    results.edit(&[(&first, &first_text), (&fourth, &marked(&fourth, "[SUA]"))]);
    run(&["--rebuild"]).succeed().assert_costs();
    let result = results.result();
    assert!(result["rebuilt_pages"].as_str().is_some_and(|pages| !pages.is_empty()), "only some pages: {result}");
    assert_last_run(&results, 4, "rebuild", "ok", &result);
    ids.push(result["run_id"].clone());
    assert_eq!((&result["run_ids"], &results.lines("review.jsonl")), (&json!(ids), &longer));
    assert!(result["title"].as_str().unwrap().contains(TITLE));

    // A new translation starts these records again, but not the ledger.
    let ledger = std::fs::read_to_string(results.path("runs.jsonl")).unwrap();
    run(&["--pages", "1-4", "--ignore-cache"]).reviewed().succeed().assert_costs();
    let good = results.result();
    assert_last_run(&results, 5, "translate", "ok", &good);
    assert!(std::fs::read_to_string(results.path("runs.jsonl")).unwrap().starts_with(&ledger), "lines are only added");
    let reviewed = results.lines("review.jsonl");
    assert!(!reviewed.is_empty() && reviewed.iter().all(|line| line["run_id"] == good["run_id"]));
    assert_eq!(good["run_ids"], json!([good["run_id"]]));

    // One that fails leaves the good one and its review.
    let failing = Stub { fails_after: Some((3, 401)), ..stub() }.start();
    let ended = Translate::with(&paper, &failing).reviewed().args(&["--pages", "1-4", "--ignore-cache"]).run();
    assert_eq!((ended.code, results.result()), (Some(1), good.clone()));
    assert_last_run(&results, 6, "translate", "error", &results.json("last-run.json"));
    let kept = results.lines("review.jsonl");
    assert!(kept.starts_with(&reviewed) && kept[reviewed.len()..].iter().all(|line| line["run_id"] != good["run_id"]));
}

/// A part that fails or is cancelled leaves the book as it was, says what it cost, and is not paid for twice.
#[test]
fn an_unfinished_part_goes_on_where_it_stopped() {
    let (paper, provider) = (Folder::paper(), stub().start());
    let results = paper.results();
    Translate::with(&paper, &provider).args(&["--pages", "1-2"]).succeed();
    let good = results.files();
    let add = |provider: &Provider| Translate::with(&paper, provider).args(&["--append", "--pages", "5-6"]);
    let assert_untouched = || {
        assert_eq!(results.files(), good);
        results.assert_tidy();
    };

    let failing = Stub { fails_after: Some((3, 401)), ..stub() }.start();
    assert_eq!(add(&failing).run().code, Some(1));
    assert_untouched();
    let line = assert_last_run(&results, 2, "append", "error", &results.json("last-run.json"));
    assert!(line["cost_usd"].as_f64() > Some(0.0) && line["usage"]["glossary"]["calls"].as_u64() > Some(0), "{line}");
    std::fs::remove_file(results.path(".resume.json")).unwrap(); // the next one starts anew

    // How much the whole part needs, on a copy.
    let copy = Results::of(&paper.beside("copy"), &paper.pdf);
    std::fs::create_dir(&copy.out).unwrap();
    for name in results.names() {
        std::fs::copy(results.path(&name), copy.path(&name)).unwrap();
    }
    let sent = provider.count();
    Translate::at(&paper.pdf, &copy.out, &provider.url(), MODEL).args(&["--append", "--pages", "5-6"]).succeed();
    let whole = copy.result()["proxy_stats"].clone();
    assert!(provider.requests()[sent..].iter().any(|request| extracts(request)));

    let slow = Stub { delay: Duration::from_secs(1), ..stub() }.start();
    let running = add(&slow).args(&["--qps", "1"]).start();
    let saved = (0..1000).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        !results.unfinished().is_empty()
    });
    assert!(saved, "nothing was saved while it ran");
    running.cancel();
    assert_untouched();
    let line = assert_last_run(&results, 3, "append", "cancelled", &results.json("last-run.json"));
    assert!(line["cost_usd"].as_f64() > Some(0.0), "{line}");
    let (unfinished, done) = (results.json(".resume.json"), results.unfinished().len() as u64);
    assert!(unfinished["chunks"].as_object().is_some_and(|chunks| !chunks.is_empty()) && !unfinished["summary"].is_null(), "{unfinished}");

    let sent = provider.count();
    add(&provider).succeed().assert_costs();
    let result = results.result();
    let stats = &result["proxy_stats"];
    let count = |stats: &Value, name: &str| stats[name].as_u64().unwrap();
    assert!(count(stats, "resume") >= done && count(stats, "llm_items") < count(&whole, "llm_items"), "{stats} {whole}");
    // A paragraph that is there twice is answered from the memory or by the model, as the time has it: only the sum is fixed.
    let all = |stats: &Value| ["llm_items", "memory", "resume"].iter().map(|name| count(stats, name)).sum::<u64>();
    assert_eq!(all(stats), all(&whole), "no paragraph is missing");
    assert!(!provider.requests()[sent..].iter().any(|request| extracts(request)), "the terms were found before");
    assert!(!results.path(".resume.json").exists());
    assert_eq!(result["pages"], "1-2,5-6");
    assert_eq!(result["segments"].as_array().unwrap().iter().map(|part| &part["pages"]).collect::<Vec<_>>(), ["1-2", "5-6"]);
    assert_last_run(&results, 4, "append", "ok", &result);
    assert_eq!(result["run_ids"].as_array().unwrap().len(), 2, "without the runs that failed");
}
