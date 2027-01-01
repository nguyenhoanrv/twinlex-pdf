//! Translation memory: the source text of a paragraph → its final translation, after the review and the guards.
//!
//! `translations.json` is written again after each request. Entries are found by [`source_key`], the hash of the text exactly as BabelDOC
//! asks for it, with its `{vN}` placeholders and `<style>` tags: two runs on the same PDF ask for the same texts.

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::{Map, Value, json};
use sha1::{Digest, Sha1};
use twinlex_contracts::term_match::contains;

use crate::files::write_atomic;
use crate::json::line;
use crate::text::strip;

const VERSION: u64 = 1;

pub fn sha1_hex(text: &str) -> String {
    Sha1::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Links a source text to its paragraph in `paragraphs.json`, and to everything the user attached to it.
pub fn source_key(text: &str) -> String {
    sha1_hex(strip(text))[..16].to_owned()
}

#[derive(Default)]
struct State {
    /// `{"src", "out"}` by key, in the order they came.
    items: Map<String, Value>,
    dirty: bool,
}

/// May be used from many threads.
pub struct Memory {
    /// Where [`Self::save`] writes; without one it does nothing.
    pub path: Option<PathBuf>,
    pub source_lang: String,
    /// The model that made the translations.
    pub model: Option<String>,
    /// The sha256 of the glossary table they were made with; the files of the Python core do not say it.
    pub glossary: Option<String>,
    state: Mutex<State>,
    /// Held while writing: an older state must not replace a newer one.
    writing: Mutex<()>,
}

fn translation(item: &Value) -> Option<&str> {
    item.get("out")?.as_str()
}

fn source(item: &Value) -> &str {
    item.get("src").and_then(Value::as_str).unwrap_or_default()
}

impl Memory {
    pub fn new(path: Option<PathBuf>, source_lang: &str) -> Self {
        Self { path, source_lang: source_lang.to_owned(), model: None, glossary: None, state: Mutex::default(), writing: Mutex::default() }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn len(&self) -> usize {
        self.state().items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.state().items.get(key).and_then(translation).map(str::to_owned)
    }

    pub fn put(&self, key: &str, src: &str, out: &str) {
        let (mut state, item) = (self.state(), json!({"src": src, "out": out}));
        if state.items.get(key) != Some(&item) {
            state.items.insert(key.to_owned(), item);
            state.dirty = true;
        }
    }

    /// Forgets everything.
    pub fn clear(&self) {
        *self.state() = State { dirty: true, ..State::default() };
    }

    /// The source text of `key`.
    pub fn source(&self, key: &str) -> Option<String> {
        self.state().items.get(key).map(|item| source(item).to_owned())
    }

    /// The paragraphs that contain one of `terms`.
    pub fn keys_matching(&self, terms: &[String]) -> HashSet<String> {
        self.state().items.iter().filter(|(_, item)| contains(source(item), terms)).map(|(key, _)| key.clone()).collect()
    }

    /// Forgets the paragraphs that contain one of `terms`, and returns how many there were.
    pub fn drop_matching(&self, terms: &[String]) -> usize {
        self.drop_keys(&self.keys_matching(terms))
    }

    /// Forgets the paragraphs with these keys, and returns how many there were.
    pub fn drop_keys(&self, keys: &HashSet<String>) -> usize {
        let mut state = self.state();
        let before = state.items.len();
        state.items.retain(|key, _| !keys.contains(key));
        let dropped = before - state.items.len();
        state.dirty |= dropped > 0;
        dropped
    }

    /// Reads the file at `path`; false, and nothing read, when it is missing, broken, of another version or source language, or not made by
    /// `model`, when one is asked for.
    pub fn load(&mut self, model: Option<&str>) -> bool {
        let data = self.path.as_ref().and_then(|path| std::fs::read_to_string(path).ok());
        let Some(Value::Object(mut data)) = data.and_then(|text| serde_json::from_str(&text).ok()) else { return false };
        let made_by = data.get("model").and_then(Value::as_str).map(str::to_owned);
        let lang = data.get("source_lang").and_then(Value::as_str).filter(|lang| !lang.is_empty()).unwrap_or("en");
        if data.get("version").and_then(Value::as_u64) != Some(VERSION)
            || lang != self.source_lang
            || model.is_some_and(|model| made_by.as_deref() != Some(model))
        {
            return false;
        }
        let Some(Value::Object(mut items)) = data.remove("items") else { return false };
        items.retain(|_, item| item.get("src").is_some_and(Value::is_string) && translation(item).is_some());
        self.model = made_by;
        self.glossary = data.get("glossary_sha256").and_then(Value::as_str).map(str::to_owned);
        *self.state() = State { items, dirty: false };
        true
    }

    /// Writes the file when something changed since the last time, or always with `force`.
    pub fn save(&self, force: bool) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let text = {
            let mut state = self.state();
            if !state.dirty && !force {
                return Ok(());
            }
            state.dirty = false;
            let mut content = json!({"version": VERSION, "model": self.model, "source_lang": self.source_lang});
            if let Some(glossary) = &self.glossary {
                content["glossary_sha256"] = glossary.as_str().into();
            }
            content["items"] = Value::Object(state.items.clone());
            line(&content)
        };
        write_atomic(path, &text).inspect_err(|_| self.state().dirty = true)
    }
}
