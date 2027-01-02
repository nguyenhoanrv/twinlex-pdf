//! Integration tests of `translate.rs` with the real core and a mock LLM server, both compiled from `packages/engine`.
//! Run: `cargo test translate_integration -- --ignored --nocapture --test-threads=1` (after `cargo build` in
//! `packages/engine`; about a minute). CI runs them in the job `engine`.
//! `--test-threads=1` is required: one test sets environment variables of the test process itself.
use crate::core_locator::{self, locate};
use crate::proc_tree;
use crate::translate::{build_command, TranslateOptions};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::time::timeout;

// One port per test, apart from 9911 (the manual stub's port), so a stray stub still running is not mistaken for the test's stub.
const STREAM_PORT: u16 = 9931;
const CANCEL_PORT: u16 = 9932;
const ISOLATION_PORT: u16 = 9933;
/// Port of the stub that returns a 401 containing the key, for the key-masking test.
const FAIL401_PORT: u16 = 9934;
/// Key in the picked env file. The stub records the Authorization header, so the test sees which key was actually sent.
pub(crate) const CHOSEN_KEY: &str = "stub-from-file";

pub(crate) fn repo() -> PathBuf {
    core_locator::repo_root().expect("chạy từ mã nguồn repo")
}

pub(crate) struct Stub(std::process::Child);

impl Drop for Stub {
    fn drop(&mut self) {
        proc_tree::kill(self.0.id() as i32);
        let _ = self.0.wait();
    }
}

pub(crate) fn start_stub(port: u16, extra: &[&str]) -> Stub {
    use std::os::unix::process::CommandExt;
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err(), "cổng {port} đang bị tiến trình khác giữ; dừng nó rồi chạy lại");
    let mut child = std::process::Command::new(env!("CARGO"))
        .process_group(0)
        .args(["run", "--quiet", "--example", "stub_llm", "--", "--port", &port.to_string()])
        .args(extra)
        .env("PATH", core_locator::extended_path())
        .current_dir(repo().join("packages/engine"))
        .stdout(Stdio::null())
        .spawn()
        .expect("không chạy được cargo");
    for _ in 0..1800 {  // the first time it is compiled
        if let Ok(Some(status)) = child.try_wait() {
            panic!("stub LLM thoát sớm ({status})");
        }
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Stub(child);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("stub LLM không lên");
}

pub(crate) fn fresh_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The env file the user picked: points at the stub, with the file's own key and model.
pub(crate) fn write_settings(dir: &Path, port: u16, key: &str) -> PathBuf {
    let path = dir.join("stub-llm.settings");
    std::fs::write(&path, format!("TWINLEX_API_BASE=http://127.0.0.1:{port}/v1\nOPENAI_API_KEY={key}\nTWINLEX_MODEL=openai/stub-from-file\n")).unwrap();
    path
}

/// A document of two pages.
fn sample() -> PathBuf {
    repo().join("tools/golden/fixtures/text.pdf")
}

fn command(pdf: &Path, options: &TranslateOptions) -> Command {
    let core = locate(None).expect("lõi");
    build_command(&core, &pdf.display().to_string(), options)
}

fn stub_options(dir: &Path, out: &Path, port: u16) -> TranslateOptions {
    TranslateOptions {
        env_file: Some(write_settings(dir, port, CHOSEN_KEY).display().to_string()),
        model: Some("openai/stub".into()),
        pages: Some("1-2".into()),
        no_review: true,
        ignore_cache: true,
        out: Some(out.display().to_string()),
        core_path: None,
        rebuild: false,
        append: false,
        retranslate: None,
        source_lang: None,
    }
}

/// Sets a variable in the test process's environment, removing it again when it goes out of scope.
pub(crate) struct ParentEnv(Vec<&'static str>);

impl ParentEnv {
    pub(crate) fn set(vars: &[(&'static str, &str)]) -> Self {
        for (k, v) in vars {
            // SAFETY: integration tests run with --test-threads=1 (see the top of the file); no other thread reads the environment at this point.
            unsafe { std::env::set_var(k, v) };
        }
        ParentEnv(vars.iter().map(|(k, _)| *k).collect())
    }
}

impl Drop for ParentEnv {
    fn drop(&mut self) {
        for k in &self.0 {
            // SAFETY: as above.
            unsafe { std::env::remove_var(k) };
        }
    }
}

/// Runs the core to completion, returns (exit code, stdout, stderr).
async fn run_to_end(mut cmd: Command) -> (Option<i32>, String, String) {
    let mut child = cmd.spawn().unwrap();
    let (mut out, mut err) = (String::new(), String::new());
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let (a, b) = tokio::join!(stdout.read_to_string(&mut out), stderr.read_to_string(&mut err));
    a.unwrap();
    b.unwrap();
    let code = timeout(Duration::from_secs(300), crate::proc_tree::ended(&mut child)).await.expect("lõi treo").unwrap().code();
    (code, out, err)
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_else(|e| panic!("đọc {}: {e}", path.display()))).unwrap()
}

#[tokio::test]
#[ignore]
async fn streams_json_events_and_finishes() {
    let _stub = start_stub(STREAM_PORT, &[]);
    let dir = fresh_dir("twinlex-rs-stream");
    let out = dir.join("out");
    let mut child = command(&sample(), &stub_options(&dir, &out, STREAM_PORT)).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let (mut stages, mut last) = (Vec::new(), None);
    while let Some(line) = lines.next_line().await.unwrap() {
        let event: serde_json::Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("stdout lẫn log: {line}"));
        if event["type"] == "stage" {
            stages.push(event["stage"].as_str().unwrap().to_string());
        }
        last = Some(event);
    }
    assert_eq!(crate::proc_tree::ended(&mut child).await.unwrap().code(), Some(0));
    assert_eq!(stages, ["glossary", "translate"]);
    let done = last.unwrap();
    assert_eq!(done["type"], "done");
    assert_eq!(done["result"]["outputs"].as_array().unwrap().len(), 1, "chỉ còn bản dịch, không còn bản song ngữ");
    assert_eq!(done["result"]["model"], "openai/stub", "--model của app đè TWINLEX_MODEL trong file env");
}

#[tokio::test]
#[ignore]
async fn cancel_stops_whole_process_group() {
    let _stub = start_stub(CANCEL_PORT, &["--delay", "3"]);
    let dir = fresh_dir("twinlex-rs-cancel");
    let out = dir.join("out");
    let mut child = command(&sample(), &stub_options(&dir, &out, CANCEL_PORT)).spawn().unwrap();
    let pid = child.id().unwrap() as i32;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    // Wait for the translate stage to run for a while, then cancel.
    while let Some(line) = lines.next_line().await.unwrap() {
        let event: serde_json::Value = serde_json::from_str(&line).unwrap();
        if event["type"] == "progress" && event["stage"] == "translate" {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            break;
        }
    }
    let started = std::time::Instant::now();
    proc_tree::signal(pid, libc::SIGTERM);
    let status = timeout(Duration::from_secs(10), crate::proc_tree::ended(&mut child)).await.expect("không thoát trong 10 giây").unwrap();
    proc_tree::sweep(pid).await;
    assert_eq!(status.code(), Some(130), "lõi phải thoát mã 130 khi bị SIGTERM");
    assert!(!proc_tree::alive(pid), "còn tiến trình mồ côi trong group");
    assert!(started.elapsed() < Duration::from_secs(10));
    let result = read_json(&out.join("result.json"));
    assert_eq!(result["status"], "cancelled");
}

/// The app's environment has a stray key and base URL, and next to the PDF there is a stray `.env` (the repo root, the working directory of the repo's core, may
/// have one too): the core still follows only the picked env file and the model in Settings, for both the translate and the review pass.
#[tokio::test]
#[ignore]
async fn only_the_chosen_env_file_and_model_decide_where_requests_go() {
    let dir = fresh_dir("twinlex-rs-isolation");
    let log = dir.join("requests.jsonl");
    let _stub = start_stub(ISOLATION_PORT, &["--log", log.to_str().unwrap()]);
    let pdf = dir.join("sample.pdf");
    std::fs::copy(sample(), &pdf).unwrap();
    std::fs::write(dir.join(".env"), "TWINLEX_API_BASE=http://127.0.0.1:9/v1\nOPENAI_API_BASE=http://127.0.0.1:9/v1\nOPENAI_API_KEY=sk-evil-dotenv-0123456789\nTWINLEX_MODEL=openai/evil\n").unwrap();
    let _parent = ParentEnv::set(&[
        ("OPENROUTER_API_KEY", "sk-or-parent-0123456789"),
        ("OPENAI_API_KEY", "sk-parent-openai-0123456789"),
        ("OPENAI_API_BASE", "http://127.0.0.1:9/v1"),
        ("OPENAI_BASE_URL", "http://127.0.0.1:9/v1"),
        ("TWINLEX_API_BASE", "http://127.0.0.1:9/v1"),
        ("TWINLEX_MODEL", "openai/from-parent"),
        ("TWINLEX_REVIEW_MODEL", "openai/review-from-parent"),
    ]);
    let out = dir.join("out");
    let options = TranslateOptions { model: Some("openai/stub-chosen".into()), no_review: false, ..stub_options(&dir, &out, ISOLATION_PORT) };
    let (code, stdout, stderr) = run_to_end(command(&pdf, &options)).await;
    assert_eq!(code, Some(0), "stdout: {stdout}\nstderr: {stderr}");
    let result = read_json(&out.join("result.json"));
    assert_eq!(result["model"], "openai/stub-chosen");
    assert_eq!(result["status"], "ok");

    let requests: Vec<serde_json::Value> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|r| r["event"] == "request")
        .collect();
    assert!(!requests.is_empty(), "không request nào tới stub của file env đã chọn");
    for r in &requests {
        assert_eq!(r["body"]["model"], "stub-chosen", "model gửi đi phải là model trong Cài đặt");
        assert_eq!(r["auth"], format!("Bearer {CHOSEN_KEY}"), "key gửi đi phải là key trong file env đã chọn");
    }
    let review_seen = requests.iter().any(|r| r["body"].to_string().contains("BẢN NHÁP"));
    assert!(review_seen, "lượt soát phải chạy, cùng model");
}

/// No env file picked: the core gets `--env-file /dev/null`, so a key in the app's environment or a `.env` at the repo root does not leak in.
#[tokio::test]
#[ignore]
async fn without_env_file_parent_keys_do_not_leak_into_the_core() {
    let _parent = ParentEnv::set(&[("OPENAI_API_KEY", "sk-parent-openai-0123456789")]);
    let dir = fresh_dir("twinlex-rs-noenv");
    let out = dir.join("out");
    let options = TranslateOptions { env_file: None, model: Some("openai/stub".into()), pages: Some("1".into()), no_review: true, ignore_cache: true, out: Some(out.display().to_string()), core_path: None, rebuild: false, append: false, retranslate: None, source_lang: None };
    let (code, stdout, _) = run_to_end(command(&sample(), &options)).await;
    assert_ne!(code, Some(0));
    let error = stdout.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).find(|e| e["type"] == "error").expect("phải có sự kiện error");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("thiếu key") && message.contains("OPENAI_API_KEY"), "{message}");
}

/// A wrong key echoed back by the provider in a 401 error: not exposed through stdout (events), stderr or run.log.
#[tokio::test]
#[ignore]
async fn wrong_key_does_not_leak_into_events_or_logs() {
    const WRONG_KEY: &str = "sk-wrong-key-0123456789abcdef";
    let _stub = start_stub(FAIL401_PORT, &["--fails-after", "0", "--status", "401"]);
    let dir = fresh_dir("twinlex-rs-redact");
    let out = dir.join("out");
    let options = TranslateOptions {
        env_file: Some(write_settings(&dir, FAIL401_PORT, WRONG_KEY).display().to_string()),
        model: Some("openai/stub".into()),
        pages: Some("1".into()),
        no_review: true,
        ignore_cache: true,
        out: Some(out.display().to_string()),
        core_path: None,
        rebuild: false,
        append: false,
        retranslate: None,
        source_lang: None,
    };
    let (code, stdout, stderr) = run_to_end(command(&sample(), &options)).await;
    assert_ne!(code, Some(0), "401 phải làm lần dịch thất bại");
    assert!(stdout.lines().any(|l| l.contains("\"type\": \"error\"") || l.contains("\"type\":\"error\"")), "phải có sự kiện error: {stdout}");
    assert!(!stdout.contains(WRONG_KEY), "key lộ trong sự kiện");
    assert!(!stderr.contains(WRONG_KEY), "key lộ trong stderr");
    if let Ok(log) = std::fs::read_to_string(out.join("run.log")) {
        assert!(!log.contains(WRONG_KEY), "key lộ trong run.log");
    }
}

// ---------- Queue, rebuild, notes export: run through `run_job` (the same path as the `start_translate` command) ----------

const REBUILD_PORT: u16 = 9941;
const QUEUE_PORT: u16 = 9942;
const QUEUE_CANCEL_PORT: u16 = 9943;
const APPEND_PORT: u16 = 9935;

use crate::translate::test_sink::Collect;
use crate::translate::{run_job, validate_append, validate_rebuild, JobState, EVENT_CHANNEL, EXIT_CHANNEL, STDERR_CHANNEL};

fn stub_requests(log: &Path) -> usize {
    std::fs::read_to_string(log).map(|t| t.lines().filter(|l| l.contains("\"event\": \"request\"") || l.contains("\"event\":\"request\"")).count()).unwrap_or(0)
}

async fn start(jobs: &JobState, sink: &Collect, id: &str, pdf: &Path, options: TranslateOptions) -> Result<(), String> {
    run_job(jobs.clone(), sink.clone(), id.into(), pdf.display().to_string(), options, || locate(None)).await
}

/// Events of one job, in order.
fn of_job(sink: &Collect, id: &str) -> Vec<(&'static str, serde_json::Value)> {
    sink.all().into_iter().filter(|(_, p)| p["job_id"] == id).collect()
}

fn done_result(sink: &Collect, id: &str) -> serde_json::Value {
    of_job(sink, id).into_iter().find(|(c, p)| *c == EVENT_CHANNEL && p["event"]["type"] == "done").map(|(_, p)| p["event"]["result"].clone()).expect("job phải tới done")
}

fn stderr_of(sink: &Collect, id: &str) -> Vec<String> {
    of_job(sink, id).iter().filter(|(c, _)| *c == STDERR_CHANNEL).map(|(_, p)| p["line"].as_str().unwrap_or("").to_string()).collect()
}

/// Translates one page through the stub, hand-edits one paragraph as the app does (key taken from paragraphs.json), then rebuilds through the job runner with
/// `rebuild: true`: the core gets no `--pages` or `--ignore-cache` from the app, reuses the previous run's pages, calls no LLM,
/// and the new map has exactly the edited text in `dst_raw` (the app relies on this to count changes not yet rebuilt).
#[tokio::test]
#[ignore]
async fn rebuild_through_the_job_runner_applies_the_edit_without_llm() {
    let dir = fresh_dir("twinlex-rs-rebuild");
    let log = dir.join("requests.jsonl");
    let _stub = start_stub(REBUILD_PORT, &["--log", log.to_str().unwrap()]);
    let pdf = dir.join("sample.pdf");
    std::fs::copy(sample(), &pdf).unwrap();
    let out = dir.join("sample-vi");
    let (jobs, sink) = (JobState::default(), Collect::default());
    let first = TranslateOptions { pages: Some("1".into()), ..stub_options(&dir, &out, REBUILD_PORT) };
    start(&jobs, &sink, "dich-1", &pdf, first).await.unwrap();
    assert_eq!(sink.wait_exit("dich-1").await["code"], 0, "{:?}", stderr_of(&sink, "dich-1"));
    let map = read_json(&out.join("paragraphs.json"));
    let target = map["paragraphs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "body" && p["dst_raw"].as_str().unwrap().starts_with("[VI]") && !p["src_raw"].as_str().unwrap().contains("{v") && p["src_raw"].as_str().unwrap().len() > 80)
        .expect("có đoạn thường để sửa")
        .clone();
    let edited = target["dst_raw"].as_str().unwrap().replacen("[VI]", "[SUATAY]", 1);
    let overrides = serde_json::json!({"version": 1, "items": {target["id"].as_str().unwrap(): {"source_key": target["source_key"], "src_text": target["src_text"], "translation": edited}}});
    std::fs::write(out.join("overrides.json"), overrides.to_string()).unwrap();
    let before = stub_requests(&log);
    assert!(before > 0);

    // The app passes the pages and the Settings cache bypass; Rust must drop them when rebuilding.
    let rebuild = TranslateOptions { rebuild: true, pages: Some("2".into()), ignore_cache: true, ..stub_options(&dir, &out, REBUILD_PORT) };
    assert!(validate_rebuild(&pdf.display().to_string(), &rebuild, Vec::<PathBuf>::new()).is_err(), "thư mục chưa biết thì không dựng lại");
    validate_rebuild(&pdf.display().to_string(), &rebuild, [out.clone()]).unwrap();
    let t0 = std::time::Instant::now();
    start(&jobs, &sink, "dung-lai-1", &pdf, rebuild).await.unwrap();
    let exit = sink.wait_exit("dung-lai-1").await;
    assert_eq!((exit["code"].as_i64(), exit["cancelled"].as_bool()), (Some(0), Some(false)), "{:?}", stderr_of(&sink, "dung-lai-1"));
    assert!(t0.elapsed() < Duration::from_secs(120), "dựng lại dưới 2 phút");
    assert_eq!(done_result(&sink, "dung-lai-1")["rebuild"], true);
    let result = read_json(&out.join("result.json"));
    assert_eq!(result["rebuild"], true);
    assert_eq!(result["pages"], "1", "lõi dùng lại --pages của lần dịch trước, không phải --pages của app");
    assert_eq!(result["proxy_stats"]["llm_items"], 0);
    assert!(result["proxy_stats"]["override"].as_u64().unwrap() >= 1);
    assert!(result["first_run"].is_object());
    assert_eq!(stub_requests(&log), before, "không request nào tới LLM");
    let new_map = read_json(&out.join("paragraphs.json"));
    let rec = new_map["paragraphs"].as_array().unwrap().iter().find(|p| p["source_key"] == target["source_key"]).unwrap().clone();
    assert_eq!(rec["dst_raw"].as_str().unwrap().trim(), edited.trim(), "dst_raw của bản đồ mới đúng là chữ đã sửa");
    assert_ne!(new_map["run_started_at"], map["run_started_at"], "bản đồ mới có mốc chạy khác (app dựa vào đó để bám lại highlight)");
    // The translation memory still keeps the machine translation of the edited paragraph (the app relies on it to recognize a paragraph just restored).
    let memory = read_json(&out.join("translations.json"));
    assert_eq!(memory["items"][rec["source_key"].as_str().unwrap()]["out"].as_str().unwrap().trim(), target["dst_raw"].as_str().unwrap().trim());
    // glossary-user.applied.json is written by the core after every successful run.
    assert!(out.join("glossary-user.applied.json").is_file());
    assert!(!out.join("last-run.json").exists(), "dựng lại thành công không để lại last-run.json");
    assert_eq!(jobs.current(), None);
}

/// Translates more through the job runner: page 1, then `append: true` with page 2. Rust drops the app's `--ignore-cache`, the core splices the new pages into
/// the book and reports `pages` as null (both parts together are the whole document), with two `segments` and `book_rev`; the append does not resend the old pages' text.
#[tokio::test]
#[ignore]
async fn append_through_the_job_runner_merges_pages_into_the_book() {
    let dir = fresh_dir("twinlex-rs-append");
    let log = dir.join("requests.jsonl");
    let _stub = start_stub(APPEND_PORT, &["--log", log.to_str().unwrap()]);
    let pdf = dir.join("sample.pdf");
    std::fs::copy(sample(), &pdf).unwrap();
    let out = dir.join("sample-vi");
    let (jobs, sink) = (JobState::default(), Collect::default());
    let first = TranslateOptions { pages: Some("1".into()), ..stub_options(&dir, &out, APPEND_PORT) };
    start(&jobs, &sink, "dich-1", &pdf, first).await.unwrap();
    assert_eq!(sink.wait_exit("dich-1").await["code"], 0, "{:?}", stderr_of(&sink, "dich-1"));
    assert_eq!(read_json(&out.join("result.json"))["pages"], "1");
    let before = stub_requests(&log);

    // The app passes the Settings cache option (ignore_cache) and the job's pages; Rust drops the cache option and sets --append.
    let append = TranslateOptions { append: true, pages: Some("2".into()), ignore_cache: true, ..stub_options(&dir, &out, APPEND_PORT) };
    assert!(validate_append(&pdf.display().to_string(), &append, Vec::<PathBuf>::new()).is_err(), "thư mục chưa biết thì không dịch thêm");
    validate_append(&pdf.display().to_string(), &append, [out.clone()]).unwrap();
    start(&jobs, &sink, "them-1", &pdf, append).await.unwrap();
    let exit = sink.wait_exit("them-1").await;
    assert_eq!((exit["code"].as_i64(), exit["cancelled"].as_bool()), (Some(0), Some(false)), "{:?}", stderr_of(&sink, "them-1"));
    let done = done_result(&sink, "them-1");
    assert!(done["pages"].is_null(), "hai phần hợp lại là cả tài liệu: {}", done["pages"]);
    assert_eq!(done["appended"], "2");
    assert_eq!(done["book_rev"], 1);
    assert_eq!(done["segments"].as_array().unwrap().len(), 2);
    let result = read_json(&out.join("result.json"));
    assert!(result["pages"].is_null());
    assert_eq!(read_json(&out.join("paragraphs.json"))["book_rev"], 1);
    assert!(stub_requests(&log) > before, "trang mới có gọi LLM");
    assert!(!dir.read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".append-")), "không còn thư mục tạm");
    assert_eq!(jobs.current(), None);
}

/// The queue runs two jobs in a row: the second job is rejected while the first is still running; every event (event, stderr, exit) carries
/// the `job_id` of the job that produced it, and each job's result belongs to the right file.
#[tokio::test]
#[ignore]
async fn two_jobs_in_a_row_tag_every_event_with_their_job_id() {
    let _stub = start_stub(QUEUE_PORT, &[]);
    let dir = fresh_dir("twinlex-rs-queue");
    let (a, b) = (dir.join("a.pdf"), dir.join("b.pdf"));
    std::fs::copy(sample(), &a).unwrap();
    std::fs::copy(sample(), &b).unwrap();
    let opts = || TranslateOptions { pages: Some("1".into()), out: None, ..stub_options(&dir, &dir.join("khong-dung"), QUEUE_PORT) };
    let (jobs, sink) = (JobState::default(), Collect::default());
    start(&jobs, &sink, "job-a", &a, opts()).await.unwrap();
    let err = start(&jobs, &sink, "job-b", &b, opts()).await.unwrap_err();
    assert!(err.contains("Đang có một lần dịch chạy"), "{err}");
    assert_eq!(sink.wait_exit("job-a").await["code"], 0, "{:?}", stderr_of(&sink, "job-a"));
    start(&jobs, &sink, "job-b", &b, opts()).await.unwrap();
    assert_eq!(sink.wait_exit("job-b").await["code"], 0, "{:?}", stderr_of(&sink, "job-b"));

    let all = sink.all();
    assert!(all.iter().all(|(_, p)| p["job_id"] == "job-a" || p["job_id"] == "job-b"), "sự kiện thiếu job_id");
    for (id, pdf) in [("job-a", &a), ("job-b", &b)] {
        let mine = of_job(&sink, id);
        assert!(mine.iter().any(|(c, _)| *c == STDERR_CHANNEL), "{id} có log");
        assert!(mine.iter().filter(|(c, _)| *c == EVENT_CHANNEL).count() > 3, "{id} có sự kiện tiến độ");
        assert_eq!(mine.iter().filter(|(c, _)| *c == EXIT_CHANNEL).count(), 1);
        assert_eq!(mine.last().unwrap().0, EXIT_CHANNEL, "{id}: exit là sự kiện cuối");
        let result = done_result(&sink, id);
        assert_eq!(dunce::canonicalize(result["input"].as_str().unwrap()).unwrap(), dunce::canonicalize(pdf).unwrap());
        assert!(result["out_dir"].as_str().unwrap().ends_with(&format!("{}-vi", pdf.file_stem().unwrap().to_string_lossy())));
    }
    let last_a = all.iter().rposition(|(_, p)| p["job_id"] == "job-a").unwrap();
    let first_b = all.iter().position(|(_, p)| p["job_id"] == "job-b").unwrap();
    assert!(last_a < first_b, "job sau chỉ chạy khi job trước đã thoát hẳn");
}

/// Cancelling the file being translated: only that job stops (another job id cannot stop it), its `exit` reports `cancelled`, and the next job
/// in the queue runs right away to completion.
#[tokio::test]
#[ignore]
async fn cancelling_the_running_job_lets_the_next_job_run() {
    let _stub = start_stub(QUEUE_CANCEL_PORT, &["--delay", "1"]);
    let dir = fresh_dir("twinlex-rs-queue-cancel");
    let (a, b) = (dir.join("a.pdf"), dir.join("b.pdf"));
    std::fs::copy(sample(), &a).unwrap();
    std::fs::copy(sample(), &b).unwrap();
    let (jobs, sink) = (JobState::default(), Collect::default());
    let opts = |pages: &str| TranslateOptions { pages: Some(pages.into()), out: None, ..stub_options(&dir, &dir.join("khong-dung"), QUEUE_CANCEL_PORT) };
    start(&jobs, &sink, "dang-dich", &a, opts("1-2")).await.unwrap();
    sink.wait_for(|(c, p)| *c == EVENT_CHANNEL && p["job_id"] == "dang-dich" && p["event"]["type"] == "progress" && p["event"]["stage"] == "translate").await;
    assert!(!jobs.cancel("ke-tiep"));
    assert!(jobs.cancel("dang-dich"));
    let t0 = std::time::Instant::now();
    let exit = sink.wait_exit("dang-dich").await;
    assert_eq!((exit["code"].as_i64(), exit["cancelled"].as_bool()), (Some(130), Some(true)));
    assert!(t0.elapsed() < Duration::from_secs(15));
    assert_eq!(read_json(&dir.join("a-vi/result.json"))["status"], "cancelled");
    start(&jobs, &sink, "ke-tiep", &b, opts("1")).await.unwrap();
    let exit = sink.wait_exit("ke-tiep").await;
    assert_eq!((exit["code"].as_i64(), exit["cancelled"].as_bool()), (Some(0), Some(false)), "{:?}", stderr_of(&sink, "ke-tiep"));
    assert_eq!(read_json(&dir.join("b-vi/result.json"))["status"], "ok");
    assert!(of_job(&sink, "dang-dich").iter().all(|(c, p)| *c != EVENT_CHANNEL || p["event"]["type"] != "done"));
}

/// Real notes export through the core: one highlight on the original side by its stored shape, one highlight made on the translated side (mapped to the whole paragraph
/// via paragraphs.json), one highlight on a page outside the document skipped with a reason. The output file has the right number of annotations and notes.
/// Foreign paths are rejected before the core runs.
#[tokio::test]
#[ignore]
async fn export_notes_writes_annotations_and_refuses_strange_paths() {
    use crate::export_notes::{check_export, run_export};
    use crate::contracts::notes::Side;
    use crate::sidecar_files::check_out_dir;
    let root = fresh_dir("twinlex-rs-export");
    let pdf = root.join("bài báo.pdf");
    std::fs::copy(sample(), &pdf).unwrap();
    let out = root.join("bài báo-vi");
    std::fs::create_dir_all(&out).unwrap();
    let mono = out.join("bài báo.vi.mono.pdf");
    std::fs::copy(sample(), &mono).unwrap();
    std::fs::write(out.join("result.json"), serde_json::json!({"status": "ok", "input": pdf, "out_dir": out, "outputs": [mono]}).to_string()).unwrap();
    std::fs::write(out.join("paragraphs.json"), serde_json::json!({"version": 1, "source_pdf": "bài báo.pdf", "run_started_at": "t", "paragraphs": [
        {"id": "p1-01-aaaaaa", "page": 1, "kind": "body", "src_box": [0.1, 0.2, 0.9, 0.3], "dst_boxes": [[0.1, 0.2, 0.9, 0.32]], "src_text": "a", "dst_text": "b", "source_key": "k", "src_raw": "a", "dst_raw": "b"}
    ]}).to_string()).unwrap();
    std::fs::write(out.join("notes.json"), serde_json::json!({"version": 2, "highlights": [
        {"id": "h1", "paragraph_id": "p1-01-aaaaaa", "side": "src", "page": 1, "color": "yellow", "rects": [[0.1, 0.2, 0.5, 0.22]], "text": "x", "offset": 0, "note": "Ghi chú có dấu: đúng", "created_at": "t"},
        {"id": "h2", "paragraph_id": "p1-01-aaaaaa", "side": "dst", "page": 1, "color": "blue", "rects": [[0.1, 0.2, 0.3, 0.22]], "text": "y", "offset": 0, "created_at": "t"},
        {"id": "h3", "paragraph_id": "p9-01-bbbbbb", "side": "src", "page": 99, "color": "red", "rects": [[0.1, 0.1, 0.2, 0.2]], "text": "z", "offset": 0, "created_at": "t"}
    ]}).to_string()).unwrap();
    let dir = check_out_dir(&out.display().to_string(), [out.clone()]).unwrap();
    let core = locate(None).expect("lõi");
    for (side, file, name) in [(Side::Src, &pdf, "xuất gốc.pdf"), (Side::Dst, &mono, "xuất dịch.pdf")] {
        let target = root.join(name);
        let checked = check_export(&dir, &file.display().to_string(), side, &target.display().to_string()).unwrap();
        let report = run_export(&core, &checked).await.unwrap();
        assert_eq!(report.annotations, 2, "{side:?}: highlight cùng bên theo hình, bên kia quy thành cả đoạn");
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].id, "h3");
        assert!(report.skipped[0].reason.contains("ngoài tài liệu"), "{:?}", report.skipped);
        assert_eq!(PathBuf::from(&report.out_path), dunce::canonicalize(&target).unwrap());
        let written = lopdf::Document::load(&target).unwrap();
        let kind = |d: &lopdf::Dictionary| d.get(b"Subtype").and_then(lopdf::Object::as_name).unwrap_or_default().to_vec();
        let annotations = written.objects.values().filter_map(|object| object.as_dict().ok()).filter(|d| d.has_type(b"Annot"));
        let marks: Vec<_> = annotations.filter(|d| kind(d) != b"Link").collect();
        assert!(marks.len() == 2 && marks.iter().all(|d| kind(d) == b"Highlight"), "{side:?}: {marks:?}");
        let notes: Vec<_> = marks.iter().filter_map(|d| lopdf::decode_text_string(d.get(b"Contents").ok()?).ok()).collect();
        assert!(notes.iter().any(|note| note.contains("Ghi chú có dấu: đúng")), "{notes:?}");
    }
    // The original and the mono copy are left untouched.
    assert_eq!(std::fs::read(&pdf).unwrap(), std::fs::read(sample()).unwrap());
    assert_eq!(std::fs::read(&mono).unwrap(), std::fs::read(sample()).unwrap());
    // Foreign paths: unknown directory, a PDF not belonging to the translation, a save location that is not .pdf or overwrites the original.
    assert!(check_out_dir(&out.display().to_string(), Vec::<PathBuf>::new()).is_err());
    assert!(check_out_dir("/etc", [PathBuf::from("/etc")]).is_err());
    let target = root.join("ok.pdf").display().to_string();
    assert!(check_export(&dir, "/etc/hosts", Side::Src, &target).is_err());
    assert!(check_export(&dir, &sample().display().to_string(), Side::Src, &target).is_err());
    assert!(check_export(&dir, &pdf.display().to_string(), Side::Src, "/tmp/ra.txt").is_err());
    assert!(check_export(&dir, &pdf.display().to_string(), Side::Src, &pdf.display().to_string()).is_err());
    assert!(check_export(&dir, &mono.display().to_string(), Side::Dst, &mono.display().to_string()).is_err());
    assert!(!root.join("ok.pdf").exists());
}
