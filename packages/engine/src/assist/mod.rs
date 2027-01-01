//! The reading assistant: a process that stays, takes questions and streams answers in Vietnamese. docs/cli.md describes the protocol.
//!
//! A question is one AG-UI run. It starts with `RUN_STARTED` and ends with `RUN_FINISHED` or `RUN_ERROR`, and nothing of it comes after that.
//! Several run at once, and a cancelled one stops at its next wait: dropping a model call hangs up, and the gateway cancels it.

pub mod book;
pub mod events;
pub mod prompt;
pub mod request;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::{JoinError, spawn_blocking};
use tokio::time::{Instant, error::Elapsed, sleep, timeout, timeout_at};
use tokio_util::task::TaskTracker;
use twinlex_contracts::assist_request::AskRequestId;

use self::book::{BookSearch, NOT_FOUND, Query, Questions};
use self::events::{BAD_REQUEST, BUSY, CANCELLED, INDEX_FAILED, INTERNAL, LLM_FAILED, Run, TIMEOUT};
use self::prompt::{Maps, passage_messages};
use self::request::Ask;
use crate::book::cache::BookIndexes;
use crate::book::index::BookIndex;
use crate::book::{BookError, Progress, Stage};
use crate::cancel::CancellationToken;
use crate::gateway::{GatewayError, Gateways};
use crate::json::round;
use crate::llm::{Billing, CallUsage, Llm, LlmError, Options};
use crate::out_dir::SourceLang;
use crate::redact::log;
use crate::settings;

pub const MAX_QUESTIONS: usize = 8;
const ANSWER_TIMEOUT: Duration = Duration::from_secs(300);
/// A build, with the download of the model, can take minutes: it does not count towards the time of the answer.
const INDEX_TIMEOUT: Duration = Duration::from_secs(3600);
const REWRITE_TIMEOUT: Duration = Duration::from_secs(45);
const REWRITE_TOKENS: u32 = 400;
const ANSWER_TEMPERATURE: f64 = 0.2;
const ATTEMPTS: u32 = 3;
/// Between two reports of the progress of a build, which makes one for every batch.
const PROGRESS_GAP: Duration = if cfg!(test) { Duration::ZERO } else { Duration::from_secs(1) };

/// Why a question has no answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
}

impl Failure {
    fn new(code: &'static str, message: impl ToString) -> Self {
        Self { code, message: message.to_string() }
    }
}

impl From<LlmError> for Failure {
    fn from(error: LlmError) -> Self {
        Self::new(LLM_FAILED, error)
    }
}

impl From<GatewayError> for Failure {
    fn from(error: GatewayError) -> Self {
        Self::new(LLM_FAILED, error)
    }
}

impl From<Elapsed> for Failure {
    fn from(_: Elapsed) -> Self {
        Self::new(TIMEOUT, "Hết thời gian chờ câu trả lời")
    }
}

impl From<JoinError> for Failure {
    fn from(error: JoinError) -> Self {
        Self::new(INTERNAL, error)
    }
}

impl From<BookError> for Failure {
    fn from(error: BookError) -> Self {
        match error {
            BookError::Unusable(message) => Self::new(INDEX_FAILED, message),
            BookError::Cancelled(_) => Self::new(INDEX_FAILED, "Việc lập chỉ mục sách bị dừng giữa chừng; hãy hỏi lại."),
            BookError::Internal(message) => Self::new(INTERNAL, message),
        }
    }
}

/// What the calls of a question used together; the cost is unknown when that of one of them is.
fn add_usage(a: Option<CallUsage>, b: Option<CallUsage>) -> Option<CallUsage> {
    let (Some(a), Some(b)) = (a, b) else { return a.or(b) };
    Some(CallUsage {
        prompt_tokens: a.prompt_tokens + b.prompt_tokens,
        completion_tokens: a.completion_tokens + b.completion_tokens,
        cost_usd: a.cost_usd.zip(b.cost_usd).map(|(a, b)| round(a + b, 6)),
        billing: if a.billing == Billing::Plan { a.billing } else { b.billing },
    })
}

fn usage_json(usage: Option<CallUsage>) -> Value {
    usage.map_or(Value::Null, |usage| {
        json!({
            "prompt_tokens": usage.prompt_tokens,
            "completion_tokens": usage.completion_tokens,
            "cost_usd": usage.cost_usd,
            "billing": usage.billing.name(),
        })
    })
}

/// Writes one line of the protocol.
pub type Emit = Box<dyn Fn(&Value) + Send + Sync>;

struct Shared {
    emit: Emit,
    api_base: Option<String>,
    gateways: Arc<Gateways>,
    llms: Mutex<HashMap<String, Arc<Llm>>>,
    indexes: BookIndexes,
    maps: Arc<Maps>,
    running: Mutex<HashMap<String, CancellationToken>>,
    tasks: TaskTracker,
}

#[derive(Clone)]
pub struct Assistant(Arc<Shared>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Assistant {
    /// Models whose key is missing are refused question by question: the process goes on.
    pub fn new(emit: Emit, gateways: Arc<Gateways>, api_base: Option<String>, indexes: BookIndexes) -> Self {
        Self(Arc::new(Shared {
            emit,
            api_base,
            gateways,
            llms: Mutex::default(),
            indexes,
            maps: Arc::default(),
            running: Mutex::default(),
            tasks: TaskTracker::new(),
        }))
    }

    /// Takes one line of the app. Answers come later, from their own tasks.
    pub fn handle(&self, line: &str) {
        let emit = &self.0.emit;
        let Ok(request) = serde_json::from_str::<Value>(line) else {
            return emit(&events::session_error("Dòng request không phải JSON"));
        };
        if !request.is_object() {
            return emit(&events::session_error("Request phải là một đối tượng JSON"));
        }
        let Some(id) = request["id"].as_str().and_then(|id| AskRequestId::try_from(id).ok()).map(String::from) else {
            return emit(&events::session_error("Request thiếu id"));
        };
        let refuse = |code, message: &str| emit(&Run { id: &id }.error(&Failure::new(code, message)));
        match request["type"].as_str() {
            Some("cancel") => {
                if let Some(cancel) = lock(&self.0.running).get(&id) {
                    cancel.cancel();
                }
            }
            Some("ask") => {
                let mut running = lock(&self.0.running);
                let full = running.len() >= MAX_QUESTIONS;
                match running.entry(id.clone()) {
                    Entry::Occupied(_) => refuse(BUSY, "id đang được dùng"),
                    Entry::Vacant(_) if full => refuse(BUSY, "Quá nhiều câu hỏi đang chạy cùng lúc"),
                    Entry::Vacant(free) => {
                        let cancel = free.insert(CancellationToken::new()).clone();
                        self.0.tasks.spawn(self.0.clone().run(id, request, cancel));
                    }
                }
            }
            _ => refuse(BAD_REQUEST, "type phải là ask hoặc cancel"),
        }
    }

    /// Waits until every question has ended.
    pub async fn finish(&self) {
        self.0.tasks.close();
        self.0.tasks.wait().await;
        self.0.tasks.reopen();
    }

    /// Cancels every question, and waits for their last events and for the builds of indexes to stop.
    pub async fn stop(&self) {
        lock(&self.0.running).values().for_each(CancellationToken::cancel);
        self.finish().await;
        self.0.indexes.stop().await;
    }
}

/// The answer message of a question. It is opened by its first piece of text.
struct Answer<'a> {
    run: Run<'a>,
    emit: &'a Emit,
    open: AtomicBool,
}

impl Answer<'_> {
    fn send(&self, event: Value) {
        (self.emit)(&event);
    }

    fn open(&self) {
        if !self.open.swap(true, Ordering::Relaxed) {
            self.send(self.run.text_start());
        }
    }

    fn text(&self, text: &str) {
        self.open();
        self.send(self.run.text(text));
    }

    /// Closes the message, when there is one, and sends the last event of the question.
    fn end(&self, event: Value) {
        if self.open.swap(false, Ordering::Relaxed) {
            self.send(self.run.text_end());
        }
        self.send(event);
    }
}

impl Shared {
    async fn run(self: Arc<Self>, id: String, request: Value, cancel: CancellationToken) {
        let thread = events::thread_id(&request["out_dir"]);
        let answer = Answer { run: Run { id: &id }, emit: &self.emit, open: AtomicBool::new(false) };
        answer.send(answer.run.started(&thread));
        let outcome = tokio::select! {
            biased;
            () = cancel.cancelled() => Err(Failure::new(CANCELLED, "Đã dừng theo yêu cầu")),
            outcome = self.answer(&answer, request) => outcome,
        };
        match outcome {
            Ok(usage) => {
                answer.open(); // an empty answer is still a message
                answer.end(answer.run.finished(&thread, &usage_json(usage)));
            }
            Err(failure) => answer.end(answer.run.error(&failure)),
        }
        lock(&self.running).remove(&id);
    }

    async fn answer(&self, answer: &Answer<'_>, request: Value) -> Result<Option<CallUsage>, Failure> {
        let (ask, model) = (request::parse(&request)?, request::model(&request, self.gateways.variables())?);
        let (ask, llm) = (Arc::new(ask), self.llm(&model).await?);
        if let Some(pdf) = ask.book.as_deref() {
            return self.answer_from_book(answer, &ask, pdf, &llm).await;
        }
        let maps = self.maps.clone();
        let messages = spawn_blocking(move || passage_messages(&ask, &maps)).await?; // a paragraph map can have tens of MB
        Ok(Some(timeout(ANSWER_TIMEOUT, stream(answer, &llm, &messages)).await??))
    }

    async fn llm(&self, model: &str) -> Result<Arc<Llm>, Failure> {
        let api_base = self.api_base.as_deref();
        let model = settings::current_model(model, api_base);
        self.gateways.check_can_pay(&model, api_base).await?;
        if let Some(llm) = lock(&self.llms).get(&model) {
            return Ok(llm.clone());
        }
        let qps = settings::qps(self.gateways.variables()).map_err(|e| Failure::new(INTERNAL, e))?;
        let llm = Arc::new(Llm::new(&self.gateways, &model, api_base, qps, ATTEMPTS)?);
        Ok(lock(&self.llms).entry(model).or_insert(llm).clone())
    }

    /// The search tool (index, query, search), then the answer from what it found.
    async fn answer_from_book(&self, answer: &Answer<'_>, ask: &Arc<Ask>, pdf: &Path, llm: &Llm) -> Result<Option<CallUsage>, Failure> {
        answer.send(answer.run.search_started());
        let index = self.index(answer, ask, pdf).await?;
        let deadline = Instant::now() + ANSWER_TIMEOUT;
        let (search, usage) = timeout_at(deadline, search(answer, ask, llm, index)).await??;
        if search.passages.is_empty() {
            answer.text(NOT_FOUND); // known without asking the model
            return Ok(usage);
        }
        let (ask, maps) = (ask.clone(), self.maps.clone());
        let messages = spawn_blocking(move || search.messages(&ask, &maps)).await?;
        let answered = timeout_at(deadline, stream(answer, llm, &messages)).await??;
        Ok(add_usage(usage, Some(answered)))
    }

    /// The index of the book. The step `index` shows only when something has to be built or downloaded.
    async fn index(&self, answer: &Answer<'_>, ask: &Ask, pdf: &Path) -> Result<Arc<BookIndex>, Failure> {
        let (progress, mut steps) = watch::channel(Progress::START);
        let shown = AtomicBool::new(false);
        let show = async {
            while steps.changed().await.is_ok() {
                if !shown.swap(true, Ordering::Relaxed) {
                    answer.send(answer.run.step_started("index"));
                }
                let now = *steps.borrow_and_update();
                answer.send(answer.run.index_progress(now));
                sleep(PROGRESS_GAP).await;
            }
        };
        let index = tokio::select! {
            index = timeout(INDEX_TIMEOUT, self.indexes.get(pdf, &ask.out_dir, &progress)) => index??,
            () = show => unreachable!("the sender of the progress lives as long as this function"),
        };
        if shown.load(Ordering::Relaxed) {
            let total = progress.borrow().total;
            answer.send(answer.run.index_progress(Progress { stage: Stage::Done, done: total, total }));
            answer.send(answer.run.step_finished("index"));
        }
        Ok(index)
    }
}

/// The end of the search tool's call, which began before the step `index`: its arguments, the search and its result.
async fn search(answer: &Answer<'_>, ask: &Ask, llm: &Llm, index: Arc<BookIndex>) -> Result<(BookSearch, Option<CallUsage>), Failure> {
    let empty = index.chunks.is_empty();
    let (query, usage) = if empty { (Query::default(), None) } else { rewrite(answer, ask, llm).await? };
    answer.send(answer.run.search_arguments(&query.arguments()));
    answer.send(answer.run.search_ended());
    let skipped = index.meta.skipped_pages.len();
    let search = if empty {
        BookSearch::nothing()
    } else {
        let out_dir = ask.out_dir.clone();
        spawn_blocking(move || BookSearch::run(&index, &out_dir, &query)).await??
    };
    answer.send(answer.run.search_result(&search.tool_result(skipped)));
    Ok((search, usage))
}

/// Turns the question into a query with one short call. When that fails, the question itself is the query, unless the answer would fail
/// for the same reason.
async fn rewrite(answer: &Answer<'_>, ask: &Ask, llm: &Llm) -> Result<(Query, Option<CallUsage>), Failure> {
    answer.send(answer.run.step_started("rewrite"));
    let questions = Questions::of(&ask.history);
    let messages = questions.rewrite_messages(SourceLang::of(&ask.out_dir));
    let options = Options { max_tokens: Some(REWRITE_TOKENS), ..Options::default() };
    let mut text = String::new();
    let call = llm.stream(&messages, options, |piece| {
        if text.len() < REWRITE_TOKENS as usize * 64 {
            text += piece; // a model that goes on beyond that does not answer what was asked
        }
    });
    let (usage, reason) = match timeout(REWRITE_TIMEOUT, call).await {
        Ok(Ok(usage)) => (Some(usage), None),
        Ok(Err(error)) if error.stops_run() => return Err(error.into()),
        Ok(Err(error)) => (None, Some(error.to_string())),
        Err(_) => (None, Some(format!("quá {} giây", REWRITE_TIMEOUT.as_secs()))),
    };
    if let Some(reason) = reason {
        log(format!("assist: viết lại câu hỏi lỗi, tìm bằng câu hỏi gốc: {reason}"));
    }
    answer.send(answer.run.step_finished("rewrite"));
    Ok((questions.query(&text), usage))
}

/// Streams the model's answer as the text of the question's answer.
async fn stream(answer: &Answer<'_>, llm: &Llm, messages: &[Value]) -> Result<CallUsage, LlmError> {
    let options = Options { temperature: ANSWER_TEMPERATURE, ..Options::default() };
    llm.stream(messages, options, |text| answer.text(text)).await
}
