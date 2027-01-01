//! Progress events, the ledger of runs, and being told to stop.

use std::io::{self, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use twinlex_contracts::progress_event::TranslateEvent;
use twinlex_contracts::runs::RunRecord;

use super::support::{contracts, variables};
use crate::cancel::{CancellationToken, on_eof};
use crate::events::Progress;
use crate::json::{line, repr, round};
use crate::llm::{Billing, Usage};
use crate::runs::{LEDGER_FILE, Run, cost};

#[derive(Clone, Default)]
struct Out(Arc<Mutex<Vec<u8>>>);

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Out {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    fn events(&self) -> Vec<Value> {
        self.text().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }
}

#[test]
fn numbers_and_texts_are_written_as_python_writes_them() {
    let value: Value = serde_json::from_str(r#"{"b": [1, 1.0, 0.00001, 2.5e-7, 1e16, 0.0001, 123456789.125], "a": "ý \"\n\u0001"}"#).unwrap();
    assert_eq!(line(&value), r#"{"b": [1, 1.0, 1e-05, 2.5e-07, 1e+16, 0.0001, 123456789.125], "a": "ý \"\n\u0001"}"#);
    assert_eq!((round(0.125, 2), round(2.675, 2), round(1e-7, 6)), (0.12, 2.67, 0.0));
    let shown = [json!("it's"), json!("a\"b"), json!("a\"'b"), json!([null, true, {"k": 1.5}])].map(|value| repr(&value));
    assert_eq!(shown, [r#""it's""#, r#"'a"b'"#, r#"'a"\'b'"#, "[None, True, {'k': 1.5}]"]);
}

#[test]
fn events_match_the_contract_and_tell_what_was_spent() {
    let out = Out::default();
    let progress = Progress::writing_to(out.clone());
    progress.stage("glossary", "x");
    progress.set_cost_source(|| json!(0.0123));
    progress.progress("glossary", 50.04, Some((1, 2)), "");
    progress.set_cost_source(|| Value::Null);
    progress.units("translate", 1, 3);
    progress.units("translate", 0, 0);
    progress.progress("translate", 140.0, None, "Ghép");
    progress.error("lỗi", Some(Path::new("/x/run.log")), false, None);
    progress.error("hết tiền", None, true, Some("billing"));
    let result: Value = serde_json::from_slice(&std::fs::read(contracts("corpus/result/ok.json")).unwrap()).unwrap();
    progress.done(&result);
    let events = out.events();
    assert_eq!(events[0], json!({"type": "stage", "stage": "glossary", "message": "x", "cost_usd": 0.0}));
    let costs: Vec<&Value> = events[..5].iter().map(|event| &event["cost_usd"]).collect();
    assert_eq!(costs, [&json!(0.0), &json!(0.0123), &Value::Null, &Value::Null, &Value::Null]);
    let percents: Vec<&Value> = events[1..5].iter().map(|event| &event["percent"]).collect();
    assert_eq!(percents, [50.0, 33.3, 100.0, 100.0]);
    assert_eq!(events[5], json!({"type": "error", "message": "lỗi", "log_path": "/x/run.log", "cancelled": false}));
    assert_eq!(events[6]["code"], "billing");
    assert_eq!(events[7], json!({"type": "done", "result": result}));
    for event in events {
        serde_json::from_value::<TranslateEvent>(event).unwrap();
    }
}

#[test]
fn events_hold_no_key() {
    variables(&[("ZZ_EVENTS_API_KEY", "khoa-cua-su-kien-987")]);
    let out = Out::default();
    let progress = Progress::writing_to(out.clone());
    progress.error("401 khoa-cua-su-kien-987 sai", Some(Path::new("/x/khoa-cua-su-kien-987")), false, None);
    progress.stage("translate", "key khoa-cua-su-kien-987");
    assert!(!out.text().contains("khoa-cua") && out.events().len() == 2);
}

#[test]
fn work_goes_on_when_nobody_reads_the_events() {
    struct Closed(Arc<Mutex<u32>>);
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            *self.0.lock().unwrap() += 1;
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let tries = Arc::default();
    let progress = Progress::writing_to(Closed(Arc::clone(&tries)));
    progress.stage("translate", "");
    progress.stage("translate", "");
    assert_eq!(*tries.lock().unwrap(), 1);
}

fn used(cost_usd: Option<f64>) -> Usage {
    Usage { prompt_tokens: 10, completion_tokens: 2, calls: 1, cost_usd, billing: Billing::Api }
}

#[test]
fn every_run_that_started_adds_one_line_to_the_ledger() {
    let home = tempfile::tempdir().unwrap();
    let ledger = || std::fs::read_to_string(home.path().join(LEDGER_FILE)).unwrap_or_default();
    let mut run = Run::new("translate", Some(home.path().to_owned()));
    assert!(run.write("error").unwrap().is_none() && ledger().is_empty(), "refused before it did anything");

    run.started = true;
    run.model = Some("m".into());
    run.usage = vec![("glossary", used(Some(0.01))), ("draft", used(Some(0.02)))];
    run.result = json!({
        "timing": {"glossary_s": 1.5, "translate_s": 3.0, "toc_s": 0.1, "x": "y"},
        "proxy_stats": {"reviewed_items": 5, "changed_items": 2},
    });
    let first = run.write("cancelled").unwrap().unwrap();
    assert_eq!((&first["status"], &first["cost_usd"], &first["source_lang"]), (&json!("cancelled"), &json!(0.03), &json!("en")));
    assert_eq!((&first["usage"]["review"]["calls"], &first["usage"]["draft"]["cost_usd"]), (&json!(0), &json!(0.02)));
    assert_eq!(first["timing"], json!({"glossary_s": 1.5, "translate_s": 3.0, "toc_s": 0.1, "ocr_s": null, "map_s": null}));
    assert_eq!((&first["reviewed_items"], &first["changed_items"]), (&json!(5), &json!(2)));
    assert!(first["review_model"].is_null() && first.get("download_s").is_none());

    let mut second = Run::new("append", Some(home.path().to_owned()));
    (second.started, second.download_s) = (true, 3.04);
    second.usage = vec![("draft", used(None))];
    let second = second.write("ok").unwrap().unwrap();
    assert!(second["cost_usd"].is_null() && second["run_id"] != first["run_id"]);
    assert_eq!(second["download_s"], 3.0);

    let text = ledger();
    assert_eq!(text.lines().collect::<Vec<_>>(), [line(&first), line(&second)]);
    for record in text.lines() {
        serde_json::from_str::<RunRecord>(record).unwrap();
    }
    // The order of the schema's properties.
    let schema: Value = serde_json::from_slice(&std::fs::read(contracts("schema/runs.schema.json")).unwrap()).unwrap();
    assert!(second.as_object().unwrap().keys().eq(schema["properties"].as_object().unwrap().keys()));
}

#[test]
fn what_a_run_costs() {
    assert_eq!(line(&cost(&[])), "0");
    assert_eq!(line(&cost(&[Usage::default()])), "0", "no call yet");
    assert_eq!(line(&cost(&[used(Some(0.1)), used(Some(0.2)), Usage::default()])), "0.3");
    assert_eq!(cost(&[used(Some(0.1)), used(None)]), Value::Null);
}

#[tokio::test]
async fn closing_the_input_cancels() {
    let (reader, mut writer) = io::pipe().unwrap();
    let token = CancellationToken::new();
    on_eof(reader, &token);
    writer.write_all(b"ignored").unwrap();
    assert!(tokio::time::timeout(Duration::from_millis(100), token.cancelled()).await.is_err());
    drop(writer);
    tokio::time::timeout(Duration::from_secs(5), token.cancelled()).await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn sigterm_and_ctrl_c_cancel() {
    for signal in [libc::SIGTERM, libc::SIGINT] {
        let token = CancellationToken::new();
        crate::cancel::listen(&token).unwrap();
        // SAFETY: the signal goes to this process, which listens to it since the line above.
        unsafe { libc::kill(libc::getpid(), signal) };
        tokio::time::timeout(Duration::from_secs(5), token.cancelled()).await.unwrap();
        assert!(crate::cancel::check(&token).is_err());
    }
}
