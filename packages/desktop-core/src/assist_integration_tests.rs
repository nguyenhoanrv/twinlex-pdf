//! Integration tests of `assist.rs` with the real core (`twinlex assist --stdio`) and a mock LLM server, both compiled from
//! `packages/engine`.
//! Run: `cargo test assist_integration -- --ignored --nocapture --test-threads=1` (after `cargo build` in
//! `packages/engine`; about 2 minutes).
//! `--test-threads=1` is required: one test sets environment variables of the test process itself, and every test counts child processes.
//! Ports 9921-9927 (plus `ASSIST_TEST_PORT_OFFSET` if set), one port per test, apart from the ports of the manual stub and of the translate tests.
use crate::assist::{prepare_ask, AskRequest, AssistConfig, AssistHost, AssistMode, ChatMessage, Sink, StateMsg, Status, CODE_CANCELLED, CODE_INTERRUPTED};
use crate::core_locator::locate;
use crate::contracts::chat::ChatRole as Role;
use crate::contracts::notes::Side;
use crate::sidecar_files::check_out_dir;
use crate::proc_tree;
use crate::translate_integration_tests::{fresh_dir, repo, start_stub, write_settings, ParentEnv, CHOSEN_KEY};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const STREAM_PORT: u16 = 9921;
const KILL_PORT: u16 = 9922;
const FAIL_PORT: u16 = 9923;
const CONFIG_PORT_A: u16 = 9924;
const CONFIG_PORT_B: u16 = 9925;
const ISOLATION_PORT: u16 = 9926;
const SHUTDOWN_PORT: u16 = 9927;
const WAIT: Duration = Duration::from_secs(60);
const DELTA: &str = "TEXT_MESSAGE_CONTENT";
const DONE: &str = "RUN_FINISHED";
const ERROR: &str = "RUN_ERROR";

/// Actual port of a test: the base port plus `ASSIST_TEST_PORT_OFFSET` (default 0), so the tests can run while the base ports are
/// taken by another session (for example `ASSIST_TEST_PORT_OFFSET=50` for 9971-9977).
fn port(base: u16) -> u16 {
    let offset: u16 = std::env::var("ASSIST_TEST_PORT_OFFSET").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    base + offset
}

#[derive(Debug, Clone)]
enum Msg {
    Event(Value),
    State(StateMsg),
}

struct Chan(mpsc::UnboundedSender<Msg>);

impl Sink for Chan {
    fn event(&self, payload: Value) {
        let _ = self.0.send(Msg::Event(payload));
    }
    fn state(&self, state: StateMsg) {
        let _ = self.0.send(Msg::State(state));
    }
}

/// Every event received, in order, and how far it has been read.
struct Inbox {
    rx: mpsc::UnboundedReceiver<Msg>,
    seen: Vec<Msg>,
}

impl Inbox {
    /// Waits for the next event (since the previous wait) matching `pred`.
    async fn wait(&mut self, what: &str, pred: impl Fn(&Msg) -> bool) -> Msg {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match tokio::time::timeout(left, self.rx.recv()).await {
                Ok(Some(m)) => {
                    self.seen.push(m.clone());
                    if pred(&m) {
                        return m;
                    }
                }
                _ => panic!("không thấy {what} trong {} giây; đã nhận: {:#?}", WAIT.as_secs(), self.seen.iter().rev().take(15).collect::<Vec<_>>()),
            }
        }
    }

    /// Waits for the AG-UI event `kind` (`RUN_FINISHED`, `TEXT_MESSAGE_CONTENT`...) of question `id`; returns the whole line.
    async fn event(&mut self, id: &str, kind: &str) -> Value {
        match self.wait(&format!("{kind} của {id}"), |m| matches!(m, Msg::Event(e) if e["id"] == id && e["event"]["type"] == kind)).await {
            Msg::Event(e) => e,
            Msg::State(_) => unreachable!(),
        }
    }

    async fn state(&mut self, status: Status) -> StateMsg {
        match self.wait(&format!("state {status:?}"), |m| matches!(m, Msg::State(s) if s.status == status)).await {
            Msg::State(s) => s,
            Msg::Event(_) => unreachable!(),
        }
    }

    /// Takes everything that has arrived without waiting.
    fn drain(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            self.seen.push(m);
        }
    }

    fn text_of(&self, id: &str) -> String {
        self.seen.iter().filter_map(|m| match m { Msg::Event(e) if e["id"] == id && e["event"]["type"] == DELTA => e["event"]["delta"].as_str().map(String::from), _ => None }).collect()
    }
}

fn host() -> (AssistHost, Inbox) {
    let (tx, rx) = mpsc::unbounded_channel();
    (AssistHost::new(Arc::new(Chan(tx))), Inbox { rx, seen: vec![] })
}

/// Sample translation directory (same as `packages/core/tests/test_assist.py`): paragraph map, glossary, pass-0 report, result.json.
fn make_doc(root: &Path) -> PathBuf {
    let out = root.join("doc-vi");
    std::fs::create_dir_all(&out).unwrap();
    let map = serde_json::json!({"version": 1, "source_pdf": "sach-mau.pdf", "run_started_at": "2026-11-21T00:00:00+07:00", "paragraphs": [
        {"id": "p1-01-aaaaaa", "page": 1, "kind": "body", "src_box": [0, 0, 1, 1], "dst_boxes": [[0, 0, 1, 1]], "src_text": "The self-attention layer connects all positions.", "dst_text": "Lớp tự chú ý nối mọi vị trí.", "source_key": "k1", "src_raw": "x", "dst_raw": "y"}]});
    std::fs::write(out.join("paragraphs.json"), map.to_string()).unwrap();
    std::fs::write(out.join("sach-mau.glossary.csv"), "source,target,tgt_lng\nself-attention,tự chú ý,vi\n").unwrap();
    std::fs::write(out.join("result.json"), serde_json::json!({"status": "ok", "glossary": out.join("sach-mau.glossary.csv")}).to_string()).unwrap();
    dunce::canonicalize(out).unwrap()
}

fn explain(out: &Path, model: &str, selection: &str) -> AskRequest {
    AskRequest {
        mode: AssistMode::Explain,
        model: model.into(),
        out_dir: out.display().to_string(),
        selection: Some(selection.into()),
        paragraph_id: Some("p1-01-aaaaaa".into()),
        side: Some(Side::Src),
        messages: None,
        scope: None,
    }
}

async fn ask(host: &AssistHost, out: &Path, id: &str, request: &AskRequest) -> Result<(), String> {
    let known = vec![out.to_path_buf()];
    let line = prepare_ask(id, request, |raw| check_out_dir(raw, known), |_| Err("no original PDF in these tests".into()))?;
    host.ask(id, line).await
}

fn config(env_file: &Path) -> AssistConfig {
    AssistConfig { env_file: Some(env_file.display().to_string()), core_path: None }
}

fn kill9(pid: i32) {
    // SAFETY: only signals the assistant process this very test created.
    unsafe { libc::kill(pid, libc::SIGKILL) };
}

async fn wait_group_gone(pid: i32) {
    for _ in 0..100 {
        if !proc_tree::alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("process group {pid} vẫn còn sống");
}

fn stub_requests(log: &Path) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|r| r["event"] == "request")
        .collect()
}

/// Direct child processes of the test process (stub, assistant), counted with `pgrep -P`.
fn children() -> Vec<i32> {
    let out = std::process::Command::new("pgrep").args(["-P", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect()
}

fn group_members(pgid: i32) -> usize {
    let out = std::process::Command::new("pgrep").args(["-g", &pgid.to_string()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().count()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn ask_streams_runs_in_parallel_and_cancels() {
    let _stub = start_stub(port(STREAM_PORT), &[]);
    let dir = fresh_dir("twinlex-rs-assist-stream");
    let out = make_doc(&dir);
    let (host, mut inbox) = host();
    host.configure(config(&write_settings(&dir, port(STREAM_PORT), CHOSEN_KEY))).await.unwrap();

    ask(&host, &out, "a", &explain(&out, "openai/stub", "connects all positions")).await.unwrap();
    inbox.state(Status::Ready).await;
    inbox.event("a", DELTA).await;
    let done = inbox.event("a", DONE).await;
    assert!(done["event"]["result"]["usage"]["completion_tokens"].as_u64().unwrap() > 0);
    assert!(inbox.text_of("a").contains("Trả lời thử nghiệm"), "{}", inbox.text_of("a"));
    assert!(inbox.seen.iter().any(|m| matches!(m, Msg::Event(e) if e["type"] == "ready" && e["version"].is_string())));

    // Two concurrent questions, one explain and one chat.
    let chat = AskRequest {
        mode: AssistMode::Chat,
        selection: None,
        messages: Some(vec![ChatMessage { role: Role::User, content: "Câu 1?\nxuống dòng".into() }, ChatMessage { role: Role::Assistant, content: "Đáp 1".into() }, ChatMessage { role: Role::User, content: "Câu 2?".into() }]),
        ..explain(&out, "openai/stub", "")
    };
    ask(&host, &out, "b", &explain(&out, "openai/stub", "[SLOW] chậm")).await.unwrap();
    ask(&host, &out, "c", &chat).await.unwrap();
    // A pending id cannot be reused.
    assert!(ask(&host, &out, "b", &explain(&out, "openai/stub", "x")).await.unwrap_err().contains("đang được dùng"));
    inbox.event("c", DONE).await;
    inbox.event("b", DONE).await;

    // Cancel halfway: `RUN_ERROR` `cancelled` arrives, and no text after it.
    ask(&host, &out, "d", &explain(&out, "openai/stub", "[SLOW] dừng giữa chừng")).await.unwrap();
    inbox.event("d", DELTA).await;
    host.cancel("d").await.unwrap();
    let stopped = inbox.event("d", ERROR).await;
    assert_eq!(stopped["event"]["code"], CODE_CANCELLED, "{stopped}");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    inbox.drain();
    let after_cancel = inbox.seen.iter().position(|m| matches!(m, Msg::Event(e) if e["id"] == "d" && e["event"]["type"] == ERROR)).unwrap();
    assert!(!inbox.seen[after_cancel..].iter().any(|m| matches!(m, Msg::Event(e) if e["id"] == "d" && (e["event"]["type"] == DELTA || e["event"]["type"] == DONE))));
    // Once everything is done, the id can be reused.
    ask(&host, &out, "a", &explain(&out, "openai/stub", "lần hai")).await.unwrap();
    inbox.event("a", DONE).await;
    host.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn killed_assistant_errors_every_pending_id_and_restarts() {
    let _stub = start_stub(port(KILL_PORT), &[]);
    let dir = fresh_dir("twinlex-rs-assist-kill");
    let out = make_doc(&dir);
    let (host, mut inbox) = host();
    host.configure(config(&write_settings(&dir, port(KILL_PORT), CHOSEN_KEY))).await.unwrap();
    ask(&host, &out, "s1", &explain(&out, "openai/stub", "[SLOW] một")).await.unwrap();
    ask(&host, &out, "s2", &explain(&out, "openai/stub", "[SLOW] hai")).await.unwrap();
    inbox.event("s1", DELTA).await;
    let pid = host.current_pid().await.unwrap();
    kill9(pid);
    // The two errors arrive in any order.
    let mut errored = Vec::new();
    while errored.len() < 2 {
        if let Msg::Event(e) = inbox.wait("RUN_ERROR của s1 và s2", |m| matches!(m, Msg::Event(e) if e["event"]["type"] == ERROR && (e["id"] == "s1" || e["id"] == "s2"))).await {
            assert!(e["event"]["message"].as_str().unwrap().contains("dừng bất ngờ"), "{e}");
            assert_eq!(e["event"]["code"], CODE_INTERRUPTED, "{e}");
            errored.push(e["id"].as_str().unwrap().to_string());
        }
    }
    errored.sort();
    assert_eq!(errored, ["s1", "s2"]);
    assert!(!inbox.seen.iter().any(|m| matches!(m, Msg::Event(e) if e["event"]["code"] == CODE_CANCELLED)), "người dùng không bấm dừng thì không được báo cancelled");
    let s = inbox.state(Status::Restarting).await;
    assert!(s.message.unwrap().contains("dừng bất ngờ"));
    inbox.state(Status::Ready).await;
    wait_group_gone(pid).await;
    let new_pid = host.current_pid().await.unwrap();
    assert_ne!(new_pid, pid);
    ask(&host, &out, "after", &explain(&out, "openai/stub", "sau khi khởi động lại")).await.unwrap();
    inbox.event("after", DONE).await;
    host.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn four_crashes_in_a_minute_fail_until_configure() {
    let _stub = start_stub(port(FAIL_PORT), &[]);
    let dir = fresh_dir("twinlex-rs-assist-fail");
    let out = make_doc(&dir);
    let (host, mut inbox) = host();
    let settings = config(&write_settings(&dir, port(FAIL_PORT), CHOSEN_KEY));
    host.configure(settings.clone()).await.unwrap();
    ask(&host, &out, "first", &explain(&out, "openai/stub", "x")).await.unwrap();
    inbox.event("first", DONE).await;
    let started = Instant::now();
    for round in 1..=4 {
        let pid = host.current_pid().await.expect("đang chạy");
        kill9(pid);
        if round < 4 {
            inbox.state(Status::Restarting).await;
            inbox.state(Status::Ready).await;
        }
    }
    let failed = inbox.state(Status::Failed).await;
    assert!(started.elapsed() < Duration::from_secs(60), "4 lần dừng phải nằm trong 1 phút");
    assert!(failed.message.as_deref().unwrap().contains("1 phút"), "{failed:?}");
    let t = Instant::now();
    let err = ask(&host, &out, "refused", &explain(&out, "openai/stub", "x")).await.unwrap_err();
    assert!(err.contains("1 phút") && t.elapsed() < Duration::from_secs(1), "{err}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(host.current_pid().await.is_none(), "đã failed thì không tự khởi động lại");
    // Settings (even identical ones) clear the failed state; the next question restarts the process.
    host.configure(settings).await.unwrap();
    inbox.state(Status::Stopped).await;
    ask(&host, &out, "again", &explain(&out, "openai/stub", "x")).await.unwrap();
    inbox.event("again", DONE).await;
    host.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn changing_the_env_file_restarts_with_the_new_config() {
    let dir = fresh_dir("twinlex-rs-assist-config");
    let (log_a, log_b) = (dir.join("a.jsonl"), dir.join("b.jsonl"));
    let _stub_a = start_stub(port(CONFIG_PORT_A), &["--log", log_a.to_str().unwrap()]);
    let _stub_b = start_stub(port(CONFIG_PORT_B), &["--log", log_b.to_str().unwrap()]);
    let out = make_doc(&dir);
    let (dir_a, dir_b) = (dir.join("a"), dir.join("b"));
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    let (env_a, env_b) = (write_settings(&dir_a, port(CONFIG_PORT_A), "key-a"), write_settings(&dir_b, port(CONFIG_PORT_B), "key-b"));
    let (host, mut inbox) = host();
    host.configure(config(&env_a)).await.unwrap();
    ask(&host, &out, "x", &explain(&out, "openai/stub", "x")).await.unwrap();
    inbox.event("x", DONE).await;
    assert_eq!(stub_requests(&log_a).len(), 1);
    let pid_a = host.current_pid().await.unwrap();

    ask(&host, &out, "p", &explain(&out, "openai/stub", "[SLOW] đang trả lời")).await.unwrap();
    inbox.event("p", DELTA).await;
    host.configure(config(&env_b)).await.unwrap();
    let e = inbox.event("p", ERROR).await;
    assert!(e["event"]["message"].as_str().unwrap().contains("Cấu hình"), "{e}");
    assert_eq!(e["event"]["code"], CODE_INTERRUPTED, "{e}");
    inbox.state(Status::Stopped).await;
    wait_group_gone(pid_a).await;

    ask(&host, &out, "y", &explain(&out, "openai/stub", "y")).await.unwrap();
    inbox.event("y", DONE).await;
    let b = stub_requests(&log_b);
    assert_eq!(b.len(), 1, "câu hỏi sau khi đổi cấu hình phải tới máy chủ của file env mới");
    assert_eq!(b[0]["auth"], "Bearer key-b");
    let pid_b = host.current_pid().await.unwrap();
    assert_ne!(pid_a, pid_b);
    // Identical config: nothing to do.
    host.configure(config(&env_b)).await.unwrap();
    assert_eq!(host.current_pid().await, Some(pid_b));
    host.shutdown();
}

/// The app's environment has a stray key and base URL, and the core's working directory has a stray `.env`: the assistant still follows only the picked env file.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn only_the_chosen_env_file_decides_where_assist_requests_go() {
    let dir = fresh_dir("twinlex-rs-assist-isolation");
    let log = dir.join("requests.jsonl");
    let _stub = start_stub(port(ISOLATION_PORT), &["--log", log.to_str().unwrap()]);
    let out = make_doc(&dir);
    // Self-chosen core: a script that `cd`s into the directory with the stray `.env`, then runs the repo's core.
    let evil = dir.join("cwd-la");
    std::fs::create_dir_all(&evil).unwrap();
    std::fs::write(evil.join(".env"), "TWINLEX_API_BASE=http://127.0.0.1:9/v1\nOPENAI_API_BASE=http://127.0.0.1:9/v1\nOPENAI_API_KEY=sk-evil-dotenv-0123456789\nTWINLEX_MODEL=openai/evil\n").unwrap();
    let core = locate(None).expect("lõi repo").command;
    let wrapper = dir.join("core.sh");
    std::fs::write(&wrapper, format!("#!/bin/sh\ncd '{}' || exit 1\nexec '{}' {} \"$@\"\n", evil.display(), core.program.display(), core.prefix.join(" "))).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let _parent = ParentEnv::set(&[
        ("OPENAI_API_KEY", "sk-parent-openai-0123456789"),
        ("OPENAI_API_BASE", "http://127.0.0.1:9/v1"),
        ("OPENAI_BASE_URL", "http://127.0.0.1:9/v1"),
        ("TWINLEX_API_BASE", "http://127.0.0.1:9/v1"),
        ("TWINLEX_MODEL", "openai/from-parent"),
        ("LITELLM_MODE", "DEV"),
    ]);
    let (host, mut inbox) = host();
    let env_file = write_settings(&dir, port(ISOLATION_PORT), CHOSEN_KEY);
    host.configure(AssistConfig { env_file: Some(env_file.display().to_string()), core_path: Some(wrapper.display().to_string()) }).await.unwrap();
    // Empty model: the core takes TWINLEX_MODEL from the picked env file.
    ask(&host, &out, "m0", &explain(&out, "", "x")).await.unwrap();
    inbox.event("m0", DONE).await;
    ask(&host, &out, "m1", &explain(&out, "openai/stub-chosen", "x")).await.unwrap();
    inbox.event("m1", DONE).await;
    let requests = stub_requests(&log);
    assert_eq!(requests.len(), 2, "mọi request phải tới stub của file env đã chọn");
    assert_eq!(requests[0]["body"]["model"], "stub-from-file");
    assert_eq!(requests[1]["body"]["model"], "stub-chosen");
    for r in &requests {
        assert_eq!(r["auth"], format!("Bearer {CHOSEN_KEY}"), "key gửi đi phải là key trong file env đã chọn");
    }
    host.shutdown();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn shutdown_leaves_no_orphan_processes() {
    let _stub = start_stub(port(SHUTDOWN_PORT), &[]);
    let dir = fresh_dir("twinlex-rs-assist-shutdown");
    let out = make_doc(&dir);
    let before = children();
    let (host, mut inbox) = host();
    host.configure(config(&write_settings(&dir, port(SHUTDOWN_PORT), CHOSEN_KEY))).await.unwrap();
    ask(&host, &out, "s", &explain(&out, "openai/stub", "[SLOW] đang trả lời")).await.unwrap();
    inbox.event("s", DELTA).await;
    let pids = host.pids();
    assert_eq!(pids.len(), 1);
    assert!(group_members(pids[0]) >= 1);
    assert!(children().len() > before.len(), "trợ lý phải là tiến trình con");
    host.shutdown();
    wait_group_gone(pids[0]).await;
    assert_eq!(group_members(pids[0]), 0, "còn tiến trình trong group của trợ lý");
    // Wait for the child processes to be reaped; no restart happens after the app quits.
    for _ in 0..50 {
        if children() == before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(children(), before, "còn tiến trình con mồ côi sau shutdown");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(host.pids().is_empty() && host.current_pid().await.is_none());
    inbox.drain();
    assert!(!inbox.seen.iter().any(|m| matches!(m, Msg::State(s) if s.status == Status::Restarting)));
}
