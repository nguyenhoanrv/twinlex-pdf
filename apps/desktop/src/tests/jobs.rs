//! The queue without a core, and what it says about its jobs.

use std::time::{Duration, Instant};

use desktop_core::contracts::progress_event::Stage;
use serde_json::{Value, json};

use crate::queue::errors::{Fix, explain, other_model};
use crate::queue::jobs::{Added, Again, Failure, Job, Jobs, Kind, MOST_FINISHED, Options, Order, Phase};
use crate::queue::progress::{StepState, duration_text, is_finishing, line, pages_done, percent, seconds_left, step_states};
use crate::translate::estimate::{Estimate, Steps};
use crate::translate::source_lang::Lang;

const BOOK: &str = "/d/book.pdf";

pub fn order(pdf: &str) -> Order {
    Order {
        pdf: pdf.into(),
        out_dir: pdf.replace(".pdf", "-vi"),
        pages: None,
        page_count: None,
        options: Options { model: Some("openai/stub".into()), review: true, ..Default::default() },
        earlier_models: Vec::new(),
        estimate: None,
    }
}

fn pages(spec: &str, again: Option<Again>) -> Order {
    let order = order(BOOK);
    Order { pages: Some(spec.into()), page_count: Some(634), options: Options { again, ..order.options.clone() }, ..order }
}

fn estimate(pages: usize, usd: Option<f64>) -> Estimate {
    let n = pages as f64;
    let steps = Steps { ocr: None, glossary: Some(n), translate: Some(n * 5.0), map: Some(n * 4.5) };
    Estimate { pages, chars: pages * 1000, usd, plan: None, seconds: n * 10.0, steps: Some(steps), rough: false, image_pages: 0, runs: 3 }
}

/// The small steps of a job, without waiting.
trait Run {
    fn add(&mut self, id: &str) -> bool;
    fn begin(&mut self, id: &str);
    fn finish(&mut self, id: &str);
    fn fail(&mut self, id: &str, code: &str);
    fn told(&mut self, id: &str, event: Value);
    fn ids(&self) -> Vec<&str>;
}

impl Run for Jobs {
    fn add(&mut self, id: &str) -> bool {
        self.translate(id.into(), order(&format!("/d/{id}.pdf")))
    }

    fn begin(&mut self, id: &str) {
        assert!(self.starting(id, Instant::now()));
        self.started(id);
    }

    fn finish(&mut self, id: &str) {
        self.told(id, json!({"type": "done", "result": {"status": "ok", "cost_usd": 0.1}}));
        self.exited(id, Some(0), false);
    }

    fn fail(&mut self, id: &str, code: &str) {
        self.told(id, json!({"type": "error", "message": "429 lạ", "log_path": "/d/run.log", "code": code}));
        self.exited(id, Some(1), false);
    }

    fn told(&mut self, id: &str, event: Value) {
        self.event(id, &event, Instant::now());
    }

    fn ids(&self) -> Vec<&str> {
        self.all().iter().map(|job| job.id.as_str()).collect()
    }
}

fn progress(stage: &str, percent: f64, cost: Option<f64>) -> Value {
    json!({"type": "progress", "stage": stage, "percent": percent, "current": null, "total": null, "message": "", "cost_usd": cost})
}

// ---------- One after the other ----------

#[test]
fn a_document_has_one_job_that_waits_or_works() {
    let mut jobs = Jobs::default();
    assert!(jobs.add("a") && jobs.add("b") && !jobs.add("a"));
    assert_eq!((jobs.ids(), jobs.next().unwrap().id.as_str()), (vec!["a", "b"], "a"));
    jobs.begin("a");
    assert!(!jobs.add("a") && jobs.next().is_none() && !jobs.starting("b", Instant::now()));
    jobs.finish("a");
    assert!(matches!(jobs.get("a").unwrap().phase, Phase::Done(_)));
    assert_eq!(jobs.next().unwrap().id, "b");
    // The new one takes the place of the one that ended.
    assert!(jobs.translate("again".into(), order("/d/a.pdf")));
    assert_eq!(jobs.ids(), ["b", "again"]);
}

#[test]
fn a_job_is_done_when_its_process_ended_well() {
    let mut jobs = Jobs::default();
    jobs.add("a");
    jobs.begin("a");
    jobs.told("a", json!({"type": "done", "result": {}}));
    assert_eq!(jobs.get("a").unwrap().phase, Phase::Running);
    jobs.exited("a", Some(1), false);
    assert!(jobs.get("a").unwrap().failure().unwrap().message.contains("mã 1"));
    // Late words change nothing.
    let ended = jobs.clone();
    jobs.fail("a", "network");
    jobs.log("a", "muộn".into());
    jobs.told("nobody", json!({"type": "done", "result": {}}));
    assert_eq!(jobs, ended);

    jobs.add("b");
    jobs.begin("b");
    jobs.exited("b", None, false);
    assert!(jobs.get("b").unwrap().failure().unwrap().message.contains("tín hiệu"));
}

#[test]
fn a_failed_job_keeps_its_log_and_money() {
    let mut jobs = Jobs::default();
    jobs.add("a");
    jobs.begin("a");
    (0..250).for_each(|i| jobs.log("a", format!("dòng {i}")));
    jobs.told("a", progress("translate", 30.0, Some(0.07)));
    // Never goes down.
    jobs.told("a", progress("translate", 31.0, Some(0.01)));
    jobs.fail("a", "network");
    let job = jobs.get("a").unwrap();
    let failure = job.failure().unwrap();
    assert_eq!((failure.tail.len(), failure.tail.last().unwrap().as_str(), job.cost_usd), (20, "dòng 249", Some(0.07)));
    assert_eq!((failure.log_path.as_deref(), failure.code.as_deref()), (Some("/d/run.log"), Some("network")));

    jobs.add("b");
    jobs.begin("b");
    jobs.told("b", progress("translate", 5.0, None));
    assert_eq!(jobs.get("b").unwrap().cost_usd, None);
}

#[test]
fn stopping_waits_for_the_process() {
    let mut jobs = Jobs::default();
    for id in ["a", "b"] {
        jobs.add(id);
    }
    jobs.begin("a");
    assert!(jobs.remove("a").is_none());
    assert!(jobs.cancelling("a") && !jobs.cancelling("a") && !jobs.cancelling("b"));
    assert!(jobs.next().is_none());
    jobs.told("a", json!({"type": "error", "message": "Đã hủy", "log_path": null, "cancelled": true}));
    jobs.exited("a", Some(130), true);
    assert_eq!((&jobs.get("a").unwrap().phase, jobs.next().unwrap().id.as_str()), (&Phase::Cancelled, "b"));
    // Stopped before the core ran.
    jobs.starting("b", Instant::now());
    jobs.cancelling("b");
    jobs.start_failed("b", "không chạy được lõi".into());
    assert_eq!(jobs.get("b").unwrap().phase, Phase::Cancelled);
}

#[test]
fn a_removed_job_comes_back_to_its_place() {
    let mut jobs = Jobs::default();
    for id in ["a", "b", "c"] {
        jobs.add(id);
    }
    let before = jobs.clone();
    let removed = jobs.remove("b").unwrap();
    assert_eq!(jobs.ids(), ["a", "c"]);
    let mut other = jobs.clone();
    assert!(jobs.restore(removed.clone()) && !jobs.restore(removed.clone()));
    assert_eq!(jobs, before);
    other.translate("b2".into(), order("/d/b.pdf"));
    assert!(!other.restore(removed));
}

#[test]
fn only_so_many_jobs_that_ended_are_kept() {
    let mut jobs = Jobs::default();
    for i in 0..MOST_FINISHED + 5 {
        let id = format!("a{i}");
        jobs.add(&id);
        jobs.begin(&id);
        jobs.finish(&id);
    }
    jobs.add("new");
    assert_eq!((jobs.all().len(), jobs.ids()[0]), (MOST_FINISHED + 1, "a5"));
}

// ---------- Rebuilding and adding pages ----------

#[test]
fn rebuilds_go_first() {
    let mut jobs = Jobs::default();
    for id in ["a", "b"] {
        jobs.add(id);
    }
    jobs.begin("a");
    assert!(jobs.rebuild("r1".into(), order("/d/x.pdf")) && jobs.rebuild("r2".into(), order("/d/y.pdf")));
    assert_eq!(jobs.ids(), ["a", "r1", "r2", "b"]);
    // One that waits takes the new edits as well, one that works has read them.
    assert!(!jobs.rebuild("r3".into(), order("/d/x.pdf")));
    jobs.finish("a");
    jobs.begin("r1");
    assert!(jobs.rebuild("r3".into(), order("/d/x.pdf")) && !jobs.rebuild("r4".into(), order("/d/x.pdf")));
    // A translation applies them.
    assert!(!jobs.rebuild("rb".into(), order("/d/b.pdf")));
}

#[test]
fn pages_join_a_job_that_waits() {
    let mut jobs = Jobs::default();
    let add = |jobs: &mut Jobs, id: &str, spec: &str| jobs.append(id.into(), pages(spec, None));
    assert_eq!(add(&mut jobs, "a", "21-42"), Added::New);
    assert_eq!([add(&mut jobs, "b", "43-62"), add(&mut jobs, "c", "100,50-55")], [Added::Joined; 2]);
    assert_eq!(jobs.get("a").unwrap().order.pages.as_deref(), Some("21-62,100"));
    jobs.begin("a");
    assert_eq!(add(&mut jobs, "d", "63-70"), Added::New);
    assert_eq!(add(&mut jobs, "e", "71-80"), Added::Joined);
    assert_eq!(jobs.get("d").unwrap().order.pages.as_deref(), Some("63-80"));
    // All pages are still written as pages: adding pages needs some.
    add(&mut jobs, "f", "1-634");
    assert_eq!(jobs.get("d").unwrap().order.pages.as_deref(), Some("1-634"));
    assert!(!jobs.translate("t".into(), order(BOOK)));
}

#[test]
fn a_rebuild_comes_after_the_pages_that_are_added() {
    let mut jobs = Jobs::default();
    jobs.append("a".into(), pages("21-42", None));
    jobs.add("x");
    jobs.begin("a");
    assert!(jobs.rebuild("r".into(), order(BOOK)));
    assert_eq!(jobs.ids(), ["a", "r", "x"]);
    assert_eq!(jobs.append("b".into(), pages("43-62", None)), Added::New);
    assert_eq!(jobs.ids(), ["a", "r", "x", "b"]);
    assert!(!jobs.rebuild("r2".into(), order(BOOK)));

    let mut jobs = Jobs::default();
    jobs.add("x");
    jobs.append("a".into(), pages("21-42", None));
    jobs.rebuild("r".into(), order(BOOK));
    assert_eq!(jobs.ids(), ["x", "a", "r"]);
}

#[test]
fn pages_translated_again_join_only_the_same_way() {
    let mut jobs = Jobs::default();
    jobs.append("a".into(), Order { estimate: Some(estimate(10, Some(0.1))), ..pages("21-30", None) });
    jobs.append("b".into(), Order { estimate: Some(estimate(2, Some(0.05))), ..pages("5-6", Some(Again::Reuse)) });
    let a = &jobs.get("a").unwrap().order;
    assert_eq!((a.pages.as_deref(), a.options.again), (Some("5-6,21-30"), Some(Again::Reuse)));
    let sum = a.estimate.as_ref().unwrap();
    assert!((sum.usd.unwrap() - 0.15).abs() < 1e-9 && sum.pages == 12 && sum.steps.unwrap().translate == Some(60.0));
    assert_eq!(jobs.append("c".into(), pages("7", Some(Again::Fresh))), Added::New);
    jobs.append("d".into(), pages("40", None));
    jobs.append("e".into(), pages("8", Some(Again::Fresh)));
    assert_eq!(jobs.all().iter().map(|job| job.order.pages.as_deref().unwrap()).collect::<Vec<_>>(), ["5-6,21-30,40", "7-8"]);
    // One without an estimate leaves the sum unknown.
    assert_eq!(jobs.get("a").unwrap().order.estimate, None);
}

// ---------- Once more ----------

#[test]
fn trying_again_keeps_the_choices_and_the_cache() {
    let mut jobs = Jobs::default();
    let options = Options { ignore_cache: true, lang: Some(Lang::Ja), ..pages("43-62", Some(Again::Fresh)).options };
    jobs.append("a".into(), Order { options: options.clone(), ..pages("43-62", None) });
    jobs.begin("a");
    jobs.exited("a", Some(1), false);
    assert!(jobs.retry("a", "b".into(), None));
    let job = &jobs.all()[0];
    assert_eq!((job.id.as_str(), job.kind, job.order.pages.as_deref()), ("b", Kind::Append, Some("43-62")));
    assert_eq!(job.order.options, Options { ignore_cache: false, ..options });

    jobs.rebuild("r".into(), order("/d/x.pdf"));
    jobs.begin("r");
    jobs.exited("r", None, true);
    assert!(jobs.retry("r", "r2".into(), None));
    assert_eq!(jobs.get("r2").unwrap().kind, Kind::Rebuild);
    jobs.begin("r2");
    jobs.finish("r2");
    assert!(!jobs.retry("r2", "r3".into(), None));
}

#[test]
fn going_on_with_another_model_remembers_the_first() {
    let mut jobs = Jobs::default();
    let first = order("/d/a.pdf");
    jobs.translate("a".into(), Order { estimate: Some(estimate(1, Some(0.5))), ..first.clone() });
    let mut step = |id: &str, next: &str, model: Option<&str>| {
        jobs.begin(id);
        jobs.fail(id, "plan_limit");
        assert!(jobs.retry(id, next.into(), model));
        jobs.get(next).unwrap().order.clone()
    };
    let same = step("a", "b", Some("openai/stub"));
    assert_eq!((same.estimate.unwrap().usd, same.earlier_models.len()), (Some(0.5), 0));
    let second = step("b", "c", Some("new/x"));
    assert_eq!((second.options.model.as_deref(), second.earlier_models.as_slice(), second.estimate.unwrap().usd), (Some("new/x"), &["openai/stub".to_owned()][..], None));
    assert_eq!(step("c", "d", None).earlier_models, ["openai/stub"]);
    assert_eq!(step("d", "e", Some("openai/stub")).earlier_models, ["openai/stub", "new/x"]);
}

// ---------- Progress, with what the core really sent ----------

const FRESH: &str = include_str!("fixtures/progress-fresh.jsonl");
const REUSED: &str = include_str!("fixtures/progress-glossary-reused.jsonl");

fn lines(raw: &str) -> Vec<(f64, Value)> {
    let line = |line: &str| -> Value { serde_json::from_str(line).unwrap() };
    raw.trim().lines().map(line).map(|line| (line["t"].as_f64().unwrap(), line["event"].clone())).collect()
}

/// The job after the first event for which `until` holds, `0.0` being its start.
fn replay(lines: &[(f64, Value)], estimate: Option<Estimate>, until: impl Fn(&Value) -> bool) -> (Job, Instant) {
    let start = Instant::now();
    let mut jobs = Jobs::default();
    jobs.translate("j".into(), Order { estimate, ..order("/d/bert.pdf") });
    jobs.starting("j", start);
    jobs.started("j");
    for (at, event) in lines {
        jobs.event("j", event, start + Duration::from_secs_f64(*at));
        if until(event) {
            break;
        }
    }
    (jobs.get("j").unwrap().clone(), start)
}

fn two_pages() -> Option<Estimate> {
    Some(estimate(2, Some(0.002)))
}

#[test]
fn steps_follow_the_events_of_the_core() {
    use StepState::*;
    let is = |kind: &'static str, stage: &'static str| move |e: &Value| e["type"] == kind && e["stage"] == stage;
    let fresh = lines(FRESH);
    assert_eq!(step_states(&replay(&fresh, None, is("stage", "glossary")).0), [Skipped, Active, Todo]);
    assert_eq!(step_states(&replay(&fresh, None, is("stage", "translate")).0), [Skipped, Done, Active]);
    let reused = replay(&lines(REUSED), None, is("progress", "translate")).0;
    assert_eq!(step_states(&reused), [Skipped, Skipped, Active]);
    assert!(line(&reused).starts_with("Bước 3/3: "));
}

#[test]
fn time_left_counts_the_steps_ahead() {
    let fresh = lines(FRESH);
    let half = replay(&fresh, two_pages(), |e| e["percent"] == 50.0).0;
    assert!((seconds_left(&half).unwrap() - (2.0 * 0.5 + 10.0 + 9.0)).abs() < 1e-9);
    let (job, start) = replay(&fresh, two_pages(), |e| e["message"] == "Translate Paragraphs");
    assert!((seconds_left(&job).unwrap() - (10.0 * (1.0 - 0.405 / 0.95) + 9.0)).abs() < 1e-9);
    assert!(percent(&job, start + Duration::from_secs(10)).unwrap() > 0.0);
    assert_eq!(pages_done(&job), Some((0, 2)));
    assert_eq!(pages_done(&replay(&fresh, two_pages(), |e| e["stage"] == "translate" && e["percent"].as_f64() >= Some(90.0)).0), Some((1, 2)));
    // Unknown numbers give no time rather than a wrong one.
    assert_eq!(seconds_left(&replay(&fresh, None, |e| e["percent"] == 50.0).0), None);
    let no_map = estimate(2, None);
    let no_map = Estimate { steps: no_map.steps.map(|steps| Steps { map: None, ..steps }), ..no_map };
    assert_eq!(seconds_left(&replay(&fresh, Some(no_map), |e| e["percent"] == 50.0).0), None);
}

#[test]
fn the_bar_is_not_full_before_the_end() {
    let (mut job, start) = replay(&lines(FRESH), two_pages(), |e| e["message"] == "Dựng bản đồ đoạn");
    let at = |job: &Job, seconds| percent(job, start + Duration::from_secs(seconds)).unwrap();
    assert!(is_finishing(&job) && line(&job).starts_with("Bước 3/3: Đang hoàn tất"));
    assert_eq!((seconds_left(&job), at(&job, 12)), (None, 99.0));
    job.percent = 94.9;
    assert!(!is_finishing(&job) && at(&job, 9000) <= 95.0);
    let last = replay(&lines(FRESH), two_pages(), |_| false).0;
    assert_eq!(last.cost_usd, lines(FRESH).last().unwrap().1["result"]["cost_usd"].as_f64());
}

#[test]
fn downloads_of_the_first_time_stand_apart() {
    let message = "Đang tải phần nhận diện bố cục (75 MB, chỉ một lần)";
    let download = |percent: f64| json!({"type": "progress", "stage": "prepare", "percent": percent, "current": null, "total": null, "message": message, "cost_usd": 0});
    let plain = lines(FRESH);
    let mut run = vec![(1.0, download(0.0)), (30.0, download(42.0)), (61.0, download(100.0))];
    run.extend(plain.iter().map(|(at, event)| (at + 60.0, event.clone())));
    let (job, start) = replay(&run, two_pages(), |e| e["percent"] == 42.0);
    assert_eq!(line(&job), format!("{message} · 42%"));
    assert_eq!((step_states(&job), percent(&job, start + Duration::from_secs(30)), seconds_left(&job)), ([StepState::Todo; 3], None, None));
    // Afterwards the bar is where it would be without a download, and never goes back.
    let bar = |lines: &[(f64, Value)]| {
        let (job, start) = replay(lines, two_pages(), |_| false);
        percent(&job, start + Duration::from_secs_f64(lines.last().unwrap().0)).unwrap()
    };
    let mut before = 0.0;
    for n in 1..plain.len() {
        let with = bar(&run[..n + 3]);
        assert!((with - bar(&plain[..n])).abs() < 6.0 && with >= before, "{n}");
        before = with;
    }
    // OCR may be over before a download.
    let ocr = json!({"type": "stage", "stage": "ocr", "message": "", "cost_usd": 0});
    assert_eq!(step_states(&replay(&[(0.5, ocr), (1.0, download(1.0))], None, |_| false).0)[0], StepState::Done);
    assert_eq!(job.stage, Some(Stage::Prepare));
}

#[test]
fn durations_are_short() {
    assert_eq!([45, 600, 3900].map(|s| duration_text(Duration::from_secs(s))), ["45 giây", "10 phút", "1 giờ 05 phút"]);
}

// ---------- Why it stopped ----------

fn failed(message: &str, code: Option<&str>, model: &str) -> Job {
    let mut jobs = Jobs::default();
    jobs.add("a");
    let mut job = jobs.get("a").unwrap().clone();
    job.order.options.model = Some(model.into());
    job.phase = Phase::Failed(Failure { message: message.into(), code: code.map(str::to_owned), ..Default::default() });
    job
}

#[test]
fn errors_are_explained_by_their_words() {
    for (message, title, fix) in [
        ("thiếu key cho model openai/gpt: đặt OPENAI_API_KEY", "Thiếu key của nhà cung cấp", Fix::Settings),
        ("Chưa nhập API key cho OpenAI.", "Thiếu key của nhà cung cấp", Fix::Settings),
        ("Incorrect API key (401)", "Key bị từ chối", Fix::Settings),
        ("OpenrouterException - 402 Payment Required", "Tài khoản hết hạn mức", Fix::Settings),
        ("429 Too Many Requests", "Nhà cung cấp đang giới hạn số lần gọi", Fix::Retry),
        ("Connection refused", "Mất kết nối tới nhà cung cấp", Fix::Retry),
        ("chưa đăng nhập Claude (model claude/x)", "Chưa đăng nhập tài khoản", Fix::Settings),
        ("Phiên đăng nhập Claude đã hết hạn, hãy đăng nhập lại.", "Chưa đăng nhập tài khoản", Fix::Settings),
        ("Lõi dịch đã thoát bất ngờ (mã 1).", "Lõi dịch không chạy được", Fix::Core),
        ("điều gì đó lạ", "Lỗi khi dịch", Fix::Retry),
    ] {
        let why = explain(&failed(message, None, "x/y"));
        assert_eq!((why.title.as_str(), why.fix), (title, fix), "{message}");
    }
    let mut stopped = failed("", None, "x/y");
    stopped.phase = Phase::Cancelled;
    assert_eq!(explain(&stopped).title, "Đã dừng");
}

#[test]
fn a_code_counts_more_than_words() {
    let by = |code: &str, model: &str| explain(&failed("429 lạ", Some(code), model));
    for (code, model, title, fix, resume) in [
        ("auth", "claude/x", "Đã mất đăng nhập Claude", Fix::Settings, true),
        ("auth", "openrouter-account/a/b", "Đã mất đăng nhập OpenRouter", Fix::Settings, true),
        ("auth", "anthropic/x", "Key bị từ chối", Fix::Settings, true),
        ("auth", "zai/x", "Key bị từ chối", Fix::Settings, true),
        ("plan_limit", "claude/x", "Gói Claude đã hết lượt", Fix::Limit, true),
        ("billing", "claude/x", "Gói Claude đòi trả thêm tiền", Fix::Limit, true),
        ("billing", "openrouter/x", "Tài khoản hết tiền", Fix::Limit, true),
        ("gateway", "x/y", "Cổng model không chạy được", Fix::Core, true),
        ("network", "x/y", "Không gọi được nhà cung cấp", Fix::Retry, true),
        ("rate_limit", "x/y", "Nhà cung cấp đang giới hạn số lần gọi", Fix::Retry, true),
        ("internal", "x/y", "Lượt gọi model bị lỗi", Fix::Retry, true),
        ("bad_request", "x/y", "Model từ chối yêu cầu", Fix::Settings, false),
        ("truncated", "x/y", "Model trả lời bị cắt ngang", Fix::Settings, false),
        ("pdf_password", "x/y", "PDF có mật khẩu", Fix::Retry, false),
        ("pdf_broken", "x/y", "File PDF bị hỏng", Fix::Retry, false),
        ("pdf_translated", "x/y", "File này đã là bản dịch", Fix::Retry, false),
        ("disk_full", "x/y", "Ổ đĩa đã đầy", Fix::Retry, false),
        ("asset_download", "x/y", "Chưa tải được phần cần cho lần dịch đầu", Fix::Retry, false),
        ("file_access", "x/y", "Không đọc hoặc ghi được file", Fix::Retry, false),
        // Not known yet: by the words.
        ("ma_moi", "x/y", "Nhà cung cấp đang giới hạn số lần gọi", Fix::Retry, false),
    ] {
        let why = by(code, model);
        assert_eq!((why.title.as_str(), why.fix, why.resume), (title, fix, resume), "{code} {model}");
    }
    // Nobody with a plan is sent to a key that costs money.
    assert!(["auth", "plan_limit", "billing"].iter().all(|code| !by(code, "claude/x").hint.contains("key")));
}

#[test]
fn a_job_can_go_on_with_the_model_of_the_settings() {
    let limit = failed("", Some("plan_limit"), "claude/x");
    assert_eq!(other_model(&limit, " openai/y "), Some("openai/y"));
    assert_eq!([other_model(&limit, "claude/x"), other_model(&limit, " ")], [None, None]);
    assert_eq!(other_model(&failed("", Some("gateway"), "claude/x"), "openai/y"), None);
    assert_eq!(other_model(&failed("", Some("pdf_broken"), "claude/x"), "openai/y"), None);
}
