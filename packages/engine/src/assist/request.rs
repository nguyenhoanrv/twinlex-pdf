//! Reads a question. Every key is checked by itself: an unknown one is ignored, a missing one gets its default, and a wrong one has an
//! error of its own.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use twinlex_contracts::assist_request::{AskRequestMode, AskRequestScope, ChatMessageRole};

use super::{Failure, events};
use crate::env::Env;
use crate::json::truthy;
use crate::settings::DEFAULT_MODEL;
use crate::text::{first, strip};

const MAX_MESSAGES: usize = 20;
const MAX_MESSAGES_SENT: usize = 200;
const MAX_MESSAGE_CHARS: usize = 8000;
const MAX_MODEL_CHARS: usize = 200;

/// A question that was checked.
#[derive(Clone, Debug)]
pub struct Ask {
    pub mode: AskRequestMode,
    pub out_dir: PathBuf,
    pub selection: String,
    pub paragraph_id: Option<String>,
    /// The selection is on the side of the original.
    pub from_source: bool,
    /// What the user and the assistant said, the newest at the end.
    pub history: Vec<Message>,
    /// The original PDF, for a question about the whole book.
    pub book: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub by_user: bool,
    pub content: String,
}

impl Message {
    pub fn to_json(&self) -> Value {
        json!({"role": if self.by_user { "user" } else { "assistant" }, "content": self.content})
    }
}

fn bad<T>(message: &str) -> Result<T, Failure> {
    Err(Failure { code: events::BAD_REQUEST, message: message.to_owned() })
}

/// The value of a key; nothing when Python's `if value:` would not hold.
fn given<'a>(request: &'a Value, key: &str) -> Option<&'a Value> {
    request.get(key).filter(|value| truthy(value))
}

fn message(value: &Value) -> Option<Message> {
    let role: ChatMessageRole = value.get("role")?.as_str()?.parse().ok()?;
    Some(Message { by_user: role == ChatMessageRole::User, content: value.get("content")?.as_str()?.to_owned() })
}

pub fn parse(request: &Value) -> Result<Ask, Failure> {
    let Some(mode) = request.get("mode").and_then(Value::as_str).and_then(|mode| mode.parse().ok()) else {
        return bad("mode phải là explain hoặc chat");
    };
    let Some(out_dir) = given(request, "out_dir").and_then(Value::as_str).filter(|folder| Path::new(folder).is_dir()) else {
        return bad("thư mục bản dịch không tồn tại");
    };
    let Some(selection) = given(request, "selection").map_or(Some(""), Value::as_str) else {
        return bad("selection phải là chuỗi");
    };
    let paragraph_id = match request.get("paragraph_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(id)) => Some(id.clone()),
        Some(_) => return bad("paragraph_id phải là chuỗi"),
    };
    let scope = given(request, "scope").map_or(Some(AskRequestScope::Passage), |scope| scope.as_str()?.parse().ok());
    let book = match scope {
        None => return bad("scope phải là passage hoặc book"),
        Some(AskRequestScope::Passage) => None,
        Some(AskRequestScope::Book) if mode != AskRequestMode::Chat => return bad("hỏi cả sách chỉ dùng cho chat"),
        Some(AskRequestScope::Book) => match request.get("pdf").and_then(Value::as_str).filter(|pdf| Path::new(pdf).is_absolute()) {
            None => return bad("hỏi cả sách cần đường dẫn PDF gốc của sách"),
            pdf => pdf.map(PathBuf::from),
        },
    };
    let messages = match given(request, "messages") {
        None => &[][..],
        Some(Value::Array(messages)) if messages.len() <= MAX_MESSAGES_SENT => messages,
        Some(_) => return bad("messages không hợp lệ"),
    };
    let Some(mut history) = messages.iter().map(message).collect::<Option<Vec<_>>>() else {
        return bad("mỗi message cần role user hoặc assistant và content là chuỗi");
    };
    history.retain(|message| !strip(&message.content).is_empty());
    history.drain(..history.len().saturating_sub(MAX_MESSAGES));
    for message in &mut history {
        message.content.truncate(first(&message.content, MAX_MESSAGE_CHARS).len());
    }
    if mode == AskRequestMode::Explain && strip(selection).is_empty() {
        return bad("Explain cần selection");
    }
    if mode == AskRequestMode::Chat && !history.last().is_some_and(|message| message.by_user) {
        return bad("chat cần message cuối của người dùng");
    }
    Ok(Ask {
        mode,
        out_dir: out_dir.into(),
        selection: selection.to_owned(),
        paragraph_id,
        from_source: request.get("side").is_some_and(|side| side == "src"),
        history,
        book,
    })
}

/// The model of the question, else the one a translation would use.
pub fn model(request: &Value, variables: &Env) -> Result<String, Failure> {
    let fallback = || variables.get("TWINLEX_MODEL").filter(|model| !model.is_empty()).unwrap_or(DEFAULT_MODEL);
    let model = given(request, "model").map_or_else(|| Some(fallback()), Value::as_str);
    match model.filter(|model| !strip(model).is_empty() && model.chars().count() <= MAX_MODEL_CHARS) {
        Some(model) => Ok(strip(model).to_owned()),
        None => bad("model không hợp lệ"),
    }
}
