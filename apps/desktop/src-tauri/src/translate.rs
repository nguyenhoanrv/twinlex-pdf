//! Runs the core's `twinlex translate --progress-json` as a child process and forwards its events to the UI.
//!
//! Contract (see docs/cli.md, section `--progress-json`): every stdout line is one JSON value; stderr is a human-readable log.
//! Every translation (or rebuild) is a job with a `job_id` set by the UI (the app's queue lives in the webview). Every Tauri
//! event carries the `job_id`, so a late event of an old job is never taken for the next job's:
//!   `translate://event`   payload `{ job_id, event }`, `event` is the core's JSONL event as is
//!   `translate://stderr`  payload `{ job_id, line }`, one log line
//!   `translate://exit`    payload `{ job_id, code, cancelled }` once the process has ended and cleanup is done
//! Only one translate core runs at a time (`JobState` holds a single slot): a second job is rejected until the previous one has fully exited.
//! The process runs in its own process group so cancelling can clean up the whole child tree (BabelDOC, ocrmypdf).
//!
//! The core's configuration comes only from the env file the user picked in Settings and from the app's flags: the child's environment
//! is cleaned (`scrub_core_env`) and `--env-file` is always passed (`/dev/null` when none is picked), so a `.env` file in the working
//! directory or next to the PDF, or a key/base URL variable in the app's environment, cannot change where the key goes or which model is used.

use crate::accounts;
use crate::core_locator::{self, CoreInfo};
use crate::proc_tree;
use crate::sidecar_files::{self, KnownDirs};
use serde::Deserialize;
use serde_json::json;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{ChildStdin, Command};

const GRACE_BEFORE_KILL: Duration = Duration::from_secs(5);

pub const EVENT_CHANNEL: &str = "translate://event";
pub const STDERR_CHANNEL: &str = "translate://stderr";
pub const EXIT_CHANNEL: &str = "translate://exit";

/// The single job slot: only one translate core runs at a time. `Arc` so the job's background tasks (reading pipes, waiting for exit) can hold it.
#[derive(Default, Clone)]
pub struct JobState(Arc<Mutex<Option<Job>>>);

struct Job {
    job_id: String,
    /// `None` while the core is being located, before there is a process.
    pid: Option<i32>,
    /// Windows: the core's stdin (it runs with `--cancel-on-stdin-eof`); closing it asks the core to stop gracefully. Unix: None (stop requests use SIGTERM).
    cancel_pipe: Option<ChildStdin>,
    cancelled: bool,
}

impl JobState {
    /// Takes the slot for `job_id`; an error if another job holds it (including a job still locating its core).
    fn claim(&self, job_id: &str) -> Result<(), String> {
        let mut guard = self.0.lock().unwrap();
        if guard.is_some() {
            return Err("Đang có một lần dịch chạy. Hãy chờ hoặc dừng lần đó trước.".into());
        }
        *guard = Some(Job { job_id: job_id.to_string(), pid: None, cancel_pipe: None, cancelled: false });
        Ok(())
    }

    /// Releases the slot if it still belongs to `job_id`; tells whether that job was asked to stop.
    fn release(&self, job_id: &str) -> bool {
        let mut guard = self.0.lock().unwrap();
        match guard.as_ref() {
            Some(job) if job.job_id == job_id => {
                let cancelled = job.cancelled;
                *guard = None;
                cancelled
            }
            _ => false,
        }
    }

    fn cancelled(&self, job_id: &str) -> bool {
        self.0.lock().unwrap().as_ref().is_some_and(|j| j.job_id == job_id && j.cancelled)
    }

    /// Records the pid (and the stop pipe) of the job just spawned; returns whether the job was asked to stop before it had a pid. In that case the pipe is closed
    /// right away (not kept).
    fn set_pid(&self, job_id: &str, pid: Option<i32>, cancel_pipe: Option<ChildStdin>) -> bool {
        match self.0.lock().unwrap().as_mut() {
            Some(job) if job.job_id == job_id => {
                job.pid = pid;
                if !job.cancelled {
                    job.cancel_pipe = cancel_pipe;
                }
                job.cancelled
            }
            _ => false,
        }
    }

    /// Marks job `job_id` as stopping (another job or no job: nothing happens) and sends the signal if there is already a process.
    pub fn cancel(&self, job_id: &str) -> bool {
        let pid = {
            let mut guard = self.0.lock().unwrap();
            let Some(job) = guard.as_mut().filter(|j| j.job_id == job_id) else {
                return false;
            };
            job.cancelled = true;
            job.cancel_pipe = None; // closing stdin: on Windows this asks the core to stop gracefully
            job.pid
        };
        if let Some(pid) = pid {
            schedule_stop(pid);
        }
        true
    }

    /// The job holding the slot (for tests).
    #[cfg(test)]
    pub fn current(&self) -> Option<String> {
        self.0.lock().unwrap().as_ref().map(|j| j.job_id.clone())
    }

    fn pid(&self) -> Option<i32> {
        self.0.lock().unwrap().as_ref().and_then(|j| j.pid)
    }
}

/// Where a job's events go: the `AppHandle` in the app, a collector in integration tests.
pub trait EventSink: Clone + Send + Sync + 'static {
    fn send(&self, channel: &'static str, payload: serde_json::Value);
}

impl EventSink for AppHandle {
    fn send(&self, channel: &'static str, payload: serde_json::Value) {
        let _ = self.emit(channel, payload);
    }
}

const MAX_JOB_ID_LEN: usize = 100;

/// `job_id` coming from the webview: letters, digits, `-`, `_`, non-empty, at most 100 characters.
pub fn validate_job_id(job_id: &str) -> Result<(), String> {
    let ok = !job_id.is_empty() && job_id.len() <= MAX_JOB_ID_LEN && job_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok { Ok(()) } else { Err(format!("Mã job \"{job_id}\" không hợp lệ.")) }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateOptions {
    pub env_file: Option<String>,
    /// Model (`<prefix>/<name>`) used for both translation and review; empty means the core takes `TWINLEX_MODEL` from the env file.
    #[serde(default)]
    pub model: Option<String>,
    pub pages: Option<String>,
    #[serde(default)]
    pub no_review: bool,
    #[serde(default)]
    pub ignore_cache: bool,
    pub out: Option<String>,
    /// Core path set by the user (saved in the store).
    pub core_path: Option<String>,
    /// Rebuilds an existing translation (`--rebuild`): the core reuses the previous run's `--pages` and bypasses BabelDOC's cache itself, so
    /// `pages` and `ignore_cache` are ignored.
    #[serde(default)]
    pub rebuild: bool,
    /// Translates more (`--append`): `pages` are the pages to add (required, non-empty, never filtered out) and `out` is the existing
    /// translation directory; never combined with `rebuild`. `ignore_cache` is ignored (appending does not use BabelDOC's cache).
    #[serde(default)]
    pub append: bool,
    /// With `append`: the already translated pages of `pages` are translated again (`--retranslate reuse|fresh`). `reuse` lays them out
    /// again from the translation memory (near zero cost); `fresh` sends their paragraphs to the LLM again. Missing: they are skipped.
    #[serde(default)]
    pub retranslate: Option<String>,
    /// Source language picked by the user: `auto` (the core detects it), `en` or `ja`; missing means `auto`. Only passed for a normal translation: appending and
    /// rebuilding let the core use the language of the existing translation (passing a flag different from the old one is an error, and new all-Latin pages must not turn a Japanese book into an English one).
    #[serde(default)]
    pub source_lang: Option<String>,
}
/// Modes the core accepts through `--retranslate`.
pub const RETRANSLATE_MODES: [&str; 2] = ["reuse", "fresh"];
/// Source languages the core accepts through `--source-lang`.
pub const SOURCE_LANGS: [&str; 3] = ["auto", "en", "ja"];

/// Env file passed to the core when the user has not picked one: empty, so the core loads no `.env` from the working directory.
#[cfg(unix)]
pub const NO_ENV_FILE: &str = "/dev/null";
#[cfg(windows)]
pub const NO_ENV_FILE: &str = "NUL";

/// Environment variables that must not pass from the app to the core: keys, provider base URLs and twinlex's own config
/// (and `LITELLM_*`, which a core from before the model gateway still reads: the user can point the app at one). `*_BASE_URL` (OpenAI,
/// Anthropic SDK) and `UV_ENV_FILE` (makes `uv run` load another env file) can also change where requests go, so they are removed too. The cloud providers' own variables (AWS, Google, Cloudflare, Hugging Face,
/// Azure OpenAI) are removed because the core would use whatever this machine happens to have set and bill that account. A key saved in
/// the app is not affected: it reaches the core only through `--env-file`.
pub fn is_scrubbed_var(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let upper = name.to_ascii_uppercase();
    upper.ends_with("_API_KEY")
        || upper.ends_with("_API_BASE")
        || upper.ends_with("_BASE_URL")
        || upper.starts_with("TWINLEX_")
        || upper.starts_with("LITELLM_")
        || ["AWS_", "GOOGLE_", "CLOUDFLARE_", "AZURE_OPENAI_"].iter().any(|p| upper.starts_with(p))
        || upper == "HF_TOKEN"
        || upper == "UV_ENV_FILE"
}

/// Variables an AppImage's `AppRun` and the GTK/WebKit stack set for the app itself; the core must not inherit them: `LD_LIBRARY_PATH`
/// would point its binary libraries at the app's bundled ones (and leak into every grandchild such as ocrmypdf), `PYTHONHOME` and
/// `PYTHONPATH` would make the core's own Python load the standard library of the AppDir (it dies at start-up), the others only
/// describe the app's own mount.
pub fn is_appimage_leak_var(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    ["LD_LIBRARY_PATH", "APPDIR", "APPIMAGE", "ARGV0", "OWD", "PYTHONHOME", "PYTHONPATH", "PYTHONDONTWRITEBYTECODE"].contains(&name)
        || ["GTK_", "GIO_", "GDK_", "GSETTINGS_", "WEBKIT_", "GST_"].iter().any(|p| name.starts_with(p))
}

/// Set for the core when the app runs from an AppImage (the removed `APPIMAGE` can no longer tell it): the mount path changes on every
/// start, so the core keeps its bytecode cache under a stable path (`core-launch.py`).
pub const APPIMAGE_MARKER: (&str, &str) = ("TWINLEX_APPIMAGE", "1");

/// The app was started through an AppImage's `AppRun`: `APPDIR` is set for a mounted or extract-and-run AppImage (which also sets `APPIMAGE`)
/// and for the unpacked `squashfs-root/AppRun` tree (which does not).
pub(crate) fn runs_through_apprun() -> bool {
    std::env::var_os("APPIMAGE").is_some() || std::env::var_os("APPDIR").is_some()
}

/// The variables of the app's own environment the core must not inherit: every `is_scrubbed_var` one, and, when the app runs through an
/// AppImage's `AppRun`, the variables of `is_appimage_leak_var`.
pub fn core_env_removals() -> Vec<std::ffi::OsString> {
    let appimage = runs_through_apprun();
    std::env::vars_os().map(|(name, _)| name).filter(|name| is_scrubbed_var(name) || (appimage && is_appimage_leak_var(name))).collect()
}

/// Cleans the child process's environment (see `core_env_removals`) and, from an AppImage, marks it with `APPIMAGE_MARKER`.
/// Shared by every core spawn (translate, assistant); the probes of `core_locator` do the same on a `std` command.
pub fn scrub_core_env(cmd: &mut Command) {
    for name in core_env_removals() {
        cmd.env_remove(name);
    }
    if runs_through_apprun() {
        cmd.env(APPIMAGE_MARKER.0, APPIMAGE_MARKER.1);
    }
}

const MAX_MODEL_LEN: usize = 200;

/// A valid model name (`<prefix>/<name>`), without whitespace, not starting with `-` so argparse cannot
/// mistake it for a flag. Returns the trimmed model, or `None` if left empty.
pub fn normalize_model(model: Option<&str>) -> Result<Option<String>, String> {
    let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) else {
        return Ok(None);
    };
    let ok = model.len() <= MAX_MODEL_LEN
        && !model.starts_with('-')
        && model.chars().all(|ch| ch.is_ascii_alphanumeric() || "._:/@+-".contains(ch));
    if ok {
        Ok(Some(model.to_string()))
    } else {
        Err(format!("Tên model \"{model}\" không hợp lệ. Viết theo dạng nhà-cung-cấp/tên-model, ví dụ openrouter/deepseek/deepseek-chat."))
    }
}

/// The env file the user picked (if any) must still be on disk. Shared by translate and the assistant.
pub fn validate_env_file(env_file: Option<&str>) -> Result<(), String> {
    if let Some(env) = env_file.filter(|s| !s.is_empty())
        && !Path::new(env).is_file() {
            return Err(format!("File cấu hình {env} không còn tồn tại. Hãy chọn lại file chứa key và model trong Cài đặt."));
        }
    Ok(())
}

/// Checks the arguments coming from the webview before spawning: model syntax is valid, the env file (if picked) still exists.
pub fn validate_options(options: &TranslateOptions) -> Result<(), String> {
    normalize_model(options.model.as_deref())?;
    validate_env_file(options.env_file.as_deref())?;
    if let Some(lang) = options.source_lang.as_deref() {
        if !SOURCE_LANGS.contains(&lang) {
            return Err(format!("Ngôn ngữ nguồn \"{lang}\" không hỗ trợ: chỉ nhận auto, en hoặc ja."));
        }
    }
    if options.append && options.rebuild {
        return Err("Không thể vừa dịch thêm vừa dựng lại trong cùng một lần chạy.".into());
    }
    if let Some(mode) = options.retranslate.as_deref() {
        if !options.append {
            return Err("Dịch lại trang chỉ chạy cùng với dịch thêm vào bản dịch đã có.".into());
        }
        if !RETRANSLATE_MODES.contains(&mode) {
            return Err(format!("Cách dịch lại \"{mode}\" không hỗ trợ: chỉ nhận reuse hoặc fresh."));
        }
    }
    match options.pages.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(pages) => validate_pages(pages)?,
        None if options.append => return Err("Dịch thêm cần chọn các trang cần dịch: hãy chọn chương hoặc nhập khoảng trang.".into()),
        None => {}
    }
    Ok(())
}

const MAX_PAGES_LEN: usize = 256;
const MAX_PAGE_DIGITS: usize = 6;

/// The core's `--pages` syntax: comma-separated items, each `N`, `N-M`, `N-` or `-M` with numbers of at most 6 digits,
/// the whole string at most 256 characters. Comparing with the PDF's page count is the core's job. An invalid string is rejected instead of filtered: an empty string
/// passed on to the core would mean "translate the whole book".
pub fn validate_pages(pages: &str) -> Result<(), String> {
    let bad = || Err(format!("Khoảng trang \"{}\" chưa đúng. Hãy nhập số trang, khoảng trang hoặc nhiều mục cách nhau bằng dấu phẩy, ví dụ 1-3,7.", pages.chars().take(40).collect::<String>()));
    if pages.len() > MAX_PAGES_LEN {
        return bad();
    }
    let number = |t: &str| !t.is_empty() && t.len() <= MAX_PAGE_DIGITS && t.bytes().all(|b| b.is_ascii_digit());
    for part in pages.split(',') {
        let part = part.trim();
        let ok = match part.split_once('-') {
            None => number(part),
            Some((a, b)) => (a.is_empty() || number(a.trim())) && (b.is_empty() || number(b.trim())) && !(a.is_empty() && b.is_empty()),
        };
        if !ok {
            return bad();
        }
    }
    Ok(())
}

/// Common part of every core spawn (translate, assistant): cleaned environment, the app's token file, extended PATH, unbuffered
/// UTF-8 Python, stdout/stderr through pipes, its own process tree (`proc_tree`), killed when the handle is dropped. stdin is set by the caller.
pub fn prepare_core_child(cmd: &mut Command) {
    scrub_core_env(cmd);
    if let Some(file) = accounts::accounts_file() {
        cmd.env(accounts::ACCOUNTS_FILE_VAR, file); // after the scrub, which removes every `TWINLEX_*` of the app's own environment
    }
    cmd.env("PATH", core_locator::extended_path())
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    proc_tree::configure(cmd);
}

/// Result directory of a translation, like the core: `--out` if given, otherwise `<name>-vi/` next to the original file.
pub fn expected_out_dir(input: &str, out: Option<&str>) -> Option<PathBuf> {
    if let Some(out) = out.filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(out));
    }
    let pdf = Path::new(input);
    Some(pdf.parent()?.join(format!("{}-vi", pdf.file_stem()?.to_string_lossy())))
}

/// Builds the arguments as an array, without joining a shell string, so paths with Vietnamese diacritics and spaces are safe.
/// Call `validate_options` first; an invalid model here is dropped instead of passed to the core.
pub fn build_command(core: &CoreInfo, input: &str, options: &TranslateOptions) -> Command {
    let c = &core.command;
    let mut cmd = Command::new(&c.program);
    cmd.args(&c.prefix).arg("translate").arg(input).arg("--progress-json");
    let env_file = options.env_file.as_deref().filter(|s| !s.is_empty()).unwrap_or(NO_ENV_FILE);
    cmd.arg("--env-file").arg(env_file);
    if let Ok(Some(model)) = normalize_model(options.model.as_deref()) {
        cmd.arg("--model").arg(model);
    }
    if options.rebuild {
        cmd.arg("--rebuild");
    } else {
        if let Some(pages) = options.pages.as_deref().filter(|s| !s.trim().is_empty()) {
            cmd.arg("--pages").arg(pages.trim());
        }
        if options.append {
            cmd.arg("--append");
            if let Some(mode) = options.retranslate.as_deref().filter(|m| RETRANSLATE_MODES.contains(m)) {
                cmd.arg("--retranslate").arg(mode);
            }
        } else {
            if options.ignore_cache {
                cmd.arg("--ignore-cache");
            }
            // normal translation: passed only when picked by hand (auto is the core's default); appending and rebuilding use the existing translation's language
            if let Some(lang) = options.source_lang.as_deref().filter(|l| *l != "auto" && SOURCE_LANGS.contains(l)) {
                cmd.arg("--source-lang").arg(lang);
            }
        }
    }
    if options.no_review {
        cmd.arg("--no-review");
    }
    if let Some(out) = options.out.as_deref().filter(|s| !s.is_empty()) {
        cmd.arg("--out").arg(out);
    }
    match &c.cwd {
        Some(cwd) => cmd.current_dir(cwd),
        // Global settings: run next to the PDF file (the core's relative paths, if any, resolve from there). A `.env` here is not
        // loaded because `--env-file` is always passed.
        None => match PathBuf::from(input).parent() {
            Some(dir) if dir.is_dir() => cmd.current_dir(dir),
            _ => &mut cmd,
        },
    };
    prepare_core_child(&mut cmd);
    if cfg!(windows) {
        // No SIGTERM: the app asks the core to stop by closing stdin (`JobState::cancel`).
        cmd.arg("--cancel-on-stdin-eof").stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd
}

async fn forward_lines<R: AsyncRead + Unpin, S: EventSink>(sink: S, job_id: String, reader: R, is_stdout: bool) {
    // Read bytes, then decode leniently: a non-UTF-8 line (raw ghostscript output) must not close the pipe,
    // because the core's next write would then hit BrokenPipe and abort the whole translation.
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_string();
        if line.trim().is_empty() {
            continue;
        }
        // stdout should only carry JSON; a stray line still shows in the log pane instead of being lost.
        match is_stdout.then(|| serde_json::from_str::<serde_json::Value>(&line).ok()).flatten() {
            Some(event) => sink.send(EVENT_CHANNEL, json!({ "job_id": job_id, "event": event })),
            None => sink.send(STDERR_CHANNEL, json!({ "job_id": job_id, "line": line })),
        }
    }
}

#[tauri::command]
pub async fn core_info(core_path: Option<String>) -> Result<CoreInfo, String> {
    tauri::async_runtime::spawn_blocking(move || core_locator::locate(core_path.as_deref().map(std::path::Path::new)))
        .await
        .map_err(|e| e.to_string())?
}

/// A rebuild only accepts a known translation directory that has finished translating (`sidecar_files::check_out_dir`): the webview cannot
/// point the core at an arbitrary directory to overwrite with `--rebuild --out`.
pub fn validate_rebuild(input: &str, options: &TranslateOptions, known: impl IntoIterator<Item = PathBuf>) -> Result<(), String> {
    if !options.rebuild {
        return Ok(());
    }
    let dir = expected_out_dir(input, options.out.as_deref()).ok_or("Không xác định được thư mục bản dịch để dựng lại.")?;
    sidecar_files::check_out_dir(&dir.to_string_lossy(), known).map(|_| ()).map_err(|e| format!("Không dựng lại được: {e}"))
}

/// Appending likewise only accepts a known, finished translation directory: the webview cannot make the core splice pages into an arbitrary directory.
/// Empty `pages` is rejected (not filtered out: the core would read it as translating the whole book).
pub fn validate_append(input: &str, options: &TranslateOptions, known: impl IntoIterator<Item = PathBuf>) -> Result<(), String> {
    if !options.append {
        return Ok(());
    }
    if options.pages.as_deref().map(str::trim).unwrap_or("").is_empty() {
        return Err("Dịch thêm cần chọn các trang cần dịch.".into());
    }
    let out = options.out.as_deref().filter(|s| !s.is_empty()).ok_or("Dịch thêm cần thư mục của bản dịch đã có.")?;
    let dir = expected_out_dir(input, Some(out)).ok_or("Không xác định được thư mục bản dịch để dịch thêm.")?;
    sidecar_files::check_out_dir(&dir.to_string_lossy(), known).map(|_| ()).map_err(|e| format!("Không dịch thêm được: {e}"))
}

/// Runs a job: takes the job slot, finds the core (`locate`), spawns it, then forwards events to `sink` in the background until the core has fully exited
/// (the final `exit` event). Returns once spawned; on error (another job running, no core, cancelled before spawning) the
/// slot is released and no event is sent.
pub async fn run_job<S: EventSink>(
    jobs: JobState,
    sink: S,
    job_id: String,
    input: String,
    options: TranslateOptions,
    locate: impl FnOnce() -> Result<CoreInfo, String> + Send + 'static,
) -> Result<(), String> {
    jobs.claim(&job_id)?;
    let core = match tokio::task::spawn_blocking(locate).await {
        Ok(Ok(core)) => core,
        Ok(Err(e)) => {
            jobs.release(&job_id);
            return Err(e);
        }
        Err(e) => {
            jobs.release(&job_id);
            return Err(e.to_string());
        }
    };
    if jobs.cancelled(&job_id) {
        jobs.release(&job_id);
        return Err("Đã hủy".into());
    }
    let mut child = match build_command(&core, &input, &options).spawn() {
        Ok(child) => child,
        Err(e) => {
            jobs.release(&job_id);
            return Err(format!("Không chạy được lõi dịch ({}): {e}", core.command.display));
        }
    };
    let pid = proc_tree::adopt(&mut child);
    // A stop request arrived after the previous check but before there was a pid: send the signal now, otherwise it is lost.
    if let (true, Some(pid)) = (jobs.set_pid(&job_id, pid, child.stdin.take()), pid) {
        schedule_stop(pid);
    }
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    tokio::spawn(async move {
        let out_task = stdout.map(|s| tokio::spawn(forward_lines(sink.clone(), job_id.clone(), s, true)));
        let err_task = stderr.map(|s| tokio::spawn(forward_lines(sink.clone(), job_id.clone(), s, false)));
        let code = child.wait().await.ok().and_then(|s| s.code());
        if let Some(pid) = pid {
            proc_tree::sweep(pid).await;
        }
        for task in [out_task, err_task].into_iter().flatten() {
            let _ = task.await;
        }
        let cancelled = jobs.release(&job_id);
        sink.send(EXIT_CHANNEL, json!({ "job_id": job_id, "code": code, "cancelled": cancelled }));
    });
    Ok(())
}

#[tauri::command]
pub async fn start_translate(app: AppHandle, state: State<'_, JobState>, known: State<'_, KnownDirs>, job_id: String, input: String, options: TranslateOptions) -> Result<(), String> {
    validate_job_id(&job_id)?;
    validate_options(&options)?;
    if options.rebuild || options.append {
        let (app2, snapshot, input2, check) = (app.clone(), known.snapshot(), input.clone(), TranslateOptions { rebuild: options.rebuild, append: options.append, pages: options.pages.clone(), out: options.out.clone(), ..Default::default() });
        tauri::async_runtime::spawn_blocking(move || {
            let dirs: Vec<PathBuf> = snapshot.into_iter().chain(sidecar_files::recent_dirs(&app2)).collect();
            validate_rebuild(&input2, &check, dirs.clone())?;
            validate_append(&input2, &check, dirs)
        })
        .await
        .map_err(|e| e.to_string())??;
    }
    let core_path = options.core_path.clone();
    let locate = move || core_locator::locate(core_path.as_deref().map(Path::new));
    match expected_out_dir(&input, options.out.as_deref()) {
        Some(out_dir) => {
            let handle = app.clone();
            let remember: RememberFn = Arc::new(move |dir: &Path| handle.state::<KnownDirs>().remember(dir));
            run_job(state.inner().clone(), RememberWhenOk { sink: app, out_dir, remember }, job_id, input, options, locate).await
        }
        None => run_job(state.inner().clone(), app, job_id, input, options, locate).await,
    }
}

type RememberFn = Arc<dyn Fn(&Path) + Send + Sync>;

/// Wraps a job's event sink: only when the core reports completion (`done`, or at exit) AND the result directory's `result.json`
/// reports `ok` does that directory become "known". An arbitrary `--out` directory of a failed or cancelled translation does not
/// become a place the file commands next to the translation can write to. `done` is handled before forwarding, so the UI can open the files next to
/// the translation as soon as it receives it.
#[derive(Clone)]
struct RememberWhenOk<S> {
    sink: S,
    out_dir: PathBuf,
    remember: RememberFn,
}

fn is_finish(channel: &str, payload: &serde_json::Value) -> bool {
    channel == EXIT_CHANNEL || (channel == EVENT_CHANNEL && payload["event"]["type"] == "done")
}

impl<S: EventSink> EventSink for RememberWhenOk<S> {
    fn send(&self, channel: &'static str, payload: serde_json::Value) {
        if is_finish(channel, &payload) && sidecar_files::result_ok(&self.out_dir) {
            (self.remember)(&self.out_dir);
        }
        self.sink.send(channel, payload);
    }
}

/// Stops job `job_id`. Another job that is running (the queue has moved on to the next file) is left untouched.
#[tauri::command]
pub fn cancel_translate(state: State<'_, JobState>, job_id: String) -> Result<(), String> {
    validate_job_id(&job_id)?;
    state.cancel(&job_id);
    Ok(())
}

/// Asks the core to stop gracefully (Unix: SIGTERM to the whole group; Windows: the stdin pipe has already been closed); if it has not exited within 5 seconds, force the stop.
fn schedule_stop(pid: i32) {
    proc_tree::request_stop(pid, GRACE_BEFORE_KILL);
}

/// Called when the app quits: leaves no orphaned translate process behind (the queue is not kept after the app closes).
pub fn shutdown(jobs: &JobState) {
    if let Some(pid) = jobs.pid() {
        proc_tree::kill(pid);
    }
}

/// Event collector for tests (unit and integration): keeps every event in order and can wait for a job's `exit` event.
#[cfg(test)]
pub(crate) mod test_sink {
    use super::EventSink;
    #[cfg(unix)]
    use super::EXIT_CHANNEL;
    use std::sync::{Arc, Mutex};
    #[cfg(unix)]
    use std::time::Duration;

    pub(crate) type Sent = (&'static str, serde_json::Value);

    #[derive(Clone, Default)]
    pub(crate) struct Collect(Arc<Mutex<Vec<Sent>>>);

    impl EventSink for Collect {
        fn send(&self, channel: &'static str, payload: serde_json::Value) {
            self.0.lock().unwrap().push((channel, payload));
        }
    }

    impl Collect {
        pub(crate) fn all(&self) -> Vec<Sent> {
            self.0.lock().unwrap().clone()
        }

        /// Waits up to 10 minutes for an event matching `pred`; returns that event.
        #[cfg(unix)]
        pub(crate) async fn wait_for(&self, pred: impl Fn(&Sent) -> bool) -> serde_json::Value {
            for _ in 0..6000 {
                if let Some((_, p)) = self.all().iter().find(|e| pred(e)) {
                    return p.clone();
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            panic!("hết giờ chờ sự kiện");
        }

        #[cfg(unix)]
        pub(crate) async fn wait_exit(&self, job_id: &str) -> serde_json::Value {
            self.wait_for(|(c, p)| *c == EXIT_CHANNEL && p["job_id"] == job_id).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_locator::{CoreCommand, CoreSource};
    use std::ffi::OsString;

    fn fake_core() -> CoreInfo {
        CoreInfo {
            command: CoreCommand { source: CoreSource::Installed, program: "/bin/echo".into(), prefix: vec![], cwd: None, display: "echo".into() },
            version: "test".into(),
            skipped: vec![],
        }
    }

    fn args_of(cmd: &Command) -> Vec<String> {
        cmd.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    fn value_after(args: &[String], flag: &str) -> Option<String> {
        args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned())
    }

    #[test]
    fn scrubbed_var_patterns() {
        for name in ["OPENROUTER_API_KEY", "openai_api_key", "PDF2ZH_OPENAI_COMPATIBLE_API_KEY", "OPENAI_API_BASE", "OPENROUTER_API_BASE", "OPENAI_BASE_URL", "ANTHROPIC_BASE_URL", "TWINLEX_MODEL", "TWINLEX_API_BASE", "LITELLM_MODE", "LITELLM_LOG", "UV_ENV_FILE",
                     "AWS_PROFILE", "AWS_ACCESS_KEY_ID", "AWS_BEARER_TOKEN_BEDROCK", "GOOGLE_APPLICATION_CREDENTIALS", "GOOGLE_CLOUD_PROJECT",
                     "HF_TOKEN", "CLOUDFLARE_ACCOUNT_ID", "AZURE_OPENAI_RESOURCE_NAME"] {
            assert!(is_scrubbed_var(OsStr::new(name)), "{name} phải bị xóa");
        }
        for name in ["PATH", "HOME", "LANG", "TMPDIR", "UV_CACHE_DIR", "PYTHONPATH", "API_KEY_HINT", "MY_TWINLEX", "HF_HOME", "HF_ENDPOINT", "HTTPS_PROXY"] {
            assert!(!is_scrubbed_var(OsStr::new(name)), "{name} phải được giữ");
        }
    }

    #[test]
    fn appimage_variables_do_not_reach_the_core() {
        for name in ["LD_LIBRARY_PATH", "APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_PATH", "GTK_EXE_PREFIX", "GIO_MODULE_DIR", "GDK_BACKEND",
                     "GDK_PIXBUF_MODULE_FILE", "GSETTINGS_SCHEMA_DIR", "WEBKIT_DISABLE_DMABUF_RENDERER", "GST_PLUGIN_PATH", "PYTHONHOME", "PYTHONPATH",
                     "PYTHONDONTWRITEBYTECODE"] {
            assert!(is_appimage_leak_var(OsStr::new(name)), "{name} phải bị bỏ khi chạy từ AppImage");
        }
        for name in ["PATH", "HOME", "LANG", "DISPLAY", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "TMPDIR", "SSL_CERT_FILE"] {
            assert!(!is_appimage_leak_var(OsStr::new(name)), "{name} phải được giữ");
        }
    }

    #[test]
    fn every_scrubbed_parent_var_is_removed_from_child_env() {
        let cmd = build_command(&fake_core(), "/tmp/a b/tài liệu.pdf", &TranslateOptions::default());
        let removed: Vec<OsString> = cmd.as_std().get_envs().filter(|(_, v)| v.is_none()).map(|(k, _)| k.to_os_string()).collect();
        for (name, _) in std::env::vars_os() {
            let expected = is_scrubbed_var(&name) || (runs_through_apprun() && is_appimage_leak_var(&name));
            assert_eq!(removed.contains(&name), expected, "{name:?}");
        }
        // PATH is still set (extended), not removed.
        assert!(cmd.as_std().get_envs().any(|(k, v)| k == "PATH" && v.is_some()));
    }

    #[test]
    fn every_core_spawn_gets_the_token_file_of_the_app() {
        accounts::set_accounts_file(std::env::temp_dir().join("twinlex-test").join(accounts::ACCOUNTS_FILE));
        let file = accounts::accounts_file().unwrap().as_os_str();
        let translate = build_command(&fake_core(), "/x.pdf", &TranslateOptions::default());
        let assist = crate::assist::build_assist_command(&fake_core(), None);
        for cmd in [translate, assist] {
            assert!(cmd.as_std().get_envs().any(|(k, v)| k == accounts::ACCOUNTS_FILE_VAR && v == Some(file)));
        }
    }

    #[test]
    fn env_file_is_always_passed() {
        let none = args_of(&build_command(&fake_core(), "/x.pdf", &TranslateOptions::default()));
        assert_eq!(value_after(&none, "--env-file").as_deref(), Some(NO_ENV_FILE));
        let empty = TranslateOptions { env_file: Some(String::new()), ..Default::default() };
        assert_eq!(value_after(&args_of(&build_command(&fake_core(), "/x.pdf", &empty)), "--env-file").as_deref(), Some(NO_ENV_FILE));
        let chosen = TranslateOptions { env_file: Some("/Users/a/khóa của tôi.settings".into()), ..Default::default() };
        let args = args_of(&build_command(&fake_core(), "/x.pdf", &chosen));
        assert_eq!(value_after(&args, "--env-file").as_deref(), Some("/Users/a/khóa của tôi.settings"));
        assert_eq!(args.iter().filter(|a| *a == "--env-file").count(), 1);
    }

    #[test]
    fn model_is_passed_trimmed_and_omitted_when_empty_or_invalid() {
        let with = TranslateOptions { model: Some("  anthropic/claude-sonnet-4-5 ".into()), ..Default::default() };
        assert_eq!(value_after(&args_of(&build_command(&fake_core(), "/x.pdf", &with)), "--model").as_deref(), Some("anthropic/claude-sonnet-4-5"));
        for model in [None, Some(""), Some("   "), Some("--api-base"), Some("a b")] {
            let o = TranslateOptions { model: model.map(String::from), ..Default::default() };
            assert!(!args_of(&build_command(&fake_core(), "/x.pdf", &o)).contains(&"--model".to_string()), "{model:?}");
        }
    }

    #[test]
    fn other_flags_follow_options() {
        let o = TranslateOptions { pages: Some(" 1-2 ".into()), no_review: true, ignore_cache: true, out: Some("/o".into()), ..Default::default() };
        let args = args_of(&build_command(&fake_core(), "/x.pdf", &o));
        assert_eq!(&args[..3], ["translate", "/x.pdf", "--progress-json"]);
        assert_eq!(value_after(&args, "--pages").as_deref(), Some("1-2"));
        assert!(args.contains(&"--no-review".into()) && args.contains(&"--ignore-cache".into()));
        assert!(!args.contains(&"--rebuild".into()));
        assert_eq!(value_after(&args, "--out").as_deref(), Some("/o"));
    }

    #[test]
    fn rebuild_passes_rebuild_without_pages_or_ignore_cache() {
        let o = TranslateOptions { rebuild: true, pages: Some("1-2".into()), ignore_cache: true, no_review: true, out: Some("/a/x-vi".into()), model: Some("openai/stub".into()), ..Default::default() };
        let args = args_of(&build_command(&fake_core(), "/a/x.pdf", &o));
        assert!(args.contains(&"--rebuild".into()));
        assert!(!args.contains(&"--pages".into()), "lõi dùng lại --pages của lần trước");
        assert!(!args.contains(&"--ignore-cache".into()), "--rebuild tự bỏ cache của BabelDOC");
        assert!(args.contains(&"--no-review".into()));
        assert_eq!(value_after(&args, "--out").as_deref(), Some("/a/x-vi"));
        assert_eq!(value_after(&args, "--model").as_deref(), Some("openai/stub"));
        assert_eq!(value_after(&args, "--env-file").as_deref(), Some(NO_ENV_FILE));
        let o: TranslateOptions = serde_json::from_str(r#"{"envFile":null,"rebuild":true}"#).unwrap();
        assert!(o.rebuild);
        let o: TranslateOptions = serde_json::from_str(r#"{"envFile":null}"#).unwrap();
        assert!(!o.rebuild, "payload cũ không có rebuild");
    }

    #[test]
    fn job_ids_from_the_webview_are_validated() {
        for ok in ["j1", "job_abc-123", &"a".repeat(100)] {
            assert!(validate_job_id(ok).is_ok(), "{ok}");
        }
        for bad in ["", "a b", "x/y", "j\n", "đ", &"a".repeat(101), "--rebuild"] {
            if bad == "--rebuild" {
                assert!(validate_job_id(bad).is_ok(), "dấu gạch được phép; job_id không bao giờ là tham số dòng lệnh");
                continue;
            }
            assert!(validate_job_id(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn job_slot_belongs_to_one_job_at_a_time() {
        let jobs = JobState::default();
        jobs.claim("a").unwrap();
        assert!(jobs.claim("b").unwrap_err().contains("Đang có một lần dịch chạy"));
        assert_eq!(jobs.current().as_deref(), Some("a"));
        // Cancelling or releasing the slot with another job id does not touch the running job.
        assert!(!jobs.cancel("b"));
        assert!(!jobs.release("b"));
        assert_eq!(jobs.current().as_deref(), Some("a"));
        assert!(!jobs.cancelled("a"));
        assert!(jobs.cancel("a"));
        assert!(jobs.cancelled("a") && !jobs.cancelled("b"));
        assert!(jobs.release("a"), "trả ô báo job đã bị dừng");
        assert_eq!(jobs.current(), None);
        jobs.claim("b").unwrap();
        assert!(!jobs.release("b"));
    }

    #[test]
    fn append_passes_append_pages_and_out_without_ignore_cache() {
        let o = TranslateOptions { append: true, pages: Some(" 21-42,50 ".into()), ignore_cache: true, no_review: true, out: Some("/a/x-vi".into()), model: Some("openai/stub".into()), ..Default::default() };
        let args = args_of(&build_command(&fake_core(), "/x.pdf", &o));
        assert!(args.contains(&"--append".into()));
        assert_eq!(value_after(&args, "--pages").as_deref(), Some("21-42,50"));
        assert_eq!(value_after(&args, "--out").as_deref(), Some("/a/x-vi"));
        assert!(!args.contains(&"--ignore-cache".into()), "dịch thêm không dùng --ignore-cache");
        assert!(!args.contains(&"--rebuild".into()));
        let plain = args_of(&build_command(&fake_core(), "/x.pdf", &TranslateOptions::default()));
        assert!(!plain.contains(&"--append".into()), "dịch thường không có --append");
    }

    #[test]
    fn source_lang_is_passed_only_for_plain_translations() {
        let ja = TranslateOptions { source_lang: Some("ja".into()), ..Default::default() };
        assert_eq!(value_after(&args_of(&build_command(&fake_core(), "/x.pdf", &ja)), "--source-lang").as_deref(), Some("ja"));
        let en = TranslateOptions { source_lang: Some("en".into()), ignore_cache: true, ..Default::default() };
        let args = args_of(&build_command(&fake_core(), "/x.pdf", &en));
        assert_eq!(value_after(&args, "--source-lang").as_deref(), Some("en"));
        assert!(args.contains(&"--ignore-cache".into()), "--source-lang không làm mất --ignore-cache");
        for source_lang in [None, Some("auto".to_string())] {
            let o = TranslateOptions { source_lang, ..Default::default() };
            assert!(!args_of(&build_command(&fake_core(), "/x.pdf", &o)).contains(&"--source-lang".into()), "auto để lõi tự nhận");
        }
        let append = TranslateOptions { append: true, pages: Some("3-4".into()), source_lang: Some("ja".into()), ..Default::default() };
        assert!(!args_of(&build_command(&fake_core(), "/x.pdf", &append)).contains(&"--source-lang".into()), "dịch thêm dùng ngôn ngữ của bản đã có");
        let rebuild = TranslateOptions { rebuild: true, source_lang: Some("ja".into()), ..Default::default() };
        assert!(!args_of(&build_command(&fake_core(), "/x.pdf", &rebuild)).contains(&"--source-lang".into()), "dựng lại dùng ngôn ngữ của bản đã có");
    }

    #[test]
    fn validate_options_rejects_unknown_source_lang() {
        for ok in [None, Some("auto"), Some("en"), Some("ja")] {
            let o = TranslateOptions { source_lang: ok.map(String::from), ..Default::default() };
            assert!(validate_options(&o).is_ok(), "{ok:?}");
        }
        for bad in ["fr", "", "JA", "--ocr-lang", "ja "] {
            let o = TranslateOptions { source_lang: Some(bad.into()), ..Default::default() };
            assert!(validate_options(&o).unwrap_err().contains("Ngôn ngữ nguồn"), "{bad:?}");
        }
        let o: TranslateOptions = serde_json::from_str(r#"{"envFile":null,"sourceLang":"ja"}"#).unwrap();
        assert_eq!(o.source_lang.as_deref(), Some("ja"));
        let o: TranslateOptions = serde_json::from_str(r#"{"envFile":null}"#).unwrap();
        assert_eq!(o.source_lang, None, "payload cũ không có sourceLang");
    }

    #[test]
    fn retranslate_goes_with_append_only() {
        let o = TranslateOptions { append: true, pages: Some("3,5".into()), retranslate: Some("reuse".into()), out: Some("/a/x-vi".into()), ..Default::default() };
        assert!(validate_options(&o).is_ok());
        let args = args_of(&build_command(&fake_core(), "/x.pdf", &o));
        let at = args.iter().position(|a| a == "--retranslate").expect("có --retranslate");
        assert_eq!(args[at + 1], "reuse");
        assert!(args.contains(&"--append".into()));
        let lone = TranslateOptions { retranslate: Some("fresh".into()), pages: Some("3".into()), ..Default::default() };
        assert!(validate_options(&lone).is_err(), "không có append thì từ chối");
        let bad = TranslateOptions { append: true, pages: Some("3".into()), retranslate: Some("all".into()), ..Default::default() };
        assert!(validate_options(&bad).is_err(), "chế độ lạ bị từ chối");
        let plain = TranslateOptions { append: true, pages: Some("6".into()), ..Default::default() };
        assert!(!args_of(&build_command(&fake_core(), "/x.pdf", &plain)).contains(&"--retranslate".into()), "dịch thêm thường không có --retranslate");
    }

    #[test]
    fn append_payload_defaults_to_false() {
        let o: TranslateOptions = serde_json::from_str(r#"{"envFile":null}"#).unwrap();
        assert!(!o.append, "payload cũ không có append");
        let o: TranslateOptions = serde_json::from_str(r#"{"envFile":null,"append":true,"pages":"1-2"}"#).unwrap();
        assert!(o.append);
    }

    #[test]
    fn append_is_refused_with_rebuild_or_without_pages() {
        let ok = TranslateOptions { append: true, pages: Some("3-4".into()), out: Some("/a".into()), ..Default::default() };
        assert!(validate_options(&ok).is_ok());
        let both = TranslateOptions { rebuild: true, ..TranslateOptions { append: true, pages: Some("3".into()), ..Default::default() } };
        assert!(validate_options(&both).unwrap_err().contains("vừa dịch thêm vừa dựng lại"));
        for pages in [None, Some(""), Some("   ")] {
            let o = TranslateOptions { append: true, pages: pages.map(String::from), out: Some("/a".into()), ..Default::default() };
            assert!(validate_options(&o).unwrap_err().contains("chọn"), "{pages:?}");
            assert!(validate_append("/x.pdf", &o, Vec::<PathBuf>::new()).is_err(), "{pages:?}");
        }
    }

    #[test]
    fn append_needs_a_known_finished_translation_dir() {
        let root = std::env::temp_dir().join(format!("twinlex-append-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let out = root.join("sách-vi");
        std::fs::create_dir_all(&out).unwrap();
        let input = root.join("sách.pdf").display().to_string();
        let append = TranslateOptions { append: true, pages: Some("3-4".into()), out: Some(out.display().to_string()), ..Default::default() };
        assert!(validate_append(&input, &append, [out.clone()]).is_err(), "chưa có result.json");
        std::fs::write(out.join("result.json"), r#"{"status":"ok","outputs":[]}"#).unwrap();
        assert!(validate_append(&input, &append, Vec::<PathBuf>::new()).unwrap_err().contains("Không dịch thêm được"), "thư mục lạ");
        assert!(validate_append(&input, &append, [out.clone()]).is_ok());
        let no_out = TranslateOptions { out: None, ..TranslateOptions { append: true, pages: Some("3".into()), ..Default::default() } };
        assert!(validate_append(&input, &no_out, [out.clone()]).is_err(), "thiếu --out");
        let strange = TranslateOptions { out: Some("/etc".into()), ..TranslateOptions { append: true, pages: Some("3".into()), ..Default::default() } };
        assert!(validate_append(&input, &strange, [out.clone()]).is_err(), "thư mục tùy ý");
        std::fs::write(out.join("result.json"), r#"{"status":"error","outputs":[]}"#).unwrap();
        assert!(validate_append(&input, &append, [out.clone()]).is_err(), "bản dịch hỏng không dịch thêm được");
        assert!(validate_append(&input, &TranslateOptions::default(), Vec::<PathBuf>::new()).is_ok(), "không phải dịch thêm thì bỏ qua");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pages_syntax_is_checked_for_every_job() {
        for good in ["1", "1-3", "1-3,7", "5-", "-3", " 1 - 3 , 7 ", "999999", "1-999999"] {
            assert!(validate_pages(good).is_ok(), "{good}");
            let o = TranslateOptions { pages: Some(good.into()), ..Default::default() };
            assert!(validate_options(&o).is_ok(), "{good}");
        }
        let too_long = format!("1{}", ",2".repeat(130));
        for bad in ["a", "1,,2", "1-2-3", "-", "1;2", ",", "1,", "1234567", "1-1234567", "١٢", "1 2", "--1", "1-a", &too_long] {
            assert!(validate_pages(bad).is_err(), "{bad}");
            let o = TranslateOptions { pages: Some(bad.into()), ..Default::default() };
            assert!(validate_options(&o).is_err(), "{bad}");
        }
        assert!(validate_options(&TranslateOptions { pages: Some("   ".into()), ..Default::default() }).is_ok(), "ô trống là cả tài liệu với dịch thường");
    }

    #[test]
    fn rebuild_needs_a_known_finished_translation_dir() {
        let root = std::env::temp_dir().join(format!("twinlex-rebuild-check-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let out = root.join("bài-vi");
        std::fs::create_dir_all(&out).unwrap();
        let input = root.join("bài.pdf").display().to_string();
        let rebuild = TranslateOptions { rebuild: true, ..Default::default() };
        // No result.json yet, or a directory never seen: rejected.
        assert!(validate_rebuild(&input, &rebuild, [out.clone()]).is_err());
        std::fs::write(out.join("result.json"), r#"{"status":"ok","outputs":[]}"#).unwrap();
        assert!(validate_rebuild(&input, &rebuild, Vec::<PathBuf>::new()).unwrap_err().contains("Không dựng lại được"));
        assert!(validate_rebuild(&input, &rebuild, [out.clone()]).is_ok());
        // --out points at a foreign directory.
        let strange = TranslateOptions { rebuild: true, out: Some("/etc".into()), ..Default::default() };
        assert!(validate_rebuild(&input, &strange, [out.clone(), PathBuf::from("/etc")]).is_err());
        // The previous translation failed.
        std::fs::write(out.join("result.json"), r#"{"status":"error"}"#).unwrap();
        assert!(validate_rebuild(&input, &rebuild, [out.clone()]).is_err());
        // A normal translation does not need an existing directory.
        assert!(validate_rebuild(&input, &TranslateOptions::default(), Vec::<PathBuf>::new()).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Shell fake core: prints JSONL events, one log line, one stray stdout line, then sleeps `$SLEEP` seconds (to test cancelling).
    #[cfg(unix)]
    fn script_core(dir: &Path, sleep_s: u32) -> CoreInfo {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(format!("core-{sleep_s}.sh"));
        let script = format!(
            "#!/bin/sh\necho '{{\"type\":\"stage\",\"stage\":\"translate\",\"message\":\"m\"}}'\necho 'log một dòng' >&2\necho 'không phải json'\nsleep {sleep_s}\necho '{{\"type\":\"done\",\"result\":{{\"outputs\":[]}}}}'\n"
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        CoreInfo {
            command: CoreCommand { source: CoreSource::Custom, program: path.clone(), prefix: vec![], cwd: Some(dir.to_path_buf()), display: path.display().to_string() },
            version: "t".into(),
            skipped: vec![],
        }
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn every_event_carries_the_job_id_and_one_job_runs_at_a_time() {
        let dir = std::env::temp_dir().join(format!("twinlex-jobid-{}", std::process::id()));
        let jobs = JobState::default();
        let sink = test_sink::Collect::default();
        let core = script_core(&dir, 1);
        let c1 = core.clone();
        run_job(jobs.clone(), sink.clone(), "job-a".into(), "/x.pdf".into(), TranslateOptions::default(), move || Ok(c1)).await.unwrap();
        // The second job is rejected while the first one is still running, and it sends no events.
        let c2 = core.clone();
        let err = run_job(jobs.clone(), sink.clone(), "job-b".into(), "/x.pdf".into(), TranslateOptions::default(), move || Ok(c2)).await.unwrap_err();
        assert!(err.contains("Đang có một lần dịch chạy"));
        sink.wait_exit("job-a").await;
        let c3 = core.clone();
        run_job(jobs.clone(), sink.clone(), "job-b".into(), "/x.pdf".into(), TranslateOptions::default(), move || Ok(c3)).await.unwrap();
        sink.wait_exit("job-b").await;
        let events = sink.all();
        for id in ["job-a", "job-b"] {
            let mine: Vec<_> = events.iter().filter(|(_, p)| p["job_id"] == id).collect();
            let channels: Vec<&str> = mine.iter().map(|(c, _)| *c).collect();
            assert_eq!(channels.iter().filter(|c| **c == EVENT_CHANNEL).count(), 2, "{id}: stage và done");
            assert_eq!(channels.iter().filter(|c| **c == STDERR_CHANNEL).count(), 2, "{id}: log và dòng lạ ở stdout");
            assert_eq!(*channels.last().unwrap(), EXIT_CHANNEL, "{id}: exit là sự kiện cuối");
            let exit = &mine.last().unwrap().1;
            assert_eq!((exit["code"].as_i64(), exit["cancelled"].as_bool()), (Some(0), Some(false)));
            assert!(mine.iter().any(|(c, p)| *c == EVENT_CHANNEL && p["event"]["type"] == "done"));
            assert!(mine.iter().any(|(c, p)| *c == STDERR_CHANNEL && p["line"] == "không phải json"));
        }
        assert!(events.iter().all(|(_, p)| p["job_id"] == "job-a" || p["job_id"] == "job-b"), "sự kiện nào cũng có job_id");
        // Every event of job-a arrives before the first event of job-b.
        let last_a = events.iter().rposition(|(_, p)| p["job_id"] == "job-a").unwrap();
        let first_b = events.iter().position(|(_, p)| p["job_id"] == "job-b").unwrap();
        assert!(last_a < first_b);
        assert_eq!(jobs.current(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn cancel_stops_only_its_job_and_the_next_job_can_start() {
        let dir = std::env::temp_dir().join(format!("twinlex-jobcancel-{}", std::process::id()));
        let jobs = JobState::default();
        let sink = test_sink::Collect::default();
        let slow = script_core(&dir, 30);
        run_job(jobs.clone(), sink.clone(), "slow".into(), "/x.pdf".into(), TranslateOptions::default(), move || Ok(slow)).await.unwrap();
        sink.wait_for(|(c, p)| *c == EVENT_CHANNEL && p["job_id"] == "slow").await;
        assert!(!jobs.cancel("khac"), "mã job khác không dừng job đang chạy");
        let started = std::time::Instant::now();
        assert!(jobs.cancel("slow"));
        let exit = sink.wait_exit("slow").await;
        assert_eq!(exit["cancelled"], true);
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!sink.all().iter().any(|(c, p)| *c == EVENT_CHANNEL && p["event"]["type"] == "done"), "job bị hủy không tới được done");
        let fast = script_core(&dir, 0);
        run_job(jobs.clone(), sink.clone(), "next".into(), "/x.pdf".into(), TranslateOptions::default(), move || Ok(fast)).await.unwrap();
        assert_eq!(sink.wait_exit("next").await["cancelled"], false);
        // Cancelled before the core is found: no spawn, reports "Đã hủy", the slot is released.
        let jobs2 = JobState::default();
        let j = jobs2.clone();
        let err = run_job(jobs2.clone(), sink.clone(), "early".into(), "/x.pdf".into(), TranslateOptions::default(), move || {
            j.cancel("early");
            Ok(script_core(&std::env::temp_dir().join("twinlex-jobcancel-early"), 0))
        })
        .await
        .unwrap_err();
        assert_eq!(err, "Đã hủy");
        assert_eq!(jobs2.current(), None);
        // Core not found: an error is returned, the slot is released.
        assert_eq!(run_job(jobs2.clone(), sink.clone(), "nocore".into(), "/x.pdf".into(), TranslateOptions::default(), || Err("không có lõi".into())).await.unwrap_err(), "không có lõi");
        assert_eq!(jobs2.current(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn options_from_webview_are_validated() {
        assert!(validate_options(&TranslateOptions::default()).is_ok());
        assert!(validate_options(&TranslateOptions { model: Some("openrouter/deepseek/deepseek-chat".into()), ..Default::default() }).is_ok());
        assert!(validate_options(&TranslateOptions { model: Some("-x".into()), ..Default::default() }).unwrap_err().contains("không hợp lệ"));
        assert!(validate_options(&TranslateOptions { model: Some("a".repeat(201)), ..Default::default() }).is_err());
        assert!(validate_options(&TranslateOptions { env_file: Some("/khong/co.settings".into()), ..Default::default() }).unwrap_err().contains("không còn tồn tại"));
    }

    #[test]
    fn out_dir_becomes_known_only_after_an_ok_finish() {
        let dir = std::env::temp_dir().join(format!("twinlex-remember-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let seen = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let record = seen.clone();
        let sink = test_sink::Collect::default();
        let wrapped = RememberWhenOk { sink: sink.clone(), out_dir: dir.clone(), remember: Arc::new(move |d: &Path| record.lock().unwrap().push(d.to_path_buf())) };
        let progress = json!({"job_id": "j", "event": {"type": "progress", "percent": 50}});
        let done = json!({"job_id": "j", "event": {"type": "done", "result": {}}});
        let exit = json!({"job_id": "j", "code": 0, "cancelled": false});
        // At the start, halfway, or before the core has written result.json: not known yet.
        wrapped.send(EVENT_CHANNEL, progress.clone());
        wrapped.send(EXIT_CHANNEL, exit.clone());
        // A failed or cancelled translation writes a status other than ok: still not known.
        std::fs::write(dir.join("result.json"), r#"{"status":"cancelled"}"#).unwrap();
        wrapped.send(EVENT_CHANNEL, done.clone());
        wrapped.send(EXIT_CHANNEL, exit.clone());
        assert!(seen.lock().unwrap().is_empty());
        // Finished with status ok: remembered as soon as `done` arrives, before the UI receives it.
        std::fs::write(dir.join("result.json"), r#"{"status":"ok"}"#).unwrap();
        wrapped.send(EVENT_CHANNEL, progress);
        assert!(seen.lock().unwrap().is_empty(), "sự kiện tiến độ không làm thư mục thành đã biết");
        wrapped.send(EVENT_CHANNEL, done);
        assert_eq!(*seen.lock().unwrap(), vec![dir.clone()]);
        // Every event is still forwarded intact.
        assert_eq!(sink.all().len(), 6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expected_out_dir_matches_the_core() {
        assert_eq!(expected_out_dir("/a b/tài liệu.pdf", None), Some(PathBuf::from("/a b/tài liệu-vi")));
        assert_eq!(expected_out_dir("/a/x.pdf", Some("")), Some(PathBuf::from("/a/x-vi")));
        assert_eq!(expected_out_dir("/a/x.pdf", Some("/o")), Some(PathBuf::from("/o")));
    }

    #[test]
    fn webview_payload_without_model_still_deserializes() {
        let o: TranslateOptions = serde_json::from_str(r#"{"envFile":null,"pages":null,"out":null,"corePath":null}"#).unwrap();
        assert_eq!(o.model, None);
        let o: TranslateOptions = serde_json::from_str(r#"{"envFile":"/e","model":"openai/x","pages":"1","out":null,"corePath":null}"#).unwrap();
        assert_eq!(o.model.as_deref(), Some("openai/x"));
    }

    /// Every JSON line of `--progress-json` reaches the web UI verbatim, whatever its shape: the stream is checked by the
    /// golden runs, not filtered here.
    #[tokio::test]
    async fn progress_lines_are_forwarded_verbatim_whatever_their_shape() {
        use crate::contract_corpus::{files, lines};
        for rel in ["corpus/progress-event", "corpus-invalid/progress-event"] {
            for (name, bytes) in files(rel) {
                let sink = test_sink::Collect::default();
                forward_lines(sink.clone(), "j1".into(), &bytes[..], true).await;
                let expected: Vec<serde_json::Value> = lines(&bytes).iter().map(|l| json!({"job_id": "j1", "event": serde_json::from_slice::<serde_json::Value>(l).unwrap()})).collect();
                let sent: Vec<serde_json::Value> = sink.all().into_iter().map(|(c, p)| {
                    assert_eq!(c, EVENT_CHANNEL, "{rel}/{name}");
                    p
                }).collect();
                assert_eq!(sent, expected, "{rel}/{name}");
            }
        }
    }
}
