//! The finished part of a failed or cancelled run, so that the next one does not pay for it again.
//!
//! `.resume.json` lies in the real output folder:
//!   {"version", "fingerprint", "items": {source_key: {"src", "out", "reviews"?}}, "summary": the glossary's summary answer | null,
//!    "chunks": {sha1 of a chunk of text: [[term, translation], ...]}, "stopped": code of the model error that ended the run | null,
//!    "models": [models of earlier runs whose work is in the file]}
//! Paragraphs (after review and guards) and glossary chunks are added while the run goes. `reviews` are the paragraph's changed and rejected
//! lines of `review.jsonl`, without a run_id: a run that uses the paragraph writes them again as its own, so the report keeps them. A run with
//! the same fingerprint (PDF, pages, glossary, term edits, models, review, version) takes the file over; any other, or a translation from
//! scratch, deletes it, and so does a finished run.
//!
//! One exception: when failed model calls ended the run (`stopped`), the user's way out may be another model, so the next run may use other
//! models and still takes everything over. Work that several models have done (`models`) may change model again, however the last run ended:
//! going back to the first one must not lose it.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::files::{remove_if_there, write_atomic};
use crate::json::{line, text};
use crate::memory::sha1_hex;

pub const FILE_NAME: &str = ".resume.json";
const VERSION: u64 = 1;
/// Keys of the fingerprint; the translation model last.
const MODEL_KEYS: [&str; 3] = ["glossary_model", "review_model", "model"];
/// Writing the whole file after every paragraph would take longer and longer in a book.
const SAVE_EVERY: Duration = Duration::from_secs(1);

#[derive(Default)]
struct State {
    items: Map<String, Value>,
    chunks: Map<String, Value>,
    summary: Option<String>,
    stopped: Option<String>,
    earlier_models: Vec<String>,
    dirty: bool,
    saved: Option<Instant>,
}

/// May be used from many threads.
pub struct Resume {
    pub path: PathBuf,
    fingerprint: Value,
    state: Mutex<State>,
    writing: Mutex<()>,
}

/// An entry of the file with what is known to be good.
fn clean_item(item: &Value) -> Option<Value> {
    let mut clean = json!({"src": item.get("src")?.as_str()?, "out": item.get("out")?.as_str()?});
    let reviews = item.get("reviews").and_then(Value::as_array).into_iter().flatten().filter_map(|review| {
        let mut review = review.as_object()?.clone();
        review.shift_remove("run_id");
        Some(Value::Object(review))
    });
    let reviews: Vec<Value> = reviews.collect();
    if !reviews.is_empty() {
        clean["reviews"] = reviews.into();
    }
    Some(clean)
}

fn clean_chunk(pairs: &Value) -> Option<Value> {
    let pairs = pairs.as_array()?.iter().filter_map(|pair| match pair.as_array()?.as_slice() {
        [term, translation] => Some(json!([text(term), text(translation)])),
        _ => None,
    });
    Some(pairs.collect())
}

fn without_models(fingerprint: &Value) -> Value {
    let mut rest = fingerprint.clone();
    if let Some(rest) = rest.as_object_mut() {
        MODEL_KEYS.iter().for_each(|key| drop(rest.shift_remove(*key)));
    }
    rest
}

fn models_of(fingerprint: &Value) -> Vec<String> {
    MODEL_KEYS.iter().filter_map(|key| Some(fingerprint.get(key)?.as_str()?.to_owned())).collect()
}

fn add_new(models: &mut Vec<String>, more: impl IntoIterator<Item = String>) {
    for model in more {
        if !models.contains(&model) {
            models.push(model);
        }
    }
}

impl Resume {
    /// Nothing is read yet, see [`Self::open`].
    pub fn new(home: &Path, fingerprint: Value) -> Self {
        Self { path: home.join(FILE_NAME), fingerprint, state: Mutex::default(), writing: Mutex::default() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the earlier work over and returns the number of its paragraphs, or deletes it when it does not fit, is broken, or is not wanted
    /// (`fresh`).
    pub fn open(&self, fresh: bool) -> io::Result<usize> {
        let saved = if fresh { None } else { std::fs::read_to_string(&self.path).ok() };
        let saved = saved.and_then(|saved| serde_json::from_str::<Value>(&saved).ok());
        let Some(saved) = saved.filter(|saved| saved["version"] == VERSION && self.takes_over(saved)) else {
            self.discard()?;
            return Ok(0);
        };
        let entries = |key: &str, clean: fn(&Value) -> Option<Value>| -> Map<String, Value> {
            saved[key].as_object().into_iter().flatten().filter_map(|(key, value)| Some((key.clone(), clean(value)?))).collect()
        };
        let mut earlier_models = Vec::new();
        add_new(&mut earlier_models, saved["models"].as_array().into_iter().flatten().filter_map(|model| model.as_str().map(str::to_owned)));
        if saved["fingerprint"] != self.fingerprint {
            add_new(&mut earlier_models, models_of(&saved["fingerprint"]));
        }
        let (items, chunks) = (entries("items", clean_item), entries("chunks", clean_chunk));
        let count = items.len();
        let summary = saved["summary"].as_str().map(str::to_owned);
        *self.state() = State { items, chunks, summary, earlier_models, ..State::default() };
        Ok(count)
    }

    fn takes_over(&self, saved: &Value) -> bool {
        let fingerprint = &saved["fingerprint"];
        let may_change = saved["stopped"].as_str().is_some_and(|code| !code.is_empty())
            || saved["models"].as_array().is_some_and(|models| !models.is_empty());
        *fingerprint == self.fingerprint
            || may_change && fingerprint.is_object() && without_models(fingerprint) == without_models(&self.fingerprint)
    }

    /// Models of earlier runs whose work this one took over, when they differ from its own.
    pub fn earlier_models(&self) -> Vec<String> {
        self.state().earlier_models.clone()
    }

    /// Every model that has worked on this translation; the one that translates now comes last.
    pub fn all_models(&self) -> Vec<String> {
        let mine = models_of(&self.fingerprint);
        let Some(translation_model) = mine.last() else { return self.earlier_models() };
        let mut all: Vec<String> = self.earlier_models().into_iter().filter(|model| !mine.contains(model)).collect();
        add_new(&mut all, mine.iter().filter(|model| *model != translation_model).cloned());
        all.push(translation_model.clone());
        all
    }

    /// Notes the model error that ends the run, so that the next run may go on with another model.
    pub fn stop(&self, code: &str) {
        let mut state = self.state();
        state.stopped = Some(code.to_owned());
        state.dirty = true;
    }

    pub fn len(&self) -> usize {
        self.state().items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.state().items.get(key)?["out"].as_str().map(str::to_owned)
    }

    /// The review lines of a finished paragraph.
    pub fn reviews(&self, key: &str) -> Vec<Value> {
        self.state().items.get(key).and_then(|item| item.get("reviews")?.as_array()).cloned().unwrap_or_default()
    }

    /// Adds a finished paragraph. Without `reviews`, those already there stay as long as the translation is the same.
    pub fn put(&self, key: &str, src: &str, out: &str, reviews: Vec<Value>) {
        let mut state = self.state();
        let (old, mut item) = (state.items.get(key), json!({"src": src, "out": out}));
        if !reviews.is_empty() {
            item["reviews"] = reviews.into();
        } else if let Some(reviews) = old.filter(|old| old["src"] == src && old["out"] == out).and_then(|old| old.get("reviews")) {
            item["reviews"] = reviews.clone();
        }
        if old != Some(&item) {
            state.items.insert(key.to_owned(), item);
            state.dirty = true;
        }
    }

    /// The terms found in a chunk of text.
    pub fn chunk(&self, chunk: &str) -> Option<Vec<(String, String)>> {
        let state = self.state();
        let pairs = state.chunks.get(&sha1_hex(chunk))?.as_array()?;
        Some(pairs.iter().map(|pair| (text(&pair[0]), text(&pair[1]))).collect())
    }

    pub fn put_chunk(&self, chunk: &str, pairs: &[(String, String)]) {
        let mut state = self.state();
        state.chunks.insert(sha1_hex(chunk), json!(pairs));
        state.dirty = true;
    }

    pub fn summary(&self) -> Option<String> {
        self.state().summary.clone()
    }

    pub fn put_summary(&self, answer: &str) {
        let mut state = self.state();
        state.summary = Some(answer.to_owned());
        state.dirty = true;
    }

    /// Writes the file when something changed; without `force` at most once a second.
    pub fn save(&self, force: bool) -> io::Result<()> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let content = {
            let mut state = self.state();
            if !state.dirty || (!force && state.saved.is_some_and(|saved| saved.elapsed() < SAVE_EVERY)) {
                return Ok(());
            }
            state.dirty = false;
            state.saved = Some(Instant::now());
            line(&json!({
                "version": VERSION,
                "fingerprint": self.fingerprint,
                "items": state.items,
                "summary": state.summary,
                "chunks": state.chunks,
                "stopped": state.stopped,
                "models": state.earlier_models,
            }))
        };
        write_atomic(&self.path, &content).inspect_err(|_| self.state().dirty = true)
    }

    /// Forgets everything and deletes the file.
    pub fn discard(&self) -> io::Result<()> {
        *self.state() = State::default();
        remove_if_there(&self.path)
    }
}
