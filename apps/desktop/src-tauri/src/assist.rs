//! Keeps the `twinlex assist --stdio` assistant process alive and relays questions and answers between the UI and the core.
//!
//! Contract with the UI: `apps/desktop/src/translate/assist.ts`. Contract with the core (JSONL over stdin/stdout): the schemas
//! `packages/contracts/schema/assist-request.schema.json` and `assist-event.schema.json`, read in
//! `packages/core/src/twinlex/assist.py`. Stdout lines (`ready`, session errors, AG-UI events in the `{id, event}` envelope) are
//! forwarded to the UI verbatim; a question ends only at its `RUN_FINISHED` or `RUN_ERROR`.
//! The webview never sends a raw string to stdin: `assist_ask` takes a typed `AskRequest`, checks every limit, checks that `out_dir` is a known translation directory (`sidecar_files::known_out_dir`), then Rust serializes it itself into
//! exactly one JSON line. A whole-book question (`scope: "book"`) also carries the book's original PDF, which Rust fills in itself
//! (`recents::source_pdf_for`: the PDF this directory was opened from, checked to be its `<name>-vi/` origin); the webview has no path field.
//!
//! Process lifecycle:
//!   - spawned the first time it is needed, through `core_locator`, with the cleaned environment and `--env-file` as for translation
//!     (`translate::prepare_core_child`), its own process group, killed when the handle is dropped;
//!   - waits for the `ready` event (at most `READY_TIMEOUT`) in a separate task, WITHOUT holding the shared lock: questions arriving in
//!     the meantime wait for the same startup (`Starting`), while `assist_cancel` and `assist_configure` answer right away. After that every
//!     JSON stdout line becomes an `assist://event` event;
//!   - unexpected exit: every pending id gets `RUN_ERROR` with code `interrupted`, `assist://state` reports `restarting`, then it restarts after
//!     0.5 / 1 / 2 seconds; the 4th stop within 1 minute reports `failed` and questions are refused until `assist_configure` or
//!     until 1 minute has passed;
//!   - `assist_configure` changing the env file or the core stops the current process; the next question runs it again with the new config;
//!   - app quit (`shutdown`): kills the whole process group. The core also exits by itself when stdin closes.

use crate::contracts::assist_request::AskRequestScope as Scope;
use crate::contracts::chat::ChatRole as Role;
use crate::contracts::notes::Side;
use crate::core_locator::{self, CoreInfo};
use crate::sidecar_files::{self, KnownDirs};
use crate::proc_tree;
use crate::recents;
use crate::translate::{self, normalize_model, NO_ENV_FILE};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{oneshot, watch, Mutex};

pub const EVENT_CHANNEL: &str = "assist://event";
pub const STATE_CHANNEL: &str = "assist://state";

const MAX_ID_CHARS: usize = 100;
const MAX_SELECTION_CHARS: usize = 20_000;
const MAX_MESSAGES: usize = 200;
const MAX_MESSAGE_CHARS: usize = 20_000;
const MAX_PARAGRAPH_ID_CHARS: usize = 200;
/// The core reads lines of at most 4 MiB (`assist.MAX_LINE`); a longer line makes the core report an error with no id, so it is blocked here.
const MAX_LINE_BYTES: usize = 4 * 1024 * 1024 - 1024;
/// Number of questions running at once, matching the core's `assist.MAX_CONCURRENT`.
pub const MAX_PENDING: usize = 8;
/// The core starts in about a second; the first `uv run` may have to sync the environment.
const READY_TIMEOUT: Duration = Duration::from_secs(60);
const CRASH_WINDOW: Duration = Duration::from_secs(60);
const RESTART_DELAYS: [Duration; 3] = [Duration::from_millis(500), Duration::from_secs(1), Duration::from_secs(2)];
const STDERR_TAIL_LINES: usize = 20;
const STOP_GRACE: Duration = Duration::from_secs(2);
const INTERRUPTED: &str = "Trợ lý dừng bất ngờ giữa lúc trả lời. Câu hỏi này chưa được trả lời; hãy hỏi lại.";
const CONFIG_CHANGED: &str = "Cấu hình trợ lý vừa đổi nên câu hỏi này đã dừng. Hãy hỏi lại.";
/// Same text as the core's `RUN_ERROR` for a question stopped after `cancel`.
const STOPPED: &str = "Đã dừng theo yêu cầu";

// ---------- Events of a question (AG-UI in the `{id, event}` envelope, see assist-event.schema.json) ----------

/// `RUN_ERROR` code: the user pressed Stop; the UI keeps what has arrived.
pub const CODE_CANCELLED: &str = "cancelled";
/// `RUN_ERROR` code: the process stopped or was restarted under the question; the UI keeps nothing.
pub const CODE_INTERRUPTED: &str = "interrupted";
const RUN_FINISHED: &str = "RUN_FINISHED";
const RUN_ERROR: &str = "RUN_ERROR";

/// The one builder of the events Rust writes itself: a `RUN_ERROR` of question `id`, in the same envelope as the core's lines.
pub fn run_error_line(id: &str, code: &str, message: &str) -> Value {
    json!({"id": id, "event": {"type": RUN_ERROR, "message": message, "code": code}})
}

/// The question id and AG-UI event of a line that ends a question (`RUN_FINISHED` or `RUN_ERROR`); `None` for every other line,
/// including `RUN_STARTED` and the text events.
fn final_event(line: &Value) -> Option<(&str, &Value)> {
    let id = line.get("id")?.as_str()?;
    let event = line.get("event")?;
    matches!(event.get("type")?.as_str()?, RUN_FINISHED | RUN_ERROR).then_some((id, event))
}

/// The final line forwarded to the UI. The core also reports `cancelled` when it gets SIGTERM itself (for example the whole group
/// stopped from outside): if the user did not press Stop, the question was interrupted, not stopped.
fn checked_final(line: Value, asked: bool) -> Value {
    let cancelled = final_event(&line)
        .filter(|(_, e)| e.get("type").and_then(Value::as_str) == Some(RUN_ERROR) && e.get("code").and_then(Value::as_str) == Some(CODE_CANCELLED))
        .map(|(id, _)| id.to_string());
    match cancelled {
        Some(id) if !asked => run_error_line(&id, CODE_INTERRUPTED, INTERRUPTED),
        _ => line,
    }
}

// ---------- Requests from the webview ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AssistMode {
    Explain,
    Chat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AskRequest {
    pub mode: AssistMode,
    /// Empty means the core uses `TWINLEX_MODEL` from the env file.
    pub model: String,
    pub out_dir: String,
    #[serde(default)]
    pub selection: Option<String>,
    #[serde(default)]
    pub paragraph_id: Option<String>,
    #[serde(default)]
    pub side: Option<Side>,
    #[serde(default)]
    pub messages: Option<Vec<ChatMessage>>,
    /// Absent or `passage`: the open passage; `book` (chat only): the whole book, its PDF filled in by Rust.
    #[serde(default)]
    pub scope: Option<Scope>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AssistConfig {
    #[serde(default)]
    pub env_file: Option<String>,
    #[serde(default)]
    pub core_path: Option<String>,
}

impl AssistConfig {
    fn normalized(self) -> Self {
        let keep = |s: Option<String>| s.filter(|v| !v.is_empty());
        AssistConfig { env_file: keep(self.env_file), core_path: keep(self.core_path) }
    }
}

/// The `ask` line sent to the core (snake_case keys, as `assist.py` reads them).
#[derive(Serialize)]
struct CoreAsk<'a> {
    id: &'a str,
    #[serde(rename = "type")]
    kind: &'static str,
    mode: AssistMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    out_dir: &'a str,
    selection: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    paragraph_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    side: Option<Side>,
    messages: &'a [ChatMessage],
    /// Only `book` is written; a passage question keeps the line it always had.
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<Scope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pdf: Option<&'a str>,
}

pub fn validate_id(id: &str) -> Result<(), String> {
    if id.trim().is_empty() {
        return Err("Câu hỏi thiếu mã (id).".into());
    }
    if id.chars().count() > MAX_ID_CHARS {
        return Err(format!("Mã câu hỏi dài quá {MAX_ID_CHARS} ký tự."));
    }
    Ok(())
}

fn too_long(text: &str, limit: usize) -> bool {
    text.chars().count() > limit
}

/// Checks the request, then builds exactly one JSON line (without the trailing `\n`). `resolve_out_dir` checks that the translation directory is known and
/// returns the canonicalized path; that path (not the webview's string) is what is sent to the core. For a whole-book question,
/// `resolve_pdf` returns the original PDF of that directory (never called otherwise).
pub fn prepare_ask(
    id: &str,
    req: &AskRequest,
    resolve_out_dir: impl FnOnce(&str) -> Result<PathBuf, String>,
    resolve_pdf: impl FnOnce(&Path) -> Result<PathBuf, String>,
) -> Result<String, String> {
    validate_id(id)?;
    let model = normalize_model(Some(&req.model))?;
    let selection = req.selection.as_deref().unwrap_or("");
    if too_long(selection, MAX_SELECTION_CHARS) {
        return Err(format!("Đoạn đang chọn dài quá {MAX_SELECTION_CHARS} ký tự; hãy chọn ngắn hơn."));
    }
    if let Some(pid) = req.paragraph_id.as_deref()
        && (pid.is_empty() || too_long(pid, MAX_PARAGRAPH_ID_CHARS)) {
            return Err("Mã đoạn không hợp lệ.".into());
        }
    let messages = req.messages.as_deref().unwrap_or(&[]);
    if messages.len() > MAX_MESSAGES {
        return Err(format!("Cuộc trò chuyện dài quá {MAX_MESSAGES} tin nhắn."));
    }
    if messages.iter().any(|m| too_long(&m.content, MAX_MESSAGE_CHARS)) {
        return Err(format!("Mỗi tin nhắn tối đa {MAX_MESSAGE_CHARS} ký tự."));
    }
    let book = req.scope == Some(Scope::Book);
    if book && req.mode != AssistMode::Chat {
        return Err("Hỏi cả sách chỉ dùng trong khung Hỏi AI.".into());
    }
    let out_dir = resolve_out_dir(&req.out_dir)?;
    let pdf = if book { Some(resolve_pdf(&out_dir)?) } else { None };
    let pdf = pdf.as_deref().map(|p| p.to_str().ok_or("Đường dẫn file PDF gốc không phải UTF-8.")).transpose()?;
    let out_dir = out_dir.to_str().ok_or("Đường dẫn thư mục bản dịch không phải UTF-8.")?;
    let line = serde_json::to_string(&CoreAsk {
        id,
        kind: "ask",
        mode: req.mode,
        model,
        out_dir,
        selection,
        paragraph_id: req.paragraph_id.as_deref(),
        side: req.side,
        messages,
        scope: book.then_some(Scope::Book),
        pdf,
    })
    .map_err(|e| e.to_string())?;
    finish_line(line)
}

pub fn cancel_line(id: &str) -> Result<String, String> {
    validate_id(id)?;
    finish_line(json!({"id": id, "type": "cancel"}).to_string())
}

/// serde_json escapes every control character in strings, so the line never contains `\n`; check again to be sure, and check the size.
fn finish_line(line: String) -> Result<String, String> {
    if line.contains(['\n', '\r']) {
        return Err("Lỗi nội bộ: request có xuống dòng.".into());
    }
    if line.len() > MAX_LINE_BYTES {
        return Err("Câu hỏi quá lớn (tổng cộng hơn 4 MB); hãy rút ngắn cuộc trò chuyện.".into());
    }
    Ok(line)
}

// ---------- State and event sink ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Starting,
    Ready,
    Restarting,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StateMsg {
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Event sink: the real app emits through Tauri, tests collect into a channel.
pub trait Sink: Send + Sync + 'static {
    fn event(&self, payload: Value);
    fn state(&self, state: StateMsg);
}

struct AppSink(AppHandle);

impl Sink for AppSink {
    fn event(&self, payload: Value) {
        let _ = self.0.emit(EVENT_CHANNEL, payload);
    }
    fn state(&self, state: StateMsg) {
        let _ = self.0.emit(STATE_CHANNEL, state);
    }
}

/// Unexpected stops within the last minute.
#[derive(Default)]
struct CrashWindow(VecDeque<Instant>);

impl CrashWindow {
    fn record(&mut self, now: Instant) -> usize {
        self.0.push_back(now);
        while self.0.front().is_some_and(|t| now.duration_since(*t) > CRASH_WINDOW) {
            self.0.pop_front();
        }
        self.0.len()
    }
    fn clear(&mut self) {
        self.0.clear();
    }
}

/// Delay before restart number `crashes`; `None` once there have been more than 3 within 1 minute.
fn restart_delay(crashes: usize) -> Option<Duration> {
    crashes.checked_sub(1).and_then(|i| RESTART_DELAYS.get(i).copied())
}

type SharedStdin = Arc<Mutex<ChildStdin>>;

struct Proc {
    generation: u64,
    pid: i32,
    stdin: SharedStdin,
    /// Set when the app itself stops the process: its leftover events are no longer forwarded to the UI.
    retired: Arc<AtomicBool>,
    /// Set by the exit-watching task before it calls `on_exit`: a process that exits right after `ready` but before being
    /// attached to `Inner` is not attached (nobody would be left to report errors or restart it).
    exited: Arc<AtomicBool>,
}

/// Result of one startup: `None` while still waiting for `ready`.
type StartResult = Option<Result<(), String>>;

/// A startup running outside the shared lock.
struct Starting {
    generation: u64,
    done: watch::Receiver<StartResult>,
    /// Dropping `Starting` (config change) makes the receiver on the startup task's side report an error: the task kills the process waiting for `ready`.
    _abort: oneshot::Sender<()>,
}

#[derive(Default)]
struct Inner {
    config: AssistConfig,
    /// The core found for this `core_path`, so a restart does not have to locate the core again.
    core: Option<(Option<String>, CoreInfo)>,
    proc: Option<Proc>,
    starting: Option<Starting>,
    pending: HashSet<String>,
    /// Questions waiting for the startup to finish (not yet sent to the core). Counted in the duplicate-id check and in `MAX_PENDING`.
    waiting: HashSet<String>,
    /// Ids in `waiting` the user has pressed stop on: `cancelled` already reported, they will not be sent.
    cancelled_waiting: HashSet<String>,
    /// Ids the user has pressed stop on (a subset of `pending`).
    cancel_requested: HashSet<String>,
    crashes: CrashWindow,
    failed: Option<(Instant, String)>,
    generation: u64,
}

struct Shared {
    sink: Arc<dyn Sink>,
    inner: Mutex<Inner>,
    /// Every assistant process group still alive (including one being stopped), for a synchronous `shutdown` when the app quits.
    pids: StdMutex<HashSet<i32>>,
    shut_down: AtomicBool,
}

#[derive(Clone)]
pub struct AssistHost(Arc<Shared>);

pub fn build_assist_command(core: &CoreInfo, env_file: Option<&str>) -> Command {
    let c = &core.command;
    let mut cmd = Command::new(&c.program);
    cmd.args(&c.prefix).args(["assist", "--stdio", "--env-file"]).arg(env_file.filter(|s| !s.is_empty()).unwrap_or(NO_ENV_FILE));
    // An installed core needs no particular working directory: use "/" rather than the app's or the user's directory. `--env-file` is always
    // passed, so a `.env` in the working directory is not loaded either.
    cmd.current_dir(c.cwd.clone().unwrap_or_else(|| PathBuf::from("/")));
    translate::prepare_core_child(&mut cmd);
    cmd.stdin(Stdio::piped());
    cmd
}

/// Drops a process at the app's request: leftover events do not reach the UI, stdin is closed, SIGTERM to the whole group, SIGKILL if still alive
/// after `STOP_GRACE`.
fn retire(proc: Proc) {
    proc.retired.store(true, Ordering::SeqCst);
    let pid = proc.pid;
    drop(proc);
    proc_tree::request_stop(pid, STOP_GRACE);
}

/// Waits for a startup to finish (without holding the shared lock).
async fn wait_started(mut done: watch::Receiver<StartResult>) -> Result<(), String> {
    match done.wait_for(Option::is_some).await {
        Ok(result) => Option::clone(&result).unwrap_or_else(|| Err("Trợ lý chưa chạy.".into())),
        Err(_) => Err("Trợ lý không khởi động được (lỗi nội bộ). Hãy thử lại.".into()),
    }
}

async fn write_line(stdin: &SharedStdin, line: &str) -> std::io::Result<()> {
    let mut w = stdin.lock().await;
    w.write_all(line.as_bytes()).await?;
    w.write_all(b"\n").await?;
    w.flush().await
}

/// The core's last few stderr lines, to report an error clearer than "stopped".
fn tail_text(tail: &StdMutex<VecDeque<String>>) -> String {
    let tail = tail.lock().unwrap();
    let last: Vec<&str> = tail.iter().rev().take(3).map(String::as_str).collect::<Vec<_>>().into_iter().rev().collect();
    if last.is_empty() {
        return String::new();
    }
    let text: String = last.join(" | ").chars().take(500).collect();
    format!(" Lỗi cuối của lõi: {text}")
}

async fn collect_stderr<R: AsyncRead + Unpin>(reader: R, tail: Arc<StdMutex<VecDeque<String>>>) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf).trim().to_string();
        if line.is_empty() {
            continue;
        }
        eprintln!("assist: {line}");
        let mut tail = tail.lock().unwrap();
        if tail.len() == STDERR_TAIL_LINES {
            tail.pop_front();
        }
        tail.push_back(line);
    }
}

impl AssistHost {
    pub fn new(sink: Arc<dyn Sink>) -> Self {
        AssistHost(Arc::new(Shared { sink, inner: Mutex::new(Inner::default()), pids: StdMutex::new(HashSet::new()), shut_down: AtomicBool::new(false) }))
    }

    /// The process under question `id` stopped (crash, restart, config change): `RUN_ERROR` with code `interrupted`.
    fn emit_interrupted(&self, id: &str, message: &str) {
        self.0.sink.event(run_error_line(id, CODE_INTERRUPTED, message));
    }

    fn set_state(&self, status: Status, message: Option<String>) {
        self.0.sink.state(StateMsg { status, message });
    }

    pub async fn configure(&self, config: AssistConfig) -> Result<(), String> {
        let config = config.normalized();
        translate::validate_env_file(config.env_file.as_deref())?;
        let mut inner = self.0.inner.lock().await;
        if inner.config == config {
            // Same config: leave the process alone, only clear the `failed` state so the user can try again.
            if inner.failed.take().is_some() {
                inner.crashes.clear();
                self.set_state(Status::Stopped, None);
            }
            return Ok(());
        }
        if inner.config.core_path != config.core_path {
            inner.core = None;
        }
        inner.config = config;
        inner.failed = None;
        inner.crashes.clear();
        self.stop_locked(&mut inner, CONFIG_CHANGED);
        Ok(())
    }

    /// Stops the running assistant (if any) without changing its config: its env file changed on disk and the core loads it only at
    /// startup, so the next question starts a fresh process that reads the new keys.
    pub async fn reload_keys(&self) {
        let mut inner = self.0.inner.lock().await;
        inner.failed = None;
        inner.crashes.clear();
        self.stop_locked(&mut inner, CONFIG_CHANGED);
    }

    /// Stops the current process (if any) at the app's request: closes stdin, SIGTERM to the whole group, SIGKILL if still alive after 2 seconds. A startup
    /// still waiting for `ready` (if any) is cancelled: the questions waiting on it get a `CONFIG_CHANGED` error from `ask`.
    fn stop_locked(&self, inner: &mut Inner, reason: &str) {
        let aborted_start = inner.starting.take().is_some();
        let Some(proc) = inner.proc.take() else {
            if aborted_start {
                self.set_state(Status::Stopped, None);
            }
            return;
        };
        retire(proc);
        inner.cancel_requested.clear();
        for id in inner.pending.drain().collect::<Vec<_>>() {
            self.emit_interrupted(&id, reason);
        }
        self.set_state(Status::Stopped, None);
    }

    /// Sends an `ask` line built by `prepare_ask`. Returns an error right away for a duplicate id, too many concurrent questions, or an assistant in
    /// `failed`; if the assistant is not running yet, waits (without holding the lock) for the startup and returns an error if it fails to start.
    pub async fn ask(&self, id: &str, line: String) -> Result<(), String> {
        // `true` while the id sits in `waiting` (the lock was released to wait for the startup).
        let mut reserved = false;
        let stdin = loop {
            let mut inner = self.0.inner.lock().await;
            if reserved {
                inner.waiting.remove(id);
                if inner.cancelled_waiting.remove(id) {
                    return Ok(()); // `cancelled` was already reported when the user pressed stop
                }
            }
            if self.0.shut_down.load(Ordering::SeqCst) {
                return Err("App đang thoát.".into());
            }
            if inner.pending.contains(id) || inner.waiting.contains(id) {
                return Err(format!("Mã câu hỏi {id} đang được dùng."));
            }
            if inner.pending.len() + inner.waiting.len() >= MAX_PENDING {
                return Err(format!("Đang có {MAX_PENDING} câu hỏi chạy cùng lúc; hãy chờ một câu xong."));
            }
            if let Some((at, message)) = &inner.failed {
                if at.elapsed() < CRASH_WINDOW {
                    return Err(message.clone());
                }
                inner.failed = None;
                inner.crashes.clear();
            }
            if let Some(proc) = &inner.proc {
                let stdin = proc.stdin.clone();
                // Insert before writing: the id's final event is only handled after this lock is released.
                inner.pending.insert(id.to_string());
                break stdin;
            }
            let done = match &inner.starting {
                Some(s) => s.done.clone(),
                None => self.begin_start(&mut inner),
            };
            inner.waiting.insert(id.to_string());
            reserved = true;
            drop(inner);
            if let Err(message) = wait_started(done).await {
                let mut inner = self.0.inner.lock().await;
                inner.waiting.remove(id);
                return if inner.cancelled_waiting.remove(id) { Ok(()) } else { Err(message) };
            }
            // Ready: the loop retakes the lock and sends (or restarts if the process just died, bounded by
            // `crashes`/`failed`).
        };
        // Write outside the shared lock: if the pipe is full, the stdout reader can still take the lock to handle events, so they never deadlock.
        if let Err(e) = write_line(&stdin, &line).await {
            let mut inner = self.0.inner.lock().await;
            inner.pending.remove(id);
            inner.cancel_requested.remove(id);
            return Err(format!("Không gửi được câu hỏi cho trợ lý ({e}). Hãy thử lại."));
        }
        Ok(())
    }

    pub async fn cancel(&self, id: &str) -> Result<(), String> {
        let line = cancel_line(id)?;
        let stdin = {
            let mut inner = self.0.inner.lock().await;
            if inner.waiting.contains(id) {
                // Not yet sent to the core: report `RUN_ERROR` `cancelled` right away, `ask` will not send this question.
                if inner.cancelled_waiting.insert(id.to_string()) {
                    self.0.sink.event(run_error_line(id, CODE_CANCELLED, STOPPED));
                }
                return Ok(());
            }
            if !inner.pending.contains(id) {
                return Ok(());
            }
            let Some(stdin) = inner.proc.as_ref().map(|p| p.stdin.clone()) else {
                return Ok(());
            };
            inner.cancel_requested.insert(id.to_string());
            stdin
        };
        write_line(&stdin, &line).await.map_err(|e| format!("Không gửi được lệnh dừng cho trợ lý ({e})."))
    }

    /// Starts a startup in a separate task (called while holding the lock, with no process and no startup
    /// in progress). Returns the result receiver so the caller can wait after releasing the lock.
    fn begin_start(&self, inner: &mut Inner) -> watch::Receiver<StartResult> {
        inner.generation += 1;
        let generation = inner.generation;
        let (done_tx, done_rx) = watch::channel(None);
        let (abort_tx, abort_rx) = oneshot::channel();
        inner.starting = Some(Starting { generation, done: done_rx.clone(), _abort: abort_tx });
        let config = inner.config.clone();
        let cached = inner.core.clone();
        self.set_state(Status::Starting, None);
        let host = self.clone();
        tokio::spawn(async move {
            let outcome = host.try_spawn(generation, config, cached, abort_rx).await;
            let result = host.finish_start(generation, outcome).await;
            let _ = done_tx.send(Some(result));
        });
        done_rx
    }

    /// Attaches the startup result to `Inner`, if this startup has not been cancelled.
    async fn finish_start(&self, generation: u64, outcome: Result<(Proc, (Option<String>, CoreInfo)), String>) -> Result<(), String> {
        let mut inner = self.0.inner.lock().await;
        if !inner.starting.as_ref().is_some_and(|s| s.generation == generation) {
            // Cancelled because the config changed, but `ready` arrived before the cancel signal: the process is not used.
            if let Ok((proc, _)) = outcome {
                retire(proc);
            }
            return Err(CONFIG_CHANGED.into());
        }
        inner.starting = None;
        if self.0.shut_down.load(Ordering::SeqCst) {
            if let Ok((proc, _)) = outcome {
                retire(proc);
            }
            return Err("App đang thoát.".into());
        }
        let outcome = outcome.and_then(|(proc, core)| {
            if proc.exited.load(Ordering::SeqCst) {
                Err("Trợ lý thoát ngay sau khi vừa sẵn sàng.".to_string())
            } else {
                Ok((proc, core))
            }
        });
        match outcome {
            Ok((proc, core)) => {
                inner.core = Some(core);
                inner.proc = Some(proc);
                self.set_state(Status::Ready, None);
                Ok(())
            }
            Err(message) => {
                // The core may have been moved or updated: locate it again next time.
                inner.core = None;
                let now = Instant::now();
                if restart_delay(inner.crashes.record(now)).is_none() {
                    inner.failed = Some((now, message.clone()));
                }
                self.set_state(Status::Failed, Some(message.clone()));
                Err(message)
            }
        }
    }

    /// Runs outside the shared lock. `abort` reports an error when `Starting` is dropped (config change): kill the process, then return an error.
    async fn try_spawn(
        &self,
        generation: u64,
        config: AssistConfig,
        cached: Option<(Option<String>, CoreInfo)>,
        mut abort: oneshot::Receiver<()>,
    ) -> Result<(Proc, (Option<String>, CoreInfo)), String> {
        let core_path = config.core_path.clone();
        let core = match cached {
            Some((path, core)) if path == core_path => core,
            _ => {
                let path = core_path.clone();
                let locate = tokio::task::spawn_blocking(move || core_locator::locate(path.as_deref().map(Path::new)));
                tokio::select! {
                    found = locate => found.map_err(|e| e.to_string())??,
                    _ = &mut abort => return Err(CONFIG_CHANGED.into()),
                }
            }
        };
        let mut child = build_assist_command(&core, config.env_file.as_deref())
            .spawn()
            .map_err(|e| format!("Không chạy được trợ lý ({}): {e}", core.command.display))?;
        let pid = proc_tree::adopt(&mut child).ok_or("Trợ lý thoát ngay khi vừa chạy.")?;
        self.0.pids.lock().unwrap().insert(pid);
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            proc_tree::kill(pid);
            return Err("Không mở được pipe tới trợ lý.".into());
        };
        let retired = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(AtomicBool::new(false));
        let tail = Arc::new(StdMutex::new(VecDeque::new()));
        let (ready_tx, ready_rx) = oneshot::channel();
        let out_task = tokio::spawn(self.clone().read_stdout(stdout, generation, retired.clone(), ready_tx));
        let err_task = tokio::spawn(collect_stderr(stderr, tail.clone()));
        let host = self.clone();
        let tail_for_exit = tail.clone();
        let exited_flag = exited.clone();
        tokio::spawn(async move {
            let code = child.wait().await.ok().and_then(|s| s.code());
            exited_flag.store(true, Ordering::SeqCst);
            proc_tree::sweep(pid).await;
            let _ = out_task.await;
            let _ = err_task.await;
            host.0.pids.lock().unwrap().remove(&pid);
            host.on_exit(generation, code, tail_text(&tail_for_exit)).await;
        });
        let outcome = tokio::select! {
            r = tokio::time::timeout(READY_TIMEOUT, ready_rx) => Some(r),
            _ = &mut abort => None,
        };
        match outcome {
            Some(Ok(Ok(()))) => Ok((Proc { generation, pid, stdin: Arc::new(Mutex::new(stdin)), retired, exited }, (core_path, core))),
            None => {
                retired.store(true, Ordering::SeqCst);
                proc_tree::kill(pid);
                Err(CONFIG_CHANGED.into())
            }
            Some(outcome) => {
                retired.store(true, Ordering::SeqCst);
                proc_tree::kill(pid);
                // Give the stderr reader time to pick up the last lines.
                tokio::time::sleep(Duration::from_millis(200)).await;
                let why = if outcome.is_err() { format!("không sẵn sàng sau {} giây", READY_TIMEOUT.as_secs()) } else { "thoát trước khi sẵn sàng".into() };
                Err(format!("Trợ lý {why}.{}", tail_text(&tail)))
            }
        }
    }

    async fn read_stdout<R: AsyncRead + Unpin>(self, stdout: R, generation: u64, retired: Arc<AtomicBool>, ready_tx: oneshot::Sender<()>) {
        let mut ready_tx = Some(ready_tx);
        let mut reader = BufReader::new(stdout);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let line = String::from_utf8_lossy(&buf);
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let event = match serde_json::from_str::<Value>(line) {
                Ok(v @ Value::Object(_)) => v,
                _ => {
                    eprintln!("assist: bỏ qua dòng stdout không phải JSON: {}", line.chars().take(200).collect::<String>());
                    continue;
                }
            };
            let kind = event.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
            if kind == "ready"
                && let Some(tx) = ready_tx.take() {
                    let _ = tx.send(());
                }
            if retired.load(Ordering::SeqCst) {
                continue;
            }
            let mut event = event;
            if let Some(id) = final_event(&event).map(|(id, _)| id.to_string()) {
                let mut inner = self.0.inner.lock().await;
                if inner.proc.as_ref().is_some_and(|p| p.generation == generation) {
                    inner.pending.remove(&id);
                    let asked = inner.cancel_requested.remove(&id);
                    event = checked_final(event, asked);
                }
            }
            self.0.sink.event(event);
        }
    }

    async fn on_exit(&self, generation: u64, code: Option<i32>, tail: String) {
        let mut inner = self.0.inner.lock().await;
        if !inner.proc.as_ref().is_some_and(|p| p.generation == generation) {
            return; // the app itself stopped this process
        }
        inner.proc = None;
        if self.0.shut_down.load(Ordering::SeqCst) {
            return;
        }
        let how = code.map(|c| format!(" (mã thoát {c})")).unwrap_or_else(|| " (bị dừng bởi tín hiệu)".into());
        let message = format!("Trợ lý dừng bất ngờ{how}.{tail} Câu hỏi này chưa được trả lời; hãy hỏi lại.");
        inner.cancel_requested.clear();
        for id in inner.pending.drain().collect::<Vec<_>>() {
            self.emit_interrupted(&id, &message);
        }
        let now = Instant::now();
        let crashes = inner.crashes.record(now);
        match restart_delay(crashes) {
            Some(delay) => {
                self.set_state(Status::Restarting, Some(message));
                let host = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    host.restart().await;
                });
            }
            None => {
                let failed = format!(
                    "Trợ lý dừng {crashes} lần trong 1 phút nên app thôi khởi động lại. Kiểm tra lõi và file cấu hình trong Cài đặt, hoặc thử lại sau 1 phút.{tail}"
                );
                inner.failed = Some((now, failed.clone()));
                self.set_state(Status::Failed, Some(failed));
            }
        }
    }

    /// The future type is spelled out (`dyn Future + Send`) to break the type-inference cycle: spawn → watch exit → restart → spawn.
    fn restart(self) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async move {
            let mut inner = self.0.inner.lock().await;
            if self.0.shut_down.load(Ordering::SeqCst) || inner.proc.is_some() || inner.starting.is_some() || inner.failed.is_some() {
                return;
            }
            // No waiting: the result (and any error) is reported through `assist://state`; questions arriving meanwhile wait for the same startup.
            let _ = self.begin_start(&mut inner);
        })
    }

    /// Called synchronously when the app quits: kills every assistant process group still alive.
    pub fn shutdown(&self) {
        self.0.shut_down.store(true, Ordering::SeqCst);
        for pid in self.0.pids.lock().unwrap().iter() {
            proc_tree::kill(*pid);
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn pids(&self) -> Vec<i32> {
        self.0.pids.lock().unwrap().iter().copied().collect()
    }

    #[cfg(all(test, unix))]
    pub(crate) async fn current_pid(&self) -> Option<i32> {
        self.0.inner.lock().await.proc.as_ref().map(|p| p.pid)
    }
}

// ---------- Tauri commands ----------

pub fn host_for(app: &AppHandle) -> AssistHost {
    AssistHost::new(Arc::new(AppSink(app.clone())))
}

#[tauri::command]
pub async fn assist_configure(host: State<'_, AssistHost>, config: AssistConfig) -> Result<(), String> {
    host.configure(config).await
}

#[tauri::command]
pub async fn assist_ask(app: AppHandle, host: State<'_, AssistHost>, known: State<'_, KnownDirs>, id: String, request: AskRequest) -> Result<(), String> {
    let line = prepare_ask(&id, &request, |raw| sidecar_files::known_out_dir(&app, &known, raw), |out_dir| recents::source_pdf_for(&app, out_dir))?;
    host.ask(&id, line).await
}

#[tauri::command]
pub async fn assist_cancel(host: State<'_, AssistHost>, id: String) -> Result<(), String> {
    host.cancel(&id).await
}

/// Called when the app quits (RunEvent::Exit), like `translate::shutdown`.
pub fn shutdown(app: &AppHandle) {
    if let Some(host) = app.try_state::<AssistHost>() {
        host.shutdown();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::core_locator::{CoreCommand, CoreSource};
    use std::ffi::OsString;

    fn out() -> PathBuf {
        PathBuf::from("/tmp/bài báo-vi")
    }

    fn req(json_text: &str) -> AskRequest {
        serde_json::from_str(json_text).unwrap()
    }

    fn base() -> AskRequest {
        req(r#"{"mode":"explain","model":"openai/stub","outDir":"/x","selection":"connects all positions","paragraphId":"p1-01-aaaaaa","side":"src"}"#)
    }

    /// A passage question never asks for the original PDF.
    fn no_pdf(_: &Path) -> Result<PathBuf, String> {
        panic!("only a whole-book question needs the original PDF")
    }

    fn line_of(id: &str, r: &AskRequest) -> Result<Value, String> {
        prepare_ask(id, r, |_| Ok(out()), no_pdf).map(|l| {
            assert!(!l.contains('\n') && !l.contains('\r'), "phải là một dòng: {l}");
            serde_json::from_str(&l).unwrap()
        })
    }

    #[test]
    fn book_question_carries_the_pdf_rust_resolved() {
        let r = req(r#"{"mode":"chat","model":"","outDir":"/x","messages":[{"role":"user","content":"Chương nào?"}],"scope":"book"}"#);
        let mut asked_for = None;
        let line = prepare_ask("b1", &r, |_| Ok(out()), |dir| {
            asked_for = Some(dir.to_path_buf());
            Ok(PathBuf::from("/tmp/bài báo.pdf"))
        })
        .unwrap();
        assert_eq!(asked_for, Some(out()), "the PDF is looked up for the checked directory, not the webview's string");
        let expected = r#"{"id":"b1","type":"ask","mode":"chat","out_dir":"/tmp/bài báo-vi","selection":"","messages":[{"role":"user","content":"Chương nào?"}],"scope":"book","pdf":"/tmp/bài báo.pdf"}"#;
        assert_eq!(line, expected);
        use crate::contracts::assist_request::{AskRequestScope, AssistRequest};
        assert!(matches!(serde_json::from_str(&line).unwrap(), AssistRequest::Ask { scope: Some(AskRequestScope::Book), pdf: Some(_), .. }));
        // `passage` is the default and keeps the line passage questions always had
        let r = req(r#"{"mode":"chat","model":"","outDir":"/x","scope":"passage"}"#);
        let v = line_of("p1", &r).unwrap();
        assert!(v.get("scope").is_none() && v.get("pdf").is_none());
    }

    #[test]
    fn book_question_without_a_known_original_is_refused() {
        let r = req(r#"{"mode":"chat","model":"","outDir":"/x","messages":[{"role":"user","content":"Chương nào?"}],"scope":"book"}"#);
        // the same lookup the command uses, with no remembered pair for this directory
        let err = prepare_ask("b1", &r, |_| Ok(out()), |dir| recents::pick_source_pdf([], dir).ok_or_else(|| recents::NO_SOURCE_PDF.to_string())).unwrap_err();
        assert_eq!(err, recents::NO_SOURCE_PDF);
        // Explain never searches the whole book
        let r = req(r#"{"mode":"explain","model":"","outDir":"/x","selection":"x","scope":"book"}"#);
        assert!(prepare_ask("b2", &r, |_| Ok(out()), no_pdf).unwrap_err().contains("Hỏi cả sách"));
        // the webview cannot name the PDF itself
        for bad in [
            r#"{"mode":"chat","model":"","outDir":"/x","scope":"book","pdf":"/etc/passwd"}"#,
            r#"{"mode":"chat","model":"","outDir":"/x","scope":"book","sourcePdf":"/etc/passwd"}"#,
            r#"{"mode":"chat","model":"","outDir":"/x","scope":"library"}"#,
        ] {
            assert!(serde_json::from_str::<AskRequest>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn webview_payload_matches_the_ts_contract() {
        let r = req(r#"{"mode":"chat","model":"","outDir":"/x","messages":[{"role":"user","content":"Hỏi?"}]}"#);
        assert_eq!(r.mode, AssistMode::Chat);
        assert!(r.selection.is_none() && r.side.is_none() && r.scope.is_none());
        let r = req(r#"{"mode":"explain","model":"m","outDir":"/x","selection":null,"paragraphId":null,"side":null,"messages":null,"scope":null}"#);
        assert!(r.messages.is_none());
        for bad in [
            r#"{"mode":"summarize","model":"m","outDir":"/x"}"#,
            r#"{"mode":"chat","model":"m","outDir":"/x","messages":[{"role":"system","content":"x"}]}"#,
            r#"{"mode":"chat","model":"m","outDir":"/x","side":"left"}"#,
            r#"{"mode":"chat","model":"m","outDir":"/x","raw":"{\"type\":\"cancel\"}"}"#,
            r#"{"mode":"chat","outDir":"/x"}"#,
        ] {
            assert!(serde_json::from_str::<AskRequest>(bad).is_err(), "{bad}");
        }
        let c: AssistConfig = serde_json::from_str(r#"{"envFile":"","corePath":null}"#).unwrap();
        assert_eq!(c.normalized(), AssistConfig::default());
    }

    #[test]
    fn ask_line_has_the_core_fields() {
        let v = line_of("q1", &base()).unwrap();
        assert_eq!(v["id"], "q1");
        assert_eq!(v["type"], "ask");
        assert_eq!(v["mode"], "explain");
        assert_eq!(v["model"], "openai/stub");
        assert_eq!(v["out_dir"], "/tmp/bài báo-vi", "out_dir là đường dẫn đã kiểm, không phải chuỗi của webview");
        assert_eq!(v["selection"], "connects all positions");
        assert_eq!(v["paragraph_id"], "p1-01-aaaaaa");
        assert_eq!(v["side"], "src");
        assert_eq!(v["messages"], json!([]));
        // Empty model: not sent, the core uses the env file's model.
        let mut r = base();
        r.model = "  ".into();
        assert!(line_of("q1", &r).unwrap().get("model").is_none());
        assert_eq!(serde_json::from_str::<Value>(&cancel_line("q1").unwrap()).unwrap(), json!({"id": "q1", "type": "cancel"}));
    }

    /// The exact stdin bytes the core receives: key order and absent keys included.
    #[test]
    fn ask_and_cancel_lines_have_fixed_bytes() {
        let mut r = base();
        r.messages = Some(vec![ChatMessage { role: Role::User, content: "Hỏi \"gì\"?".into() }]);
        let expected = r#"{"id":"q1","type":"ask","mode":"explain","model":"openai/stub","out_dir":"/tmp/bài báo-vi","selection":"connects all positions","paragraph_id":"p1-01-aaaaaa","side":"src","messages":[{"role":"user","content":"Hỏi \"gì\"?"}]}"#;
        assert_eq!(prepare_ask("q1", &r, |_| Ok(out()), no_pdf).unwrap(), expected);
        let r = req(r#"{"mode":"chat","model":"","outDir":"/x"}"#);
        let expected = r#"{"id":"q2","type":"ask","mode":"chat","out_dir":"/tmp/bài báo-vi","selection":"","messages":[]}"#;
        assert_eq!(prepare_ask("q2", &r, |_| Ok(out()), no_pdf).unwrap(), expected);
        assert_eq!(cancel_line("q1").unwrap(), r#"{"id":"q1","type":"cancel"}"#);
    }

    /// The stdin lines keep their hand-written key order (`CoreAsk`), and must still be what the schema describes.
    #[test]
    fn ask_and_cancel_lines_match_the_assist_request_schema() {
        use crate::contracts::assist_request::{AskRequestMode, AskRequestSide, AssistRequest, ChatMessageRole};
        let mut r = base();
        r.messages = Some(vec![ChatMessage { role: Role::User, content: "Hỏi?".into() }, ChatMessage { role: Role::Assistant, content: "Đáp.".into() }]);
        let line = prepare_ask("q1", &r, |_| Ok(out()), no_pdf).unwrap();
        let AssistRequest::Ask { id, messages, mode, model, out_dir, paragraph_id, selection, side, scope, pdf } = serde_json::from_str(&line).unwrap() else {
            panic!("not an ask line: {line}");
        };
        assert_eq!((id.as_str(), mode, model.as_deref(), out_dir.as_str()), ("q1", AskRequestMode::Explain, Some("openai/stub"), "/tmp/bài báo-vi"));
        assert_eq!((selection.as_str(), paragraph_id.as_deref(), side), ("connects all positions", Some("p1-01-aaaaaa"), Some(AskRequestSide::Src)));
        assert!(scope.is_none() && pdf.is_none());
        let roles: Vec<_> = messages.iter().map(|m| (m.role, m.content.as_str())).collect();
        assert_eq!(roles, [(ChatMessageRole::User, "Hỏi?"), (ChatMessageRole::Assistant, "Đáp.")]);
        let r = req(r#"{"mode":"chat","model":"","outDir":"/x"}"#);
        let line = prepare_ask("q2", &r, |_| Ok(out()), no_pdf).unwrap();
        assert!(matches!(serde_json::from_str(&line).unwrap(), AssistRequest::Ask { mode: AskRequestMode::Chat, model: None, side: None, paragraph_id: None, .. }));
        let line = cancel_line("q1").unwrap();
        assert!(matches!(serde_json::from_str(&line).unwrap(), AssistRequest::Cancel { id } if id.as_str() == "q1"));
    }

    #[test]
    fn content_with_newlines_controls_and_nested_json_stays_one_line() {
        let nasty = "dòng 1\ndòng 2\r\n\t\u{0}\u{1b}[31m\u{2028}\u{2029} \"}\n{\"id\":\"x\",\"type\":\"cancel\"}\n";
        let mut r = base();
        r.mode = AssistMode::Chat;
        r.selection = Some(nasty.into());
        r.messages = Some(vec![ChatMessage { role: Role::User, content: nasty.into() }, ChatMessage { role: Role::Assistant, content: "```json\n{\"a\": [1, 2]}\n```".into() }]);
        let v = line_of("id \"có\" ngoặc\nvà xuống dòng", &r).unwrap();
        assert_eq!(v["selection"], nasty);
        assert_eq!(v["messages"][0]["content"], nasty);
        assert_eq!(v["messages"][1]["role"], "assistant");
        assert_eq!(v["id"], "id \"có\" ngoặc\nvà xuống dòng");
    }

    #[test]
    fn every_limit_is_enforced() {
        let ok = |id: &str, r: &AskRequest| line_of(id, r).is_ok();
        assert!(!ok("", &base()) && !ok("   ", &base()));
        assert!(ok(&"é".repeat(100), &base()) && !ok(&"é".repeat(101), &base()));
        let mut r = base();
        r.model = "--api-base".into();
        assert!(line_of("q", &r).unwrap_err().contains("không hợp lệ"));
        let mut r = base();
        r.selection = Some("ữ".repeat(20_000));
        assert!(ok("q", &r));
        r.selection = Some("ữ".repeat(20_001));
        assert!(!ok("q", &r));
        let mut r = base();
        r.paragraph_id = Some(String::new());
        assert!(!ok("q", &r));
        r.paragraph_id = Some("p".repeat(201));
        assert!(!ok("q", &r));
        let msg = |n: usize, len: usize| Some((0..n).map(|i| ChatMessage { role: if i % 2 == 0 { Role::User } else { Role::Assistant }, content: "a".repeat(len) }).collect());
        let mut r = base();
        r.messages = msg(200, 10);
        assert!(ok("q", &r));
        r.messages = msg(201, 10);
        assert!(!ok("q", &r));
        r.messages = msg(1, 20_000);
        assert!(ok("q", &r));
        r.messages = msg(1, 20_001);
        assert!(!ok("q", &r));
        // Every individual limit passes, but the total exceeds the core's maximum line length.
        // (Vietnamese letters take 3 UTF-8 bytes: 200 × 20000 characters is about 12 MB).
        r.messages = Some((0..200).map(|_| ChatMessage { role: Role::User, content: "ữ".repeat(20_000) }).collect());
        assert!(line_of("q", &r).unwrap_err().contains("quá lớn"));
        // Foreign directory: the out_dir checker's error is returned as is.
        assert_eq!(prepare_ask("q", &base(), |_| Err("lạ".into()), no_pdf).unwrap_err(), "lạ");
    }

    #[test]
    fn limits_are_checked_before_touching_the_disk() {
        let mut r = base();
        r.selection = Some("x".repeat(20_001));
        let mut called = false;
        assert!(prepare_ask("q", &r, |_| {
            called = true;
            Ok(out())
        }, no_pdf)
        .is_err());
        assert!(!called);
    }

    #[test]
    fn crash_window_and_backoff() {
        assert_eq!(restart_delay(1), Some(Duration::from_millis(500)));
        assert_eq!(restart_delay(2), Some(Duration::from_secs(1)));
        assert_eq!(restart_delay(3), Some(Duration::from_secs(2)));
        assert_eq!(restart_delay(4), None);
        let t0 = Instant::now();
        let mut w = CrashWindow::default();
        assert_eq!(w.record(t0), 1);
        assert_eq!(w.record(t0 + Duration::from_secs(10)), 2);
        assert_eq!(w.record(t0 + Duration::from_secs(20)), 3);
        // The first one is more than 1 minute old: forgotten.
        assert_eq!(w.record(t0 + Duration::from_secs(61)), 3);
        assert_eq!(w.record(t0 + Duration::from_secs(62)), 4);
        w.clear();
        assert_eq!(w.record(t0 + Duration::from_secs(63)), 1);
    }

    fn fake_core(cwd: Option<&str>) -> CoreInfo {
        CoreInfo {
            command: CoreCommand { source: CoreSource::Repo, program: "/usr/bin/uv".into(), prefix: vec!["run".into(), "twinlex".into()], cwd: cwd.map(PathBuf::from), display: "uv".into() },
            version: "test".into(),
            skipped: vec![],
        }
    }

    #[test]
    fn command_uses_env_file_scrubbed_env_and_piped_stdin() {
        let cmd = build_assist_command(&fake_core(Some("/repo")), Some("/Users/a/khóa của tôi.settings"));
        let args: Vec<String> = cmd.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["run", "twinlex", "assist", "--stdio", "--env-file", "/Users/a/khóa của tôi.settings"]);
        assert_eq!(cmd.as_std().get_current_dir(), Some(Path::new("/repo")));
        let removed: Vec<OsString> = cmd.as_std().get_envs().filter(|(_, v)| v.is_none()).map(|(k, _)| k.to_os_string()).collect();
        for (name, _) in std::env::vars_os() {
            assert_eq!(removed.contains(&name), translate::is_scrubbed_var(&name), "{name:?}");
        }
        for env in [None, Some("")] {
            let cmd = build_assist_command(&fake_core(None), env);
            assert_eq!(cmd.as_std().get_args().last().unwrap(), NO_ENV_FILE);
            assert_eq!(cmd.as_std().get_current_dir(), Some(Path::new("/")));
        }
    }

    /// Recording sink, for tests with a fake process.
    #[derive(Default)]
    pub(crate) struct Recorder(StdMutex<Vec<Value>>, StdMutex<Vec<StateMsg>>);
    impl Sink for Recorder {
        fn event(&self, payload: Value) {
            self.0.lock().unwrap().push(payload);
        }
        fn state(&self, state: StateMsg) {
            self.1.lock().unwrap().push(state);
        }
    }

    #[tokio::test]
    async fn duplicate_and_too_many_ids_are_refused_without_a_process() {
        let rec = Arc::new(Recorder::default());
        let host = AssistHost::new(rec.clone());
        {
            let mut inner = host.0.inner.lock().await;
            inner.pending.insert("q1".into());
        }
        assert!(host.ask("q1", "{}".into()).await.unwrap_err().contains("đang được dùng"));
        {
            let mut inner = host.0.inner.lock().await;
            for i in 0..MAX_PENDING {
                inner.pending.insert(format!("x{i}"));
            }
        }
        assert!(host.ask("q2", "{}".into()).await.unwrap_err().contains("cùng lúc"));
        // Cancelling an id that is not pending: does nothing, no error.
        assert!(host.cancel("khong-co").await.is_ok());
        assert!(host.cancel("").await.is_err());
    }

    #[tokio::test]
    async fn failed_state_refuses_until_configure_or_a_minute() {
        let rec = Arc::new(Recorder::default());
        let host = AssistHost::new(rec.clone());
        host.0.inner.lock().await.failed = Some((Instant::now(), "đã hỏng".into()));
        assert_eq!(host.ask("q", "{}".into()).await.unwrap_err(), "đã hỏng");
        // An identical config still clears the failed state.
        host.configure(AssistConfig::default()).await.unwrap();
        assert!(host.0.inner.lock().await.failed.is_none());
        assert_eq!(rec.1.lock().unwrap().last().unwrap().status, Status::Stopped);
        // The env file no longer exists: the config is refused.
        assert!(host.configure(AssistConfig { env_file: Some("/khong/co.settings".into()), core_path: None }).await.unwrap_err().contains("không còn tồn tại"));
    }

    /// Fake core: a shell script with the given body.
    #[cfg(unix)]
    fn script_core(name: &str, body: &str) -> CoreInfo {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("twinlex-assist-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("core.sh");
        std::fs::write(&script, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        CoreInfo {
            command: CoreCommand { source: CoreSource::Custom, program: script, prefix: vec![], cwd: None, display: "lõi giả".into() },
            version: "gia".into(),
            skipped: vec![],
        }
    }

    /// Slow-starting fake core: sleeps `delay` seconds before reporting `ready`, then reads stdin until it closes.
    #[cfg(unix)]
    pub(crate) fn slow_core(name: &str, delay: &str) -> CoreInfo {
        script_core(&format!("slow-{name}"), &format!("sleep {delay}\necho '{{\"type\":\"ready\",\"version\":\"gia\"}}'\nexec cat >/dev/null\n"))
    }

    #[cfg(unix)]
    fn is_run_error(e: &Value, id: &str, code: &str) -> bool {
        e["id"] == id && e["event"]["type"] == RUN_ERROR && e["event"]["code"] == code
    }

    /// Waits (at most 10 s) until `pred` holds for a recorded event.
    #[cfg(unix)]
    async fn wait_event(rec: &Recorder, what: &str, pred: impl Fn(&Value) -> bool) {
        for _ in 0..100 {
            if rec.0.lock().unwrap().iter().any(&pred) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("không thấy {what}; đã nhận: {:#?}", rec.0.lock().unwrap());
    }

    /// The builder of Rust's own events writes exactly the line of the contract corpus, which `ag-ui-protocol` and `@ag-ui/core`
    /// accept on the other sides; the generated envelope type reads it.
    #[test]
    fn run_error_line_matches_the_corpus() {
        use crate::contract_corpus::{files, lines};
        use crate::contracts::assist_event::AssistEvent;
        let corpus = files("corpus/assist-event");
        let interrupted: Value = serde_json::from_slice(lines(&corpus["rust-interrupted.jsonl"])[0]).unwrap();
        assert_eq!(run_error_line("q5", CODE_INTERRUPTED, INTERRUPTED), interrupted);
        let stopped = lines(&corpus["current.jsonl"]).into_iter().map(|l| serde_json::from_slice::<Value>(l).unwrap()).find(|v| v["id"] == "q4").unwrap();
        assert_eq!(run_error_line("q4", CODE_CANCELLED, STOPPED), stopped);
        assert!(matches!(serde_json::from_value(interrupted).unwrap(), AssistEvent::RunEventLine { id, event } if id == "q5" && event.type_ == RUN_ERROR));
    }

    /// Only `RUN_FINISHED` and `RUN_ERROR` end a question; `cancelled` the user did not ask for becomes `interrupted`.
    #[test]
    fn only_run_finished_and_run_error_end_a_question() {
        use crate::contract_corpus::{files, lines};
        let corpus = files("corpus/assist-event");
        let ended: Vec<(String, String)> = lines(&corpus["current.jsonl"])
            .into_iter()
            .map(|l| serde_json::from_slice::<Value>(l).unwrap())
            .filter_map(|v| final_event(&v).map(|(id, e)| (id.to_string(), e["type"].as_str().unwrap().to_string())))
            .collect();
        let expected = [("q1", RUN_FINISHED), ("q2", RUN_FINISHED), ("q3", RUN_ERROR), ("q4", RUN_ERROR)].map(|(i, t)| (i.to_string(), t.to_string()));
        assert_eq!(ended, expected, "RUN_STARTED, TEXT_MESSAGE_*, ready and session errors do not end a question");
        assert!(final_event(&json!({"id": "x", "type": "error", "message": "m"})).is_none(), "the old protocol ends nothing");
        let core_cancelled = run_error_line("q4", CODE_CANCELLED, STOPPED);
        assert_eq!(checked_final(core_cancelled.clone(), true), core_cancelled);
        assert_eq!(checked_final(core_cancelled, false), run_error_line("q4", CODE_INTERRUPTED, INTERRUPTED));
        let failed = run_error_line("q3", "llm", "401");
        assert_eq!(checked_final(failed.clone(), false), failed);
    }

    /// With a scripted core: text events keep the question pending, `RUN_FINISHED` ends it, a `cancelled` nobody asked for is
    /// forwarded as `interrupted`, and a process dying under a question gives `RUN_ERROR` `interrupted`.
    #[tokio::test(flavor = "multi_thread")]
    #[cfg(unix)]
    async fn question_ends_on_final_events_and_dying_core_interrupts() {
        let body = concat!(
            "echo '{\"type\":\"ready\",\"version\":\"gia\"}'\n",
            "read a\n",
            "echo '{\"id\":\"a\",\"event\":{\"type\":\"RUN_STARTED\",\"threadId\":\"t\",\"runId\":\"a\"}}'\n",
            "echo '{\"id\":\"a\",\"event\":{\"type\":\"TEXT_MESSAGE_START\",\"messageId\":\"a.answer\",\"role\":\"assistant\"}}'\n",
            "read b\n",
            "echo '{\"id\":\"a\",\"event\":{\"type\":\"RUN_FINISHED\",\"threadId\":\"t\",\"runId\":\"a\"}}'\n",
            "echo '{\"id\":\"b\",\"event\":{\"type\":\"RUN_ERROR\",\"message\":\"Đã dừng theo yêu cầu\",\"code\":\"cancelled\"}}'\n",
            "read c\n",
            "exit 3\n",
        );
        let (host, rec) = host_with_core(script_core("final-events", body)).await;
        host.ask("a", "{}".into()).await.unwrap();
        wait_event(&rec, "TEXT_MESSAGE_START của a", |e| e["id"] == "a" && e["event"]["type"] == "TEXT_MESSAGE_START").await;
        assert!(host.0.inner.lock().await.pending.contains("a"), "RUN_STARTED và TEXT_MESSAGE_START không kết thúc câu hỏi");
        host.ask("b", "{}".into()).await.unwrap();
        wait_event(&rec, "RUN_ERROR của b", |e| e["id"] == "b").await;
        assert!(host.0.inner.lock().await.pending.is_empty(), "RUN_FINISHED và RUN_ERROR kết thúc câu hỏi");
        assert!(rec.0.lock().unwrap().iter().any(|e| e["id"] == "a" && e["event"]["type"] == RUN_FINISHED));
        assert!(rec.0.lock().unwrap().iter().any(|e| is_run_error(e, "b", CODE_INTERRUPTED)), "không bấm Dừng thì cancelled thành interrupted");
        assert!(!rec.0.lock().unwrap().iter().any(|e| is_run_error(e, "b", CODE_CANCELLED)));
        host.ask("c", "{}".into()).await.unwrap();
        wait_event(&rec, "interrupted của c", |e| is_run_error(e, "c", CODE_INTERRUPTED)).await;
        let died = rec.0.lock().unwrap().iter().find(|e| e["id"] == "c").cloned().unwrap();
        assert!(died["event"]["message"].as_str().unwrap().contains("dừng bất ngờ (mã thoát 3)"), "{died}");
        host.shutdown();
    }

    #[cfg(unix)]
    pub(crate) async fn host_with_core(core: CoreInfo) -> (AssistHost, Arc<Recorder>) {
        let rec = Arc::new(Recorder::default());
        let host = AssistHost::new(rec.clone());
        host.0.inner.lock().await.core = Some((None, core));
        (host, rec)
    }

    /// While the core is not yet `ready`, the shared lock is not held: stop and configure answer right away, and a second question waits for the same
    /// startup (no second process is spawned).
    #[tokio::test(flavor = "multi_thread")]
    #[cfg(unix)]
    async fn slow_start_does_not_block_cancel_or_a_second_question() {
        let (host, rec) = host_with_core(slow_core("cancel", "1.5")).await;
        let a = tokio::spawn({
            let host = host.clone();
            async move { host.ask("a", "{}".into()).await }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        let b = tokio::spawn({
            let host = host.clone();
            async move { host.ask("b", "{}".into()).await }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!a.is_finished() && !b.is_finished(), "lõi chưa sẵn sàng thì câu hỏi còn chờ");
        assert_eq!(host.pids().len(), 1, "hai câu hỏi dùng chung một lần khởi động");
        // A pending id still counts as in use.
        assert!(host.ask("a", "{}".into()).await.unwrap_err().contains("đang được dùng"));

        let t = Instant::now();
        host.cancel("b").await.unwrap();
        host.cancel("khong-co").await.unwrap();
        // An identical config does not have to wait either.
        host.configure(AssistConfig::default()).await.unwrap();
        assert!(t.elapsed() < Duration::from_millis(200), "dừng/cấu hình bị kẹt {:?}", t.elapsed());
        assert!(rec.0.lock().unwrap().iter().any(|e| is_run_error(e, "b", CODE_CANCELLED)), "Dừng câu đang chờ khởi động: RUN_ERROR cancelled");

        assert_eq!(a.await.unwrap(), Ok(()));
        assert_eq!(b.await.unwrap(), Ok(()), "câu đã dừng lúc chờ: không lỗi, không gửi");
        {
            let inner = host.0.inner.lock().await;
            assert!(inner.proc.is_some() && inner.starting.is_none());
            assert_eq!(inner.pending, HashSet::from(["a".to_string()]), "chỉ câu chưa dừng được gửi cho lõi");
            assert!(inner.waiting.is_empty() && inner.cancelled_waiting.is_empty());
        }
        assert!(rec.1.lock().unwrap().iter().any(|s| s.status == Status::Ready));
        let pid = host.current_pid().await.unwrap();
        host.shutdown();
        for _ in 0..50 {
            if !proc_tree::alive(pid) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(!proc_tree::alive(pid));
    }

    /// Reloading the keys (the env file's content changed) stops the running assistant and the next question starts a new process.
    #[tokio::test(flavor = "multi_thread")]
    #[cfg(unix)]
    async fn reload_keys_stops_the_process_and_the_next_question_starts_a_new_one() {
        let (host, rec) = host_with_core(slow_core("restart", "0")).await;
        host.ask("a", "{}".into()).await.unwrap();
        let first = host.current_pid().await.unwrap();
        host.reload_keys().await;
        for _ in 0..50 {
            if !proc_tree::alive(first) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(!proc_tree::alive(first), "tiến trình cũ phải dừng");
        assert_eq!(rec.1.lock().unwrap().last().unwrap().status, Status::Stopped);
        host.ask("b", "{}".into()).await.unwrap();
        let second = host.current_pid().await.unwrap();
        assert_ne!(first, second, "câu hỏi kế tiếp chạy tiến trình mới");
        host.shutdown();
    }

    /// Changing the config while the core is starting: answers right away, the waiting process is killed, and the waiting question gets an error
    /// right away (without waiting for the startup timeout).
    #[tokio::test(flavor = "multi_thread")]
    #[cfg(unix)]
    async fn configure_during_a_slow_start_aborts_it_at_once() {
        let (host, rec) = host_with_core(slow_core("configure", "30")).await;
        let a = tokio::spawn({
            let host = host.clone();
            async move { host.ask("a", "{}".into()).await }
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        let pids = host.pids();
        assert_eq!(pids.len(), 1);
        let t = Instant::now();
        host.configure(AssistConfig { env_file: None, core_path: Some("/lõi/khác".into()) }).await.unwrap();
        assert!(t.elapsed() < Duration::from_millis(200), "cấu hình bị kẹt {:?}", t.elapsed());
        let err = tokio::time::timeout(Duration::from_secs(5), a).await.expect("câu hỏi phải được trả lời ngay").unwrap().unwrap_err();
        assert!(err.contains("Cấu hình"), "{err}");
        for _ in 0..50 {
            if !proc_tree::alive(pids[0]) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(!proc_tree::alive(pids[0]), "tiến trình đang khởi động phải bị giết");
        let inner = host.0.inner.lock().await;
        assert!(inner.proc.is_none() && inner.starting.is_none() && inner.waiting.is_empty());
        assert!(inner.core.is_none(), "lõi của cấu hình trước không được ghi lại cho cấu hình mới");
        assert_eq!(rec.1.lock().unwrap().last().unwrap().status, Status::Stopped);
    }
}
