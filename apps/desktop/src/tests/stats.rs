//! What the run logs add up to, and the screen that shows it.

use chrono::NaiveDate;
use desktop_core::contracts::runs::{PassUsageBilling, RunRecordBilling};
use desktop_core::sidecar_files::{DocRun, RunRecord};
use gpui_kit::TestAppContext;

use super::Ui;
use super::library::recent;
use crate::stats::runs::{Month, Range, Sum, View, by_document, by_model, money, percent, small_money, without_runs};

fn runs() -> Vec<DocRun> {
    let line = |line: &str| {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        let text = |key: &str| value[key].as_str().unwrap().to_owned();
        DocRun { pdf: text("pdf"), out_dir: text("out_dir"), run: serde_json::from_value(value.clone()).unwrap() }
    };
    include_str!("fixtures/runs.jsonl").lines().map(line).collect()
}

fn november() -> Month {
    Month::of(NaiveDate::from_ymd_opt(2026, 11, 24).unwrap())
}

fn view(runs: &[DocRun], range: Range) -> View {
    View::new(runs, range, november())
}

fn numbers(sum: &Sum) -> (String, u32, usize) {
    (money(sum.usd), sum.pages, sum.documents)
}

#[test]
fn totals_follow_the_range_and_count_stopped_runs() {
    let runs = runs();
    let half = view(&runs, Range::Months(6));
    assert_eq!(numbers(&half.total), ("0,81".into(), 62, 3));
    assert_eq!((half.total.failed, small_money(half.total.usd_per_page().unwrap())), (1, "0,013".into()));
    assert_eq!(half.hint(), "Tháng này 0,14 USD, cao hơn 6% so với trung bình 0,13 USD mỗi tháng của 5 tháng trước.");
    assert_eq!(half.span(), "T6–T11/2026");
    assert_eq!(numbers(&view(&runs, Range::Months(3)).total), ("0,76".into(), 58, 2));
    assert_eq!(numbers(&view(&runs, Range::All).total), ("0,91".into(), 67, 4));
}

#[test]
fn making_a_pdf_again_adds_its_price_but_no_pages() {
    let view = view(&runs(), Range::Months(6));
    let of = |number| numbers(&view.months.iter().find(|(month, _)| month.number() == number).unwrap().1);
    assert_eq!(view.months.len(), 6);
    assert_eq!(of(9), ("0,27".into(), 16, 1));
    assert_eq!(of(11), ("0,14".into(), 20, 1));
    assert_eq!(of(7), ("0,00".into(), 0, 0));
}

#[test]
fn passes_add_up_what_every_run_used() {
    let view = view(&runs(), Range::Months(6));
    assert_eq!(view.passes.map(|pass| money(pass.usd)), ["0,12", "0,32", "0,37"]);
    assert_eq!(percent(view.passes[2].usd / view.passes.iter().map(|p| p.usd).sum::<f64>()), "45,6%");
}

#[test]
fn models_compare_by_price_time_and_review() {
    let rows = by_model(&runs());
    let row = |name: &str| rows.iter().find(|row| row.model.as_deref().unwrap().contains(name)).unwrap();
    let (claude, deepseek, odd) = (row("claude"), row("deepseek"), row("style"));
    assert_eq!(small_money(claude.sum.usd_per_page().unwrap()), "0,012");
    assert_eq!(claude.seconds_per_page.map(f64::round), Some(12.0));
    assert_eq!(deepseek.seconds_per_page.map(f64::round), Some(20.0));
    assert_eq!(claude.sum.changed_share().map(percent), Some("4,7%".into()));
    assert_eq!(odd.sum.changed_share(), None);
    assert!(rows.is_sorted_by(|a, b| a.sum.usd >= b.sum.usd));
    assert!(by_document(&runs()).is_sorted_by(|a, b| a.sum.usd >= b.sum.usd));
}

#[test]
fn a_subscription_has_no_price_and_does_not_lower_the_price_of_a_page() {
    let mut runs = runs();
    let run = runs[0].run.clone();
    let usage = run.usage.iter().map(|(name, pass)| (name.clone(), desktop_core::sidecar_files::PassUsage { cost_usd: None, billing: Some(PassUsageBilling::Plan), ..pass.clone() }));
    runs[0].run = RunRecord { cost_usd: None, billing: Some(RunRecordBilling::Plan), usage: usage.collect(), ..run };
    let one = Sum::of(&runs[..1]);
    assert!(one.is_plan_only() && one.usd_per_page().is_none());
    assert_eq!((one.pages, one.unpriced), (16, 0));
    let with_paid = Sum::of([&runs[0], &runs[2]]);
    assert_eq!(small_money(with_paid.usd_per_page().unwrap()), small_money(0.35 / 22.0));
    assert!(!with_paid.is_plan_only());
}

#[test]
fn a_short_history_says_how_long_it_is() {
    let late: Vec<DocRun> = runs().into_iter().filter(|run| run.run.started_at.starts_with("2026-1")).collect();
    let short = view(&late, Range::Months(6));
    assert_eq!((short.only, short.months.len()), (Some(2), 2));
    let mut broken = runs();
    broken[0].run.started_at = "hỏng".into();
    assert_eq!(money(view(&broken, Range::All).total.usd), "0,91", "không rõ ngày vẫn được tính ở Tất cả");
    assert!(view(&[], Range::All).months.is_empty());
}

#[test]
fn months_run_over_the_new_year() {
    let january = Month::of(NaiveDate::from_ymd_opt(2027, 1, 2).unwrap());
    assert_eq!(january.back(2).span(january), "T11/2026–T1/2027");
    assert_eq!((january.back(1).short(january), january.back(1).long()), ("T12/2026".into(), "Tháng 12/2026".into()));
}

#[test]
fn translated_documents_without_a_log_are_counted() {
    let library = [
        recent("/sach/bert.pdf", |_| {}),
        recent("/sach/cu-hon.pdf", |_| {}),
        recent("/sach/moi.pdf", |view| view.entry.status = desktop_core::recents::RecentStatus::New),
    ];
    assert_eq!(without_runs(&runs(), &library), 1);
}

#[gpui_kit::test]
fn the_screen_reads_the_logs_of_the_library(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.click("Thống kê");
    assert!(ui.shows("stats-empty"));
    let book = ui.book(None);
    std::fs::write(book.with_file_name("paper-vi").join("runs.jsonl"), include_str!("fixtures/runs.jsonl")).unwrap();
    ui.open(&book);
    ui.settle();
    ui.click("close-document");
    ui.click("Thống kê");
    ui.click("Tất cả");
    ui.wait_until("the chart is drawn", |ui| ui.shows("total-cost"));
    assert!(ui.shows_text("Tổng chi phí: 0,91 USD") && ui.shows_text("Một bài báo: 0,912 USD"));
    ui.click("3 tháng");
    ui.click("month-table");
}
