//! A question about the whole book: the query for the search, and the prompt for the answer.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::prompt::{BOOK, BOOK_QUERY, Fence, Glossary, MAX_PARAGRAPH, Maps, message, selection_part, system_prompt};
use super::request::{Ask, Message};
use crate::book::BookError;
use crate::book::index::{Attached, BookIndex, PER_PAGE, TOP_K, attach_paragraphs};
use crate::book::state::BookState;
use crate::json::line;
use crate::out_dir::SourceLang;
use crate::text::{clip, first, one_line, strip};

/// Passages that are sent when even the best match is below the threshold.
pub const LOW_MATCH_K: usize = 4;
/// Characters of a passage shown in the app's card of the search; the model gets the whole passage.
pub const MAX_EXCERPT: usize = 240;
const MAX_QUESTION: usize = 2000;
const MAX_QUERY: usize = 500;
const MAX_KEYWORDS: usize = 8;
const MAX_KEYWORD: usize = 80;
pub const NOT_FOUND: &str = "Không tìm thấy nội dung này trong sách.";

/// The quote the app puts before a question.
static QUOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?s)\\ATrích đoạn: \"(.*?)\"\n\n").expect("a valid pattern"));
static JSON_OBJECT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)\{.*\}").expect("a valid pattern"));

pub fn low_match_note() -> String {
    format!(
        "\n\nLưu ý: lần tìm này khớp yếu, rất có thể các đoạn dưới đây không chứa câu trả lời. Nếu vậy, trả lời đúng một câu \
         \"{NOT_FOUND}\" và không đoán."
    )
}

/// The quote before a question, and the question.
fn split_quote(content: &str) -> (Option<&str>, &str) {
    match QUOTE.captures(content) {
        Some(found) => (found.get(1).map(|quote| quote.as_str()), &content[found[0].len()..]),
        None => (None, content),
    }
}

/// The history, with the quotes the app took from the book between the marks.
fn fenced_history(history: &[Message], fence: &Fence) -> Vec<Value> {
    let fenced = |message: &Message| match split_quote(&message.content) {
        (Some(quote), rest) if message.by_user => {
            Message { by_user: true, content: format!("Trích đoạn:\n{}\n\n{rest}", fence.around(quote)) }.to_json()
        }
        _ => message.to_json(),
    };
    history.iter().map(fenced).collect()
}

/// What the reader wants to know, without quotes.
pub struct Questions {
    current: String,
    previous: Option<String>,
}

impl Questions {
    pub fn of(history: &[Message]) -> Self {
        let question = |message: &Message| first(strip(split_quote(&message.content).1), MAX_QUESTION).to_owned();
        let mut asked = history.iter().rev().filter(|message| message.by_user).map(question);
        Self { current: asked.next().unwrap_or_default(), previous: asked.next().filter(|question| !question.is_empty()) }
    }

    /// Asks for a query in the language of the book. It holds only the reader's questions, never text of the book.
    pub fn rewrite_messages(&self, lang: SourceLang) -> Vec<Value> {
        let previous = self.previous.as_ref().map(|question| format!("Previous question: {question}\n"));
        vec![
            message("system", strip(BOOK_QUERY).replace("{book_language}", lang.english_name())),
            message("user", format!("{}Question: {}", previous.unwrap_or_default(), self.current)),
        ]
    }

    /// The query in the model's answer, else the questions themselves.
    pub fn query(&self, answer: &str) -> Query {
        let current = &self.current;
        let text = || self.previous.as_ref().map_or_else(|| current.clone(), |previous| format!("{previous} {current}"));
        Query::parse(answer).unwrap_or_else(|| Query { text: text(), keywords: Vec::new() })
    }
}

/// In the language of the book.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub text: String,
    pub keywords: Vec<String>,
}

impl Query {
    /// Nothing when the answer is not the JSON object that was asked for.
    pub fn parse(answer: &str) -> Option<Self> {
        let object: Value = serde_json::from_str(JSON_OBJECT.find(answer)?.as_str()).ok()?;
        let text = one_line(object.get("query")?.as_str()?);
        let words = object.get("keywords").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(strip);
        let keywords = words.filter(|word| !word.is_empty()).take(MAX_KEYWORDS).map(|word| first(word, MAX_KEYWORD).to_owned());
        (!text.is_empty()).then(|| Self { text: first(&text, MAX_QUERY).to_owned(), keywords: keywords.collect() })
    }

    /// As the arguments of the search tool.
    pub fn arguments(&self) -> String {
        line(&json!({"query": self.text, "keywords": self.keywords}))
    }
}

/// What a search found; the passages are numbered from 1 in this order.
#[derive(Debug)]
pub struct BookSearch {
    pub passages: Vec<Attached>,
    pub below_threshold: bool,
    pub top_cosine: f32,
}

impl BookSearch {
    /// Of an index without passages.
    pub fn nothing() -> Self {
        Self { passages: Vec::new(), below_threshold: true, top_cosine: 0.0 }
    }

    /// Blocks.
    pub fn run(index: &BookIndex, out_dir: &Path, query: &Query) -> Result<Self, BookError> {
        let mut found = index.search(&query.text, &query.keywords, TOP_K, PER_PAGE)?;
        if found.below_threshold {
            found.hits.truncate(LOW_MATCH_K);
        }
        let passages = attach_paragraphs(found.hits, &BookState::read(out_dir));
        Ok(Self { passages, below_threshold: found.below_threshold, top_cosine: found.top_cosine })
    }

    /// What the app shows: where each passage is, and how it begins.
    pub fn tool_result(&self, skipped_pages: usize) -> String {
        let passage = |(at, found): (usize, &Attached)| {
            let chunk = &found.chunk;
            let mut item = json!({"n": at + 1, "page": chunk.page, "translated": found.translated, "box": chunk.area});
            if let Some(id) = found.paragraph_id.as_ref().filter(|id| !id.is_empty()) {
                item["paragraph_id"] = id.as_str().into();
            }
            item["excerpt"] = clip(&chunk.text, MAX_EXCERPT).into();
            item
        };
        let passages: Vec<Value> = self.passages.iter().enumerate().map(passage).collect();
        line(&json!({"passages": passages, "skipped_pages": skipped_pages, "below_threshold": self.below_threshold}))
    }

    /// The messages that ask for the answer: the passages of this question, and nothing else of the book.
    pub fn messages(&self, ask: &Ask, maps: &Maps) -> Vec<Value> {
        let (fence, lang) = (Fence::with_new_code(), SourceLang::of(&ask.out_dir));
        let mut system = system_prompt(BOOK, lang);
        if self.below_threshold {
            system += &low_match_note();
        }
        let sources = self.passages.iter().map(|found| found.chunk.text.as_str());
        let translations = self.passages.iter().map(|found| found.dst_text.as_deref().unwrap_or_default());
        let glossary = Glossary::about(&ask.out_dir, &sources.chain(translations).collect::<Vec<_>>().join(" "));
        let mut parts = glossary.document_parts(maps.of(&ask.out_dir).as_deref(), &fence);
        for (at, found) in self.passages.iter().enumerate() {
            let state = if found.translated { "đã dịch" } else { "chưa dịch" };
            let source = fence.around(&clip(&found.chunk.text, MAX_PARAGRAPH));
            let mut part = format!("[{}] Trang {} ({state}), bản gốc {}:\n{source}", at + 1, found.chunk.page, lang.name());
            if let Some(translation) = found.dst_text.as_ref().filter(|text| !text.is_empty()) {
                part += &format!("\nBản dịch tiếng Việt của đoạn tương ứng:\n{}", fence.around(&clip(translation, MAX_PARAGRAPH)));
            }
            parts.push(part);
        }
        parts.extend(glossary.terms_part("Thuật ngữ trong các đoạn", &fence));
        parts.extend(selection_part(ask, "Phần người đọc đang chọn", &fence));
        system += &format!("\n\nCác đoạn tìm được trong sách và ngữ cảnh (dấu phân cách có mã {}):\n\n{}", fence.code, parts.join("\n\n"));
        let mut messages = vec![message("system", system)];
        messages.extend(fenced_history(&ask.history, &fence));
        messages
    }
}
