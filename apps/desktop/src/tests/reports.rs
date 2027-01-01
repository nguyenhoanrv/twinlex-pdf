//! What is told about a translation: its runs, what they cost, and what should be checked.

use desktop_core::sidecar_files::{DocRun, RunKind};
use serde_json::{Value, json};

use crate::reader::report::{Report, reason_text, time_text};
use crate::stats::runs::{count, money};

fn run(id: &str, kind: &str, status: &str, usd: Value) -> DocRun {
    let pass = |calls: u64| json!({"prompt_tokens": 1000, "completion_tokens": 200, "calls": calls, "cost_usd": usd});
    let line = json!({
        "run_id": id, "kind": kind, "status": status, "started_at": format!("2026-11-2{}T09:00:00+07:00", id), "finished_at": format!("2026-11-2{}T09:05:00+07:00", id),
        "model": "openrouter/deepseek/chat", "review_model": null, "pages": "1-3", "page_count": 3, "chars": 900,
        "usage": {"glossary": pass(0), "draft": pass(4), "review": pass(2)}, "cost_usd": usd, "timing": {"ocr_s": null, "translate_s": 60},
        "reviewed_items": 40, "changed_items": 10,
    });
    DocRun { pdf: "/a.pdf".into(), out_dir: "/a-vi".into(), run: serde_json::from_value(line).unwrap() }
}

fn result() -> Value {
    json!({
        "out_dir": "/a-vi", "model": "claude/quick", "review_model": "claude/quick", "run_ids": ["1", "3"], "finished_at": "2026-11-24T21:42:19+07:00",
        "elapsed_s": 720, "cost_usd": 0.07, "timing": {"glossary_s": 300.0, "translate_s": 160.0},
        "usage": {"draft": {"prompt_tokens": 45, "completion_tokens": 5, "calls": 3, "cost_usd": 0.07}},
        "proxy_stats": {"llm_items": 281, "memory": 7, "reviewed_items": 255, "changed_items": 2},
    })
}

#[test]
fn a_report_adds_up_every_run_of_the_document() {
    let other = DocRun { out_dir: "/b-vi".into(), ..run("0", "translate", "ok", json!(9)) };
    let runs = [run("3", "rebuild", "ok", json!(0.01)), run("1", "translate", "ok", json!(0.1)), run("2", "append", "cancelled", json!(0.05)), other];
    let report = Report::new("/a-vi", &result(), &runs);
    assert_eq!(report.usd().map(money).as_deref(), Some("0,16"));
    assert_eq!(report.seconds, Some(900.0));
    assert_eq!(report.runs.iter().map(|run| run.run_id.as_str()).collect::<Vec<_>>(), ["3", "2", "1"]);
    assert_eq!((report.model.as_deref(), report.models), (Some("openrouter/deepseek/chat"), vec!["chat".to_owned()]));
    // What was not called does not count, even with tokens written down.
    assert_eq!(report.passes.map(|pass| (pass.calls, pass.tokens())), [(0, 0), (12, 3600), (6, 3600)]);
    // Only the runs the translation is made of.
    assert_eq!(report.reviewed, Some((80, 20)));
    assert_eq!(report.steps, [("Dịch và soát", 180.0)]);
    assert_eq!(report.sources, Some([281, 7, 0]));
}

#[test]
fn a_report_without_a_log_uses_the_result() {
    let mut result = result();
    let report = Report::new("/a-vi", &result, &[]);
    assert_eq!((report.usd(), report.seconds, report.by_money), (Some(0.07), Some(720.0), true));
    assert_eq!((report.reviewed, report.shares()), (Some((255, 2)), [0.0, 1.0, 0.0]));
    assert_eq!(report.steps, [("Rút thuật ngữ", 300.0), ("Dịch", 160.0)]);
    assert!(!report.review_off);

    result["rebuild"] = json!(true);
    result["review_model"] = Value::Null;
    result["cost_usd"] = Value::Null;
    result["billing"] = json!("plan");
    result["first_run"] = json!({"elapsed_s": 60, "finished_at": "2026-11-23T10:00:00+07:00", "billing": "plan", "model": "claude/clever"});
    let report = Report::new("/a-vi", &result, &[]);
    assert_eq!((report.usd(), report.sum.is_plan_only(), report.review_off), (None, true, true));
    assert_eq!(report.runs.iter().map(|run| run.kind).collect::<Vec<_>>(), [RunKind::Rebuild, RunKind::Translate]);
    assert_eq!((report.model.as_deref(), report.models), (Some("claude/clever"), vec!["clever".to_owned(), "quick".to_owned()]));
}

#[test]
fn numbers_and_reasons_are_in_words() {
    assert_eq!([0, 999, 1000, 1_234_567].map(count), ["0", "999", "1.000", "1.234.567"]);
    assert_eq!(reason_text("numbers"), "bản soát làm sai số");
    assert_eq!(reason_text("length ratio 0.31 vs source"), "bản soát dài hoặc ngắn bất thường");
    assert_eq!(reason_text("lý do khác"), "lý do khác");
    assert_eq!((time_text("hỏng").as_str(), time_text("2026-11-24T21:42:19+07:00").len()), ("", 16));
}
