//! What the app hears of a translation while it runs, and when it is cancelled.

use std::time::Duration;

use serde_json::json;

use crate::command::{MODEL, Translate};
use crate::documents::{Folder, PAGES};
use crate::stub::Stub;

#[test]
fn a_translation_tells_its_progress_and_what_it_has_spent() {
    let (paper, provider) = (Folder::paper(), Stub::default().start());
    let ended = Translate::with(&paper, &provider).reviewed().args(&["--pages", "1-2"]).succeed();
    assert_eq!(ended.stages(), ["glossary", "translate"]);
    assert_eq!(ended.events.iter().filter(|event| event["type"] == "done").count(), 1);
    ended.assert_costs();
    let steps = ended.events.iter().filter(|event| event["type"] == "progress" && event["stage"] == "translate");
    let percents: Vec<f64> = steps.map(|event| event["percent"].as_f64().unwrap()).collect();
    assert!(percents.len() >= 2 && percents.is_sorted() && percents.last() == Some(&100.0), "{percents:?}");

    let (results, told) = (paper.results(), &ended.last()["result"]);
    let result = results.result();
    assert_eq!(told, &result, "the app gets what is in the file");
    assert!(result["outputs"].as_array().unwrap().iter().all(|path| std::path::Path::new(path.as_str().unwrap()).is_file()));
    assert_eq!((&result["status"], &result["pages"], &result["model"]), (&json!("ok"), &json!("1-2"), &json!(MODEL)));
    assert_eq!(result["total_pages"], PAGES);
    assert!(result["version"].is_string() && result["finished_at"].is_string());
    assert!(result.get("image_pages").is_none(), "a document with text has no pages to read as images");
    let runs = results.runs();
    assert_eq!((runs.len(), &runs[0]["status"]), (1, &json!("ok")));
    assert_eq!((&runs[0]["run_id"], &runs[0]["cost_usd"]), (&result["run_id"], &result["cost_usd"]));
}

/// A run that is cancelled ends soon, leaves no process, and says so in its files. A good translation that is there stays.
#[test]
fn a_cancelled_translation_stops_at_once() {
    let paper = Folder::paper();
    let slow = Stub { delay: Duration::from_secs(2), ..Stub::default() }.start(); // so that the work is not over before the signal
    let table = paper.write("terms.csv", "source,target,tgt_lng\nrouter,bộ chọn đường,vi\n");
    for (stage, pause) in [("glossary", 500), ("translate", 1500)] {
        let out = paper.beside(stage);
        let mut run = Translate::at(&paper.pdf, &out, &slow.url(), MODEL).args(&["--pages", "1-2"]);
        if stage == "translate" {
            run = run.file("--glossary", &table);
        }
        let mut running = run.start();
        running.until_progress(stage);
        std::thread::sleep(Duration::from_millis(pause)); // into the middle of a call
        running.cancel();
        let results = crate::documents::Results::of(&out, &paper.pdf);
        let (result, runs) = (results.result(), results.runs());
        assert_eq!((&result["status"], &runs[0]["status"], runs.len()), (&json!("cancelled"), &json!("cancelled"), 1), "{stage}");
        assert_eq!(result["run_id"], runs[0]["run_id"]);
        results.assert_tidy();
    }

    Translate::with(&paper, &Stub::default().start()).args(&["--pages", "1-2"]).succeed();
    let (results, good) = (paper.results(), paper.results().files());
    let mut running = Translate::with(&paper, &slow).args(&["--pages", "1-2", "--ignore-cache"]).start();
    running.until_progress("glossary");
    running.cancel();
    assert_eq!(results.files(), good, "the good translation is as it was");
    assert_eq!((&results.result()["status"], &results.json("last-run.json")["status"]), (&json!("ok"), &json!("cancelled")));
}
