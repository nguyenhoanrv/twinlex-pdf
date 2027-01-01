//! What the assistant writes: one AG-UI event per line, in the envelope `{id, event}` (packages/contracts/schema/assist-event.schema.json).

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::Failure;
use crate::book::Progress;
use crate::redact::redact;

/// Codes of `RUN_ERROR`. The app adds `interrupted`, when this process stops under a question.
pub const CANCELLED: &str = "cancelled";
pub const BAD_REQUEST: &str = "bad_request";
pub const BUSY: &str = "busy";
pub const TIMEOUT: &str = "timeout";
pub const LLM_FAILED: &str = "llm";
pub const INDEX_FAILED: &str = "book_index";
pub const INTERNAL: &str = "internal";

pub const SEARCH_TOOL: &str = "search_book";

pub fn ready() -> Value {
    json!({"type": "ready", "version": env!("CARGO_PKG_VERSION")})
}

/// An error that belongs to no question.
pub fn session_error(message: &str) -> Value {
    json!({"type": "error", "message": message})
}

/// The AG-UI thread of a question: a conversation belongs to a document, and the path of its folder must not show.
pub fn thread_id(out_dir: &Value) -> String {
    Sha256::digest(out_dir.as_str().unwrap_or_default()).iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

/// The events of one question.
pub struct Run<'a> {
    pub id: &'a str,
}

impl Run<'_> {
    fn line(&self, event: Value) -> Value {
        json!({"id": self.id, "event": event})
    }

    pub fn message_id(&self) -> String {
        format!("{}.answer", self.id)
    }

    fn tool_id(&self) -> String {
        format!("{}.search", self.id)
    }

    pub fn started(&self, thread: &str) -> Value {
        self.line(json!({"type": "RUN_STARTED", "threadId": thread, "runId": self.id}))
    }

    pub fn finished(&self, thread: &str, usage: &Value) -> Value {
        self.line(json!({"type": "RUN_FINISHED", "threadId": thread, "runId": self.id, "result": {"usage": usage}}))
    }

    pub fn error(&self, failure: &Failure) -> Value {
        self.line(json!({"type": "RUN_ERROR", "message": redact(&failure.message), "code": failure.code}))
    }

    pub fn text_start(&self) -> Value {
        self.line(json!({"type": "TEXT_MESSAGE_START", "messageId": self.message_id(), "role": "assistant"}))
    }

    pub fn text(&self, delta: &str) -> Value {
        self.line(json!({"type": "TEXT_MESSAGE_CONTENT", "messageId": self.message_id(), "delta": delta}))
    }

    pub fn text_end(&self) -> Value {
        self.line(json!({"type": "TEXT_MESSAGE_END", "messageId": self.message_id()}))
    }

    pub fn step_started(&self, name: &str) -> Value {
        self.line(json!({"type": "STEP_STARTED", "stepName": name}))
    }

    pub fn step_finished(&self, name: &str) -> Value {
        self.line(json!({"type": "STEP_FINISHED", "stepName": name}))
    }

    pub fn index_progress(&self, progress: Progress) -> Value {
        self.line(json!({
            "type": "ACTIVITY_SNAPSHOT",
            "messageId": format!("{}.index", self.id),
            "activityType": "book_index",
            "content": {"stage": progress.stage.name(), "done": progress.done, "total": progress.total},
            "replace": true,
        }))
    }

    pub fn search_started(&self) -> Value {
        self.line(json!({
            "type": "TOOL_CALL_START",
            "toolCallId": self.tool_id(),
            "toolCallName": SEARCH_TOOL,
            "parentMessageId": self.message_id(),
        }))
    }

    /// `arguments` is JSON, as text.
    pub fn search_arguments(&self, arguments: &str) -> Value {
        self.line(json!({"type": "TOOL_CALL_ARGS", "toolCallId": self.tool_id(), "delta": arguments}))
    }

    pub fn search_ended(&self) -> Value {
        self.line(json!({"type": "TOOL_CALL_END", "toolCallId": self.tool_id()}))
    }

    /// `content` is JSON, as text.
    pub fn search_result(&self, content: &str) -> Value {
        self.line(json!({
            "type": "TOOL_CALL_RESULT",
            "messageId": format!("{}.search-result", self.id),
            "toolCallId": self.tool_id(),
            "content": content,
            "role": "tool",
        }))
    }
}
