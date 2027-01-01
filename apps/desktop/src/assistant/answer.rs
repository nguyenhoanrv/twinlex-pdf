//! One answer of the assistant while it is being written.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use desktop_core::assist::{AskRequest, AssistConfig, CODE_CANCELLED};
use desktop_core::contracts::chat::ChatCitation;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, SharedString, Task};
use serde_json::Value;

use super::Assistant;
use super::search::{INDEX, Indexing, SEARCH, Search};
use crate::state::AppState;
use crate::translate::estimate::usd_text;
use crate::translate::plans::plan_of;

/// Longest answer that is kept.
const LONGEST: usize = 100_000;

/// Without a word for this long the assistant is taken for dead.
pub const SILENCE: Duration = Duration::from_secs(90);

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Waiting,
    Streaming,
    /// The user stopped it, and the core has not confirmed yet.
    Stopping,
    Stopped,
    Done,
    Failed(SharedString),
}

/// The search through the book, for a question about all of it.
#[derive(Clone, Debug, PartialEq)]
pub enum Searching {
    No,
    Running,
    Done(Search),
}

pub struct Answer {
    id: String,
    /// The model that was asked.
    model: Option<String>,
    stage: Stage,
    text: SharedString,
    letters: usize,
    cost_usd: Option<f64>,
    searching: Searching,
    indexing: Option<Indexing>,
    /// Stopping before the question reached the core must still stop it.
    unwanted: Arc<AtomicBool>,
    silence: Task<()>,
}

impl Answer {
    /// Asks. The model of `request` is filled in here. The question is taken back when nobody holds the answer any more.
    pub fn ask(id: String, mut request: AskRequest, cx: &mut App) -> Entity<Self> {
        let state = AppState::global(cx);
        let (model, blocker) = (state.read(cx).model_in_use(), state.read(cx).blocker());
        request.model = model.clone().unwrap_or_default();
        let answer = cx.new(|_| Self {
            id: id.clone(),
            model,
            stage: Stage::Waiting,
            text: SharedString::default(),
            letters: 0,
            cost_usd: None,
            searching: Searching::No,
            indexing: None,
            unwanted: Arc::default(),
            silence: Task::ready(()),
        });
        Assistant::global(cx).update(cx, |assistant, _| assistant.listen(id.clone(), answer.downgrade()));
        answer.update(cx, |answer, cx| {
            cx.on_release(|answer, cx| {
                if answer.is_open() {
                    answer.take_back(cx);
                }
            })
            .detach();
            if let Some(why) = blocker {
                // Whoever asked listens from the next step on.
                cx.spawn(async move |this, cx| {
                    let _ = this.update(cx, |this, cx| this.fail(why, cx));
                })
                .detach();
                return;
            }
            let state = state.read(cx);
            let (backend, unwanted) = (state.backend().clone(), answer.unwanted.clone());
            let config = AssistConfig { env_file: state.env_file(), core_path: state.settings().core_path.clone() };
            let asking = state.run(async move {
                backend.assist_configure(config).await?;
                backend.assist_ask(id.clone(), request).await?;
                if unwanted.load(Ordering::Acquire) {
                    backend.assist_cancel(&id).await?;
                }
                Ok(())
            });
            cx.spawn(async move |this, cx| {
                if let Err(why) = asking.await {
                    let _ = this.update(cx, |this, cx| this.fail(why, cx));
                }
            })
            .detach();
            answer.wait(cx);
        });
        answer
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Waiting | Stage::Streaming | Stage::Stopping)
    }

    pub fn text(&self) -> &SharedString {
        &self.text
    }

    pub fn has_text(&self) -> bool {
        !self.text.trim().is_empty()
    }

    /// It came to an end with something to keep: what had come before the user stopped it counts.
    pub fn is_kept(&self) -> bool {
        matches!(self.stage, Stage::Done | Stage::Stopped) && self.has_text()
    }

    pub fn searching(&self) -> &Searching {
        &self.searching
    }

    pub fn indexing(&self) -> Option<&Indexing> {
        self.indexing.as_ref().filter(|_| self.is_open())
    }

    pub fn citations(&self) -> &[ChatCitation] {
        match &self.searching {
            Searching::Done(search) => &search.passages,
            _ => &[],
        }
    }

    /// Which model answers, and what it took.
    pub fn about(&self) -> String {
        let model = self.model.as_deref().unwrap_or("model trong file cấu hình");
        match (&self.stage, self.cost_usd) {
            (Stage::Waiting | Stage::Streaming | Stage::Stopping, _) => format!("Đang hỏi {model}…"),
            (Stage::Done, Some(usd)) => format!("{model} · {}", usd_text(usd)),
            (Stage::Done, None) => match plan_of(Some(model)) {
                Some(plan) => format!("{model} · dùng gói {}", plan.name),
                None => format!("{model} · chưa rõ giá"),
            },
            _ => model.to_owned(),
        }
    }

    fn end(&mut self, stage: Stage, cx: &mut Context<Self>) {
        if self.is_open() {
            self.stage = stage;
            self.silence = Task::ready(());
            cx.notify();
        }
    }

    /// What goes wrong once the user stopped it does not matter to them.
    fn fail(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        let stage = if self.stage == Stage::Stopping { Stage::Stopped } else { Stage::Failed(why.into()) };
        self.end(stage, cx);
    }

    fn wait(&mut self, cx: &mut Context<Self>) {
        self.silence = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SILENCE).await;
            let _ = this.update(cx, |this, cx| {
                this.take_back(cx);
                this.fail("Trợ lý không phản hồi. Hãy thử lại; nếu vẫn vậy, kiểm tra lõi trong Cài đặt.", cx);
            });
        });
    }

    fn take_back(&self, cx: &mut App) {
        self.unwanted.store(true, Ordering::Release);
        let state = AppState::global(cx).read(cx);
        let (backend, id) = (state.backend().clone(), self.id.clone());
        state.start(async move {
            if let Err(why) = backend.assist_cancel(&id).await {
                eprintln!("cannot stop an answer: {why}");
            }
        });
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.is_open() && self.stage != Stage::Stopping {
            self.stage = Stage::Stopping;
            self.take_back(cx);
            cx.notify();
        }
    }

    fn write(&mut self, more: &str, cx: &mut Context<Self>) {
        let room = LONGEST.saturating_sub(self.letters);
        let more: String = more.chars().take(room).collect();
        if more.is_empty() {
            return;
        }
        self.letters += more.chars().count();
        self.text = format!("{}{more}", self.text).into();
        if self.stage == Stage::Waiting {
            self.stage = Stage::Streaming;
        }
        cx.notify();
    }

    /// An event of the core, in the terms of the AG-UI protocol. What is not known here changes nothing.
    pub(super) fn told(&mut self, event: &Value, cx: &mut Context<Self>) {
        if !self.is_open() {
            return;
        }
        self.wait(cx);
        let text = |key: &str| event[key].as_str().unwrap_or_default();
        match text("type") {
            // A second message goes on under the first.
            "TEXT_MESSAGE_START" if self.has_text() => self.write("\n\n", cx),
            "TEXT_MESSAGE_CONTENT" => self.write(text("delta"), cx),
            "TOOL_CALL_START" if text("toolCallName") == SEARCH => self.searching = Searching::Running,
            "TOOL_CALL_RESULT" if self.searching == Searching::Running => {
                self.searching = Search::parse(text("content")).map_or(Searching::No, Searching::Done);
            }
            "ACTIVITY_SNAPSHOT" if text("activityType") == INDEX => self.indexing = Indexing::parse(&event["content"]),
            "RUN_FINISHED" => {
                self.cost_usd = event["result"]["usage"]["cost_usd"].as_f64();
                self.end(Stage::Done, cx);
            }
            "RUN_ERROR" if text("code") == CODE_CANCELLED => self.end(Stage::Stopped, cx),
            "RUN_ERROR" => {
                let why = Some(text("message")).filter(|why| !why.is_empty()).unwrap_or("Trợ lý báo lỗi.").to_owned();
                self.fail(why, cx);
            }
            _ => return,
        }
        cx.notify();
    }
}
