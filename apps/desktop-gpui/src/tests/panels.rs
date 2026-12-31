//! The panels with the terms and with what the core says about a translation.

use desktop_core::sidecar_files::{DocRun, ReviewStatus, RunKind, parse_review};
use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt as _;
use serde_json::{Value, json};

use super::Ui;
use super::reader::main_key;
use crate::reader::editing::Standing;
use crate::reader::report::{Report, reason_text, time_text};
use crate::reader::sidebar::Tab;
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

const REVIEW: &str = r#"{"run_id":"r1","status":"changed","source_key":"two","draft":"Dòng nháp","final":"Một dòng ngắn"}
{"run_id":"r1","status":"changed","source_key":"gone","draft":"Mất","final":"Đoạn đã mất","reason":"reference kept verbatim"}
{"run_id":"r1","status":"rejected","source_key":"one","draft":"a","edited":"b","reason":"numbers"}
"#;

#[gpui_kit::test]
fn the_translation_panel_leads_to_what_should_be_checked(cx: &mut TestAppContext) {
    let (mut ui, _, _) = Ui::editing(cx, |book| {
        book.put("review.jsonl", REVIEW);
        book.change_result(|result| result["run_ids"] = json!(["r1"]));
    });
    assert_eq!(parse_review(REVIEW.as_bytes(), &["r1".to_owned()].into()).iter().filter(|entry| entry.status == ReviewStatus::Changed).count(), 2);
    ui.update(|reader, _, cx| reader.open_tab(Tab::Report, cx));
    ui.frame();
    assert!(ui.shows("cost-card") && ui.shows("passes-card") && ui.shows(("check", 0usize)) && !ui.shows(("check", 1usize)));
    ui.click("open-review");
    assert!(ui.shows("review-dialog") && ui.shows(("reviewed", 0usize)) && ui.shows(("reviewed", 1usize)));
    // The second page of the list is of paragraphs that are gone: there is nowhere to go.
    ui.click(("review-page", 2usize));
    assert!(!ui.shows(("reviewed", 1usize)) && !ui.shows(("review-go", 0usize)));
    ui.click(("review-page", 1usize));
    ui.click(("review-go", 0usize));
    assert!(!ui.window(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn a_document_without_a_translation_says_so_in_both_panels(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let path = ui.files.pdf("alone.pdf", &[super::reader::source_page()]);
    ui.open(&path);
    ui.settle();
    ui.update(|reader, _, cx| reader.open_tab(Tab::Glossary, cx));
    ui.frame();
    assert!(!ui.shows("terms-count"));
    ui.update(|reader, _, cx| reader.open_tab(Tab::Report, cx));
    ui.frame();
    assert!(ui.shows("report-translate") && !ui.shows("report"));
}

fn terms(book: &super::edits::Book) -> String {
    std::fs::read_to_string(book.dir().join("glossary-user.csv")).unwrap_or_default()
}

#[gpui_kit::test]
fn terms_are_changed_in_the_table(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |_| {});
    ui.update(|reader, _, cx| reader.open_tab(Tab::Glossary, cx));
    ui.frame();
    assert!(ui.shows_text("2 thuật ngữ") && ui.shows(("term", 1usize)));
    ui.click(("term", 0usize));
    assert_eq!(ui.field(), "chú ý");
    // Escape leaves it as it was.
    ui.press("end");
    ui.type_text(" xyz");
    ui.press("escape");
    assert!(ui.shows(("term", 0usize)) && terms(&book).is_empty());
    // An empty one is not kept.
    ui.click(("term", 0usize));
    ui.press(&main_key("a"));
    ui.press("backspace");
    ui.press("enter");
    assert!(!ui.shows(("term", 0usize)) && terms(&book).is_empty());
    ui.type_text("tập trung");
    ui.press("enter");
    assert!(ui.shows(("term", 0usize)) && terms(&book).contains("attention,tập trung"));
    assert!(ui.shows_text("2 thuật ngữ · 1 đã sửa"));
    assert_eq!(ui.standing(), Some(Standing::Rebuild(1)));
    // Going elsewhere keeps what was written. Only a window in front loses the focus.
    ui.window(|window, _| window.activate_window());
    ui.frame();
    ui.click(("term", 1usize));
    ui.press("end");
    ui.type_text(" mới");
    ui.update(|reader, window, cx| window.focus(&gpui_kit::Focusable::focus_handle(reader, cx), cx));
    ui.frame();
    assert!(terms(&book).contains("layer,tầng mới"));
    ui.click(("term-reset", 0usize));
    assert!(!terms(&book).contains("attention"));
}

#[gpui_kit::test]
fn a_new_term_must_not_be_there_already(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |_| {});
    ui.update(|reader, _, cx| reader.open_tab(Tab::Glossary, cx));
    ui.frame();
    ui.press_label("Thuật ngữ gốc mới");
    ui.type_text("Attention");
    ui.press("tab");
    ui.type_text("x");
    ui.press("enter");
    assert!(ui.shows("term-problem") && terms(&book).is_empty());
    ui.press_label("Thuật ngữ gốc mới");
    ui.press(&main_key("a"));
    ui.type_text("token");
    assert!(!ui.shows("term-problem"));
    ui.click("term-add");
    assert!(terms(&book).contains("token,x") && ui.shows(("term", 2usize)));
}

#[gpui_kit::test]
fn terms_are_saved_as_a_file(cx: &mut TestAppContext) {
    let (mut ui, _, book) = Ui::editing(cx, |_| {});
    ui.update(|reader, _, cx| reader.open_tab(Tab::Glossary, cx));
    ui.frame();
    ui.click("export-terms");
    let dest = book.0.with_file_name("bang.csv");
    let to = dest.clone();
    ui.cx.simulate_new_path_selection(move |_| Some(to));
    ui.wait_until("the file is written", |_| dest.exists());
    assert!(std::fs::read_to_string(dest).unwrap().contains("attention,chú ý"));
}

#[gpui_kit::test]
fn files_of_different_writes_are_told_once(cx: &mut TestAppContext) {
    let (mut ui, _, _) = Ui::editing(cx, |book| book.change_result(|result| result["book_rev"] = json!(2)));
    ui.frame();
    assert_eq!(ui.window(|window, cx| window.notifications(cx).len()), 1);
}
