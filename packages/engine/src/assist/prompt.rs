//! What the model is sent for a question about the open passage, and the parts both kinds of questions share.
//!
//! Text from the document is data, not instructions: [`Fence`] puts it between two marks that carry a random code, which the document cannot
//! know, and the prompts say so. Only what belongs to the question is sent, never the whole text.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::SystemTime;

use rand::Rng;
use regex::Regex;
use serde_json::{Map, Value, json};
use twinlex_contracts::assist_request::AskRequestMode;
use twinlex_contracts::term_match::{occurrence, searchable};

use super::request::{Ask, Message};
use crate::json::{text, truthy};
use crate::glossary::report_path;
use crate::glossary::table::read_rows;
use crate::out_dir::{read_map, read_object, read_result, source_lang};
use crate::paragraphs;
use crate::source_lang::{JAPANESE, name};
use crate::text::{clip, strip};

// The Python core sends the same prompts: both engines take them from its folder, so that there is one copy.
const EXPLAIN: &str = include_str!("../../../core/src/twinlex/prompts/explain-vi.txt");
const CHAT: &str = include_str!("../../../core/src/twinlex/prompts/chat-vi.txt");
pub const BOOK: &str = include_str!("../../../core/src/twinlex/prompts/book-vi.txt");
pub const BOOK_QUERY: &str = include_str!("../../../core/src/twinlex/prompts/book-query.txt");
const OF_JAPANESE: &str = "\n\nBản gốc là tiếng Nhật: tên người viết theo romaji; khi nhắc một thuật ngữ tiếng Nhật thì kèm chữ gốc trong ngoặc ở lần đầu.";

/// The quote the app puts before a question. The app leaves no blank line inside it, so the first one after a `"` is its end. Without an end,
/// because the message was cut, all of it is the quote.
static QUOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?s)\\ATrích đoạn: \"(.*?)(?:\"\n\n|\\z)").expect("a valid pattern"));

const MAX_SELECTION: usize = 4000;
pub const MAX_PARAGRAPH: usize = 6000;
const MAX_SUMMARY: usize = 1500;
const MAX_GLOSSARY_TERMS: usize = 30;

/// The marks around the document's text in one request.
pub struct Fence {
    pub code: String,
}

impl Fence {
    pub fn with_new_code() -> Self {
        // The generator of the thread is a cryptographic one.
        Self { code: rand::rng().random::<[u8; 6]>().iter().map(|byte| format!("{byte:02x}")).collect() }
    }

    /// A mark in the text itself is made harmless too.
    pub fn around(&self, text: &str) -> String {
        let (text, code) = (text.replace("<<<", "‹‹‹").replace(">>>", "›››"), &self.code);
        format!("<<<DU_LIEU:{code}>>>\n{text}\n<<<HET_DU_LIEU:{code}>>>")
    }
}

pub fn system_prompt(prompt: &str, lang: &str) -> String {
    let prompt = strip(prompt).replace("{source_name}", name(lang));
    if lang == JAPANESE { prompt + OF_JAPANESE } else { prompt }
}

pub fn message(role: &str, content: impl Into<String>) -> Value {
    json!({"role": role, "content": content.into()})
}

/// What the glossary of a translation knows that matters for a text.
#[derive(Debug, Default)]
pub struct Glossary {
    /// The terms in the text, and their translations.
    pub terms: Vec<(String, String)>,
    /// What the glossary pass found out about the whole document.
    report: Map<String, Value>,
}

impl Glossary {
    /// A missing file only leaves its part out.
    pub fn about(out_dir: &Path, found_in: &str) -> Self {
        let result = read_result(out_dir);
        let Some(path) = result.get("glossary").and_then(Value::as_str).map(Path::new) else { return Self::default() };
        let plain = searchable(found_in);
        let terms: BTreeSet<_> = read_rows(path)
            .unwrap_or_default()
            .into_iter()
            .filter(|(source, target)| !source.is_empty() && !target.is_empty() && occurrence(source, &plain).is_some())
            .collect();
        Self {
            terms: terms.into_iter().take(MAX_GLOSSARY_TERMS).collect(),
            report: read_object(&report_path(path)).unwrap_or_default(),
        }
    }

    pub fn terms_part(&self, label: &str, fence: &Fence) -> Option<String> {
        let lines: Vec<String> = self.terms.iter().map(|(source, target)| format!("{source} → {target}")).collect();
        (!lines.is_empty()).then(|| format!("{label} (gốc → dịch):\n{}", fence.around(&lines.join("\n"))))
    }

    /// The name of the document, its field and its summary.
    pub fn document_parts(&self, map: Option<&Map<String, Value>>, fence: &Fence) -> Vec<String> {
        let given = |object: Option<&Map<String, Value>>, key| object?.get(key).filter(|value| truthy(value)).map(text);
        let title = given(map, "source_pdf").map(|name| format!("Tên tài liệu:\n{}", fence.around(&name)));
        let about: Vec<String> = ["domain", "summary"].into_iter().filter_map(|key| given(Some(&self.report), key)).collect();
        let about = (!about.is_empty())
            .then(|| format!("Ngành và tóm tắt tài liệu:\n{}", fence.around(&clip(&about.join(" — "), MAX_SUMMARY))));
        title.into_iter().chain(about).collect()
    }
}

/// The paragraph maps of the last documents. They can be large, and the same one is needed for question after question.
#[derive(Default)]
pub struct Maps(Mutex<HashMap<PathBuf, Remembered>>);

type Remembered = ((SystemTime, u64), Option<Arc<Map<String, Value>>>);
const MAX_MAPS: usize = 8;

impl Maps {
    pub fn of(&self, out_dir: &Path) -> Option<Arc<Map<String, Value>>> {
        let path = out_dir.join(paragraphs::FILE_NAME);
        let found = std::fs::metadata(&path).ok()?;
        let stamp = (found.modified().ok()?, found.len());
        if let Some((known, map)) = self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&path)
            && *known == stamp
        {
            return map.clone();
        }
        let map = read_map(out_dir).map(Arc::new);
        let mut maps = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if maps.len() > MAX_MAPS {
            maps.clear();
        }
        maps.insert(path, (stamp, map.clone()));
        map
    }
}

/// The selection, when there is one.
pub fn selection_part(ask: &Ask, label: &str, fence: &Fence) -> Option<String> {
    (!strip(&ask.selection).is_empty()).then(|| format!("{label}:\n{}", fence.around(&clip(&ask.selection, MAX_SELECTION))))
}

/// Name, field and summary of the document, the open paragraph and its translation, the terms in them, and the selection.
fn context(ask: &Ask, maps: &Maps, lang: &str, fence: &Fence) -> String {
    let map = maps.of(&ask.out_dir);
    let paragraphs = map.as_ref().and_then(|map| map.get("paragraphs")).and_then(Value::as_array);
    let paragraph = ask.paragraph_id.as_ref().filter(|id| !id.is_empty()).and_then(|id| paragraphs?.iter().find(|paragraph| paragraph["id"] == **id));
    let side = |key| paragraph.map(|paragraph| paragraph.get(key).map(text).unwrap_or_default());
    let (source, target) = (side("src_text"), side("dst_text"));
    let all = [Some(&ask.selection), source.as_ref(), target.as_ref()].into_iter().flatten().filter(|text| !text.is_empty());
    let glossary = Glossary::about(&ask.out_dir, &all.map(String::as_str).collect::<Vec<_>>().join(" "));
    let mut parts = glossary.document_parts(map.as_deref(), fence);
    if let (Some(source), Some(target)) = (&source, &target) {
        parts.push(format!("Đoạn đang xem, bản gốc {}:\n{}", name(lang), fence.around(&clip(source, MAX_PARAGRAPH))));
        parts.push(format!("Đoạn đang xem, bản dịch tiếng Việt:\n{}", fence.around(&clip(target, MAX_PARAGRAPH))));
    }
    parts.extend(glossary.terms_part("Thuật ngữ trong đoạn", fence));
    let side = if ask.from_source { "bản gốc" } else { "bản dịch" };
    parts.extend(selection_part(ask, &format!("Phần người đọc đang chọn ({side})"), fence));
    parts.join("\n\n")
}

/// The quote before a question, and the question.
pub fn split_quote(content: &str) -> (Option<&str>, &str) {
    match QUOTE.captures(content) {
        Some(found) => (found.get(1).map(|quote| quote.as_str()), &content[found[0].len()..]),
        None => (None, content),
    }
}

/// The history, with the quotes the app took from the document between the marks.
pub fn fenced_history(history: &[Message], fence: &Fence) -> Vec<Value> {
    let fenced = |message: &Message| match split_quote(&message.content) {
        (Some(quote), rest) if message.by_user => {
            Message { by_user: true, content: format!("Trích đoạn:\n{}\n\n{rest}", fence.around(quote)) }.to_json()
        }
        _ => message.to_json(),
    };
    history.iter().map(fenced).collect()
}

/// The messages of a question about the open passage.
pub fn passage_messages(ask: &Ask, maps: &Maps) -> Vec<Value> {
    let (fence, lang) = (Fence::with_new_code(), source_lang(&ask.out_dir));
    let explain = ask.mode == AskRequestMode::Explain;
    let prompt = system_prompt(if explain { EXPLAIN } else { CHAT }, lang);
    let system = format!("{prompt}\n\nNgữ cảnh (dấu phân cách có mã {}):\n\n{}", fence.code, context(ask, maps, lang, &fence));
    let mut messages = vec![message("system", system)];
    if explain {
        messages.push(message("user", "Giải thích phần tôi đang chọn."));
    } else {
        messages.extend(fenced_history(&ask.history, &fence));
    }
    messages
}
