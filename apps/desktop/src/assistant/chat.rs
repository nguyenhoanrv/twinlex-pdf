//! The questions and answers about one document, kept in the `chat.json` of its translation.

use std::collections::HashMap;
use std::sync::LazyLock;

use desktop_core::assist::{AskRequest, AssistMode, ChatMessage};
use desktop_core::contracts::assist_request::AskRequestScope;
use desktop_core::contracts::chat::{ChatCitation, ChatEntry, ChatFile, ChatRole, ChatScope};
use desktop_core::recents::now_iso;
use gpui_kit::{Context, Entity, SharedString, Subscription};
use regex::Regex;

use super::answer::{Answer, Searching, Stage};
use crate::notes::Status;
use crate::reader::Side;
use crate::state::AppState;

/// What is sent along with a question. The core cuts at the same lengths.
const MOST_SENT: usize = 20;
pub const LONGEST_QUESTION: usize = 8000;
const LONGEST_QUOTE: usize = 4000;

/// What is kept: the oldest goes first.
const MOST_KEPT: usize = 1000;
/// The backend refuses a file over 8 MB.
const LARGEST_FILE: usize = 7 * 1024 * 1024;

/// The question an explanation answers, when the conversation goes on from it.
pub const EXPLAIN: &str = "Giải thích phần tôi đang chọn.";

/// A number of a passage in an answer: `[3]`, or several of them, `[1, 4]`.
pub static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[(\d{1,4}(?:\s*,\s*\d{1,4})*)\]").expect("a valid pattern"));

/// The core takes the first `"` with a blank line after it for the end of a quote: what the document says after one of its own would count
/// as the reader's words.
fn without_blank_lines(text: &str) -> String {
    static BLANK_LINES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\r?\n\s*\n").expect("a valid pattern"));
    BLANK_LINES.replace_all(text, "\n").into_owned()
}

pub fn numbers(marker: &str) -> impl Iterator<Item = u32> {
    marker.split(',').filter_map(|n| n.trim().parse().ok())
}

/// The passage a question is about.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    pub quote: String,
    pub paragraph: Option<String>,
    pub side: Side,
}

/// A line of the conversation. The answers of this session keep how they came to be.
pub struct Item {
    pub entry: ChatEntry,
    pub answer: Option<(Entity<Answer>, Subscription)>,
    /// Not kept in the file and not sent along: it failed, or is not over.
    pub loose: bool,
}

pub struct Chat {
    out_dir: String,
    status: Status,
    items: Vec<Item>,
}

fn entry(role: ChatRole, content: String) -> ChatEntry {
    ChatEntry { citations: Vec::new(), content, created_at: now_iso(), id: new_id(), paragraph_id: None, quote: None, role, scope: None }
}

/// No two are the same, also of different documents: the core tells questions apart by it.
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("c{:x}{:x}", now.as_micros(), NEXT.fetch_add(1, Ordering::Relaxed))
}

pub fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// The core no longer has the passages of an earlier answer: its numbers become pages, or they would be taken for the ones of new passages.
pub fn with_pages(text: &str, citations: &[ChatCitation]) -> String {
    let pages: HashMap<u32, u32> = citations.iter().map(|c| (c.n, c.page)).collect();
    let replaced = MARKER.replace_all(text, |found: &regex::Captures| {
        let cited: Option<Vec<String>> = numbers(&found[1]).map(|n| pages.get(&n).map(|page| format!("tr.{page}"))).collect();
        cited.map_or_else(|| found[0].to_owned(), |pages| format!("[{}]", pages.join(", ")))
    });
    replaced.into_owned()
}

/// The end of the conversation as it is sent: it starts with a question.
pub fn sent(entries: &[&ChatEntry]) -> Vec<ChatMessage> {
    let said: Vec<_> = entries.iter().filter(|e| !e.content.trim().is_empty()).collect();
    let recent = &said[said.len().saturating_sub(MOST_SENT)..];
    let start = recent.iter().position(|e| e.role == ChatRole::User).unwrap_or(recent.len());
    let message = |e: &ChatEntry| {
        let content = match (e.role, &e.quote) {
            (ChatRole::User, Some(quote)) => format!("Trích đoạn: \"{}\"\n\n{}", cut(&without_blank_lines(quote), LONGEST_QUOTE), e.content),
            (ChatRole::User, None) => e.content.clone(),
            (ChatRole::Assistant, _) => with_pages(&e.content, &e.citations),
        };
        ChatMessage { role: e.role, content: cut(&content, LONGEST_QUESTION) }
    };
    recent[start..].iter().map(|e| message(e)).collect()
}

/// The newest entries that fit into the file.
pub fn kept(mut entries: Vec<ChatEntry>) -> Vec<ChatEntry> {
    entries.drain(..entries.len().saturating_sub(MOST_KEPT));
    let mut room = LARGEST_FILE;
    let fits = |entry: &&ChatEntry| {
        let size = serde_json::to_vec(entry).map_or(usize::MAX, |json| json.len() + 1);
        room.checked_sub(size).is_some_and(|left| {
            room = left;
            true
        })
    };
    let count = entries.iter().rev().take_while(fits).count();
    entries.drain(..entries.len() - count);
    entries
}

impl Chat {
    pub fn open(out_dir: &str, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx).read(cx);
        let (backend, dir) = (state.backend().clone(), out_dir.to_owned());
        let loading = state.run_after_saves(async move { backend.load_chat(dir).await });
        cx.spawn(async move |this, cx| {
            let loaded = loading.await;
            let _ = this.update(cx, |this, cx| {
                match loaded {
                    Ok(file) => {
                        let items = file.0.messages.into_iter().map(|entry| Item { entry, answer: None, loose: false });
                        this.items.splice(0..0, items);
                        this.status = Status::Ready;
                    }
                    Err(why) => this.status = Status::Broken(why.into()),
                }
                cx.notify();
            });
        })
        .detach();
        Self { out_dir: out_dir.into(), status: Status::Loading, items: Vec::new() }
    }

    pub fn out_dir(&self) -> &str {
        &self.out_dir
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The answer that is being written.
    pub fn answering(&self, cx: &gpui_kit::App) -> Option<&Entity<Answer>> {
        self.items.last()?.answer.as_ref().map(|(answer, _)| answer).filter(|answer| answer.read(cx).is_open())
    }

    /// The quote of a question, unless the question before it has the same one.
    pub fn quote_of(&self, index: usize) -> Option<&str> {
        let entry = &self.items.get(index)?.entry;
        let quote = entry.quote.as_deref().filter(|_| entry.role == ChatRole::User)?;
        let before = self.items[..index].iter().rev().map(|item| &item.entry).find(|e| e.role == ChatRole::User);
        before.is_none_or(|e| (&e.quote, &e.paragraph_id) != (&entry.quote, &entry.paragraph_id)).then_some(quote)
    }

    fn save(&self, cx: &mut Context<Self>) {
        if self.status != Status::Ready {
            return;
        }
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let entries = self.items.iter().filter(|item| !item.loose).map(|item| item.entry.clone()).collect();
        let (dir, file) = (self.out_dir.clone(), ChatFile { version: 2, messages: kept(entries) });
        state.update(cx, |state, cx| {
            state.save(format!("chat {dir}"), "Không lưu được lịch sử hỏi đáp (chat.json)", cx, move || {
                let (backend, dir, file) = (backend.clone(), dir.clone(), file.clone());
                async move { backend.save_chat(dir, file).await }
            })
        });
    }

    /// Asks about `passage`, or about the whole book. One question at a time.
    pub fn ask(&mut self, question: &str, passage: Option<Passage>, scope: ChatScope, cx: &mut Context<Self>) {
        let question = question.trim();
        if question.is_empty() || self.status != Status::Ready || self.answering(cx).is_some() {
            return;
        }
        let (paragraph, side) = passage.as_ref().map(|p| (p.paragraph.clone(), p.side)).unzip();
        let paragraph = paragraph.flatten();
        let quote = passage.map(|p| p.quote).filter(|quote| !quote.trim().is_empty());
        let asked = ChatEntry { quote: quote.clone(), paragraph_id: paragraph.clone(), ..entry(ChatRole::User, cut(question, LONGEST_QUESTION)) };
        self.items.push(Item { entry: asked, answer: None, loose: false });
        self.save(cx);

        let said: Vec<&ChatEntry> = self.items.iter().filter(|item| !item.loose).map(|item| &item.entry).collect();
        let request = AskRequest {
            mode: AssistMode::Chat,
            model: String::new(),
            out_dir: self.out_dir.clone(),
            selection: quote.map(|quote| cut(&quote, LONGEST_QUOTE)),
            paragraph_id: paragraph,
            side: side.map(Into::into),
            messages: Some(sent(&said)),
            scope: Some(match scope {
                ChatScope::Book => AskRequestScope::Book,
                ChatScope::Passage => AskRequestScope::Passage,
            }),
        };
        let reply = ChatEntry { scope: Some(scope), ..entry(ChatRole::Assistant, String::new()) };
        let id = reply.id.clone();
        let answer = Answer::ask(id.clone(), request, cx);
        let changed = cx.observe(&answer, move |this, answer, cx| this.follow(&id, &answer, cx));
        self.items.push(Item { entry: reply, answer: Some((answer, changed)), loose: true });
        cx.notify();
    }

    /// Keeps an answer once it is over.
    fn follow(&mut self, id: &str, answer: &Entity<Answer>, cx: &mut Context<Self>) {
        cx.notify();
        let answer = answer.read(cx);
        let Some(item) = self.items.iter_mut().find(|item| item.entry.id == id && item.loose).filter(|_| answer.is_kept()) else { return };
        item.entry.content = answer.text().to_string();
        item.entry.citations = answer.citations().to_vec();
        item.loose = false;
        self.save(cx);
    }

    /// Why the answer of a line failed.
    pub fn failure(item: &Item, cx: &gpui_kit::App) -> Option<SharedString> {
        match item.answer.as_ref()?.0.read(cx).stage() {
            Stage::Failed(why) => Some(why.clone()),
            _ => None,
        }
    }

    /// What the answer of a line may cite.
    pub fn citations<'a>(item: &'a Item, cx: &'a gpui_kit::App) -> &'a [ChatCitation] {
        match &item.answer {
            Some((answer, _)) if matches!(answer.read(cx).searching(), Searching::Done(_)) => answer.read(cx).citations(),
            _ => &item.entry.citations,
        }
    }

    /// Goes on from an explanation, without asking for it again.
    pub fn go_on_from(&mut self, passage: &Passage, explanation: &str, cx: &mut Context<Self>) {
        if self.status != Status::Ready || self.answering(cx).is_some() {
            return;
        }
        let quote = Some(passage.quote.clone()).filter(|quote| !quote.trim().is_empty());
        let asked = ChatEntry { quote, paragraph_id: passage.paragraph.clone(), ..entry(ChatRole::User, EXPLAIN.into()) };
        let reply = ChatEntry { scope: Some(ChatScope::Passage), ..entry(ChatRole::Assistant, explanation.into()) };
        self.items.extend([asked, reply].map(|entry| Item { entry, answer: None, loose: false }));
        self.save(cx);
        cx.notify();
    }

    /// Forgets the whole conversation, and the answer that is being written.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.status == Status::Ready {
            self.items.clear();
            self.save(cx);
            cx.notify();
        }
    }
}
