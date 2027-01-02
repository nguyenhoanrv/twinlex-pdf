//! A provider that knows the engine's prompts: it "translates" a text by putting `[VI]` before it.

use std::collections::HashMap;
use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use twinlex_engine::json::line;
use twinlex_engine::review::requests::{Kind, kind_of, parse_json_array, source_of_single, sources_of_batch};

use crate::server::{FakeServer, Reply, Request};

const DRAFT: &str = "=== BẢN NHÁP";
/// Stands in the request that takes terms out of a part of the text.
const EXTRACT: &str = "Output ONLY a valid JSON array of objects";
/// Stands in the instructions of the reading assistant.
const ASSISTANT: &str = "TRỢ LÝ ĐỌC TÀI LIỆU";
const SUMMARY: &str = "Phần đầu tài liệu:";
const REVIEW_OF_TERMS: &str = "Bảng cần soát (JSON):";

#[derive(Clone, Default)]
pub struct Stub {
    /// Put into every translation and every term, so that a test sees which run made them. Letters only.
    pub tag: &'static str,
    /// Put behind every translation.
    pub adds: &'static str,
    /// Found as terms in every part of the text that has them.
    pub terms: &'static [&'static str],
    pub without_price: bool,
    /// The answer for a text with this word is cut at the model's length limit.
    pub cut: Option<&'static str>,
    /// A text with this word comes back as it was.
    pub keeps: Option<&'static str>,
    /// The provider always fails at a request with this word.
    pub fails_at: Option<&'static str>,
    pub delay: Duration,
    /// After this many requests, every other one gets this status: 401, which repeats the key, 402 or 503.
    pub fails_after: Option<(usize, u16)>,
    /// Every request is added to this file, as one line of JSON.
    pub log: Option<PathBuf>,
}

pub struct Provider {
    server: FakeServer,
    tag: Arc<Mutex<&'static str>>,
}

impl Stub {
    pub fn start(self) -> Provider {
        self.start_for(&["localhost"])
    }

    /// Also answers for these hosts, to a gateway that gets `trusting`.
    pub fn start_for(self, hosts: &[&str]) -> Provider {
        self.listen(TcpListener::bind("127.0.0.1:0").unwrap(), hosts)
    }

    pub fn listen(self, listener: TcpListener, hosts: &[&str]) -> Provider {
        let tag = Arc::new(Mutex::new(self.tag));
        let (now, count) = (tag.clone(), AtomicUsize::new(0));
        let server = FakeServer::listen(listener, hosts, move |request| {
            let mut reply = self.reply(request, *now.lock().unwrap(), count.fetch_add(1, Ordering::SeqCst));
            reply.delay = self.delay;
            reply
        });
        Provider { server, tag }
    }

    fn reply(&self, request: &Request, tag: &str, before: usize) -> Reply {
        if request.method != "POST" {
            return Reply::json(404, &json!({}));
        }
        if let Some(log) = &self.log {
            let mut log = std::fs::OpenOptions::new().append(true).create(true).open(log).unwrap();
            let asked = json!({"event": "request", "auth": request.auth, "body": request.body});
            log.write_all(format!("{asked}\n").as_bytes()).unwrap(); // in one piece: requests come at the same time
        }
        if let Some((_, status)) = self.fails_after.filter(|(count, _)| before >= *count) {
            let message = match status {
                402 => "Insufficient credits. Add more at https://example.test/credits.".to_owned(),
                503 => "Service temporarily unavailable".to_owned(),
                _ => {
                    let key = request.auth.trim_start_matches("Bearer ");
                    format!("Incorrect API key provided: {key}. You can find your API key at https://example.test/keys.")
                }
            };
            let code = if status == 401 { json!("invalid_api_key") } else { json!(status) };
            return Reply::json(status, &json!({"error": {"message": message, "code": code}}));
        }
        let text = content(&request.body);
        if self.fails_at.is_some_and(|word| text.contains(word)) {
            return Reply::json(500, &json!({"error": {"message": "Internal error", "code": 500}}));
        }
        let mut answer = self.answer(&text, tag);
        let is_cut = self.cut.is_some_and(|word| !text.contains(DRAFT) && sources(&text).iter().any(|source| source.contains(word)));
        if is_cut {
            answer = answer.chars().take(answer.chars().count() / 2).collect();
        }
        let (read, written) = (text.chars().count(), answer.chars().count());
        let mut usage = json!({"prompt_tokens": read / 4, "completion_tokens": written / 4, "total_tokens": (read + written) / 4});
        if !self.without_price {
            usage["cost"] = ((read as f64 * 0.28 + written as f64 * 0.42) / 4e6).into();
        }
        let piece = |choice: Value| json!({"id": "x", "object": "chat.completion.chunk", "created": 1, "model": "stub", "choices": [choice]});
        let words = if text.contains(ASSISTANT) { answer.split_inclusive(' ').collect() } else { vec![&*answer] };
        let said = |word: &str| format!("data: {}\n\n", piece(json!({"index": 0, "delta": {"content": word}, "finish_reason": null})));
        let said: String = words.into_iter().map(said).collect();
        let mut last = piece(json!({"index": 0, "delta": {}, "finish_reason": if is_cut { "length" } else { "stop" }}));
        last["usage"] = usage;
        let mut reply = Reply::new(200, format!("{said}data: {last}\n\ndata: [DONE]\n\n"));
        if text.contains("[SLOW]") {
            reply.pause = Duration::from_millis(300);
        }
        reply
    }

    fn answer(&self, text: &str, tag: &str) -> String {
        let adds = self.adds;
        let keeps = |source: &str| self.keeps.is_some_and(|word| source.contains(word));
        let vi = |source: &str| if keeps(source) { source.to_owned() } else if tag.is_empty() { format!("[VI] {source}{adds}") } else { format!("[VI] {tag} {source}{adds}") };
        if text.contains(ASSISTANT) {
            let asked: String = text.trim().lines().last().unwrap_or_default().chars().take(80).collect();
            return format!("Trả lời thử nghiệm cho: {asked}. ý1 ý2 ý3 ý4 ý5 ý6 ý7 ý8");
        }
        if text.contains(DRAFT) {
            return text.rsplit_once("===").unwrap().1.trim().to_owned(); // the draft is good
        }
        match kind_of(text) {
            Some(Kind::Batch) => {
                let output = |(id, source): (&String, &Value)| {
                    let id = id.parse::<u64>().map_or_else(|_| json!(id), Value::from);
                    json!({"id": id, "output": vi(source.as_str().unwrap())})
                };
                return line(&sources_of_batch(text).iter().map(output).collect());
            }
            Some(Kind::Single) => return vi(source_of_single(text)),
            None => {}
        }
        if text.contains(EXTRACT) && !self.terms.is_empty() {
            let part = text.rsplit_once("Text:\n```\n").unwrap().1.to_lowercase();
            let found = self.terms.iter().filter(|term| part.contains(&term.to_lowercase()));
            let target = |term: &str| if tag.is_empty() { format!("vi {term}") } else { format!("{term}-{tag}") };
            return line(&found.map(|term| json!({"src": term, "tgt": target(term)})).collect());
        }
        if text.contains(SUMMARY) {
            return line(&json!({"domain": "thử nghiệm", "summary": "Tài liệu thử nghiệm."}));
        }
        if let Some((_, table)) = text.split_once(REVIEW_OF_TERMS) {
            let mut terms = parse_json_array(table).unwrap_or_default();
            terms.iter_mut().for_each(|term| term["action"] = "keep".into());
            return line(&terms.into());
        }
        "[]".into()
    }
}

/// What a request says, all of its messages.
fn content(body: &Value) -> String {
    let messages = body["messages"].as_array().unwrap();
    messages.iter().map(|message| message["content"].as_str().unwrap()).collect::<Vec<_>>().join("\n\n")
}

fn sources(text: &str) -> Vec<String> {
    match kind_of(text) {
        Some(Kind::Batch) => sources_of_batch(text).values().map(|source| source.as_str().unwrap().to_owned()).collect(),
        Some(Kind::Single) => vec![source_of_single(text).to_owned()],
        None => Vec::new(),
    }
}

impl Provider {
    pub fn url(&self) -> String {
        self.server.url("/v1")
    }

    pub fn tag(&self, tag: &'static str) {
        *self.tag.lock().unwrap() = tag;
    }

    /// The text of every request so far.
    pub fn requests(&self) -> Vec<String> {
        self.server.requests().iter().map(|request| content(&request.body)).collect()
    }

    pub fn bodies(&self) -> Vec<Value> {
        self.server.requests().into_iter().map(|request| request.body).collect()
    }

    pub fn count(&self) -> usize {
        self.server.requests().len()
    }

    /// The `Authorization` headers that came, each once.
    pub fn auths(&self) -> Vec<String> {
        let mut auths = self.server.auths();
        auths.sort();
        auths.dedup();
        auths
    }

    pub fn hosts(&self) -> Vec<String> {
        self.server.hosts()
    }

    pub fn trusting(&self) -> HashMap<&'static str, String> {
        self.server.trusting().into()
    }
}

pub fn extracts(request: &str) -> bool {
    request.contains(EXTRACT)
}

/// Pass 0 reads the beginning of the document to know what it is about; it does not translate it.
pub fn summarises(request: &str) -> bool {
    request.contains(SUMMARY)
}
