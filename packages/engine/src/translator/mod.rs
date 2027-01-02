//! Translates the paragraphs BabelDOC asks for: an edit of the user, the partial work of an earlier run, the translation memory, or the
//! model, in this order.
//!
//! An edit always wins. What an unfinished run paid for is newer than the memory of the translation that is there. The memory answers only
//! with `replay`. A reference entry stays as it is. Everything else is drafted by the model and,
//! with the review on, checked by a second call; guards compare the result with the source, and the draft stays when they refuse it.
//!
//! After the first error that no later call can get past (`LlmError::stops_run`), no model is called again. BabelDOC would otherwise leave the
//! remaining paragraphs in the source language and finish as if nothing had happened.

mod draft;
mod list;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::edits::Overrides;
use crate::former_paragraphs::{FormerParagraph, FormerParagraphs};
use crate::json::{line, text};
use crate::llm::{LlmError, TRUNCATED};
use crate::memory::{Memory, source_key};
use crate::merge::Merger;
use crate::ocr::Bounds;
use crate::redact::log;
use crate::resume::Resume;
use crate::review::guards::{have_same_marks, override_problem};
use crate::review::references::is_reference_entry;
use crate::review::requests::{
    Batch, GlossaryRows, Kind, input_of, kind_of, outputs, parse_json_array, source_of_single, sources_of_batch, split_batch, with_glossary_terms,
    with_items,
};
use crate::text::strip;

/// One question, one answer. Every call of a model goes through this, in the run as in the tests.
pub type Model = Arc<dyn Fn(&str) -> Result<String, LlmError> + Send + Sync>;

/// Always counted; others appear once they are used. `reviewed` and `rejected` count requests, the other review counters paragraphs.
pub const COUNTERS: [&str; 12] = [
    "requests",
    "reviewed",
    "changed",
    "rejected",
    "passthrough",
    "errors",
    "override",
    "memory",
    "resume",
    "llm_items",
    "reviewed_items",
    "changed_items",
];

/// A translation that is there already. A paragraph it has must not go back to the source language: where the provider refuses it or cannot
/// answer it in full, the old translation stays.
pub struct Former {
    pub memory: Memory,
    /// The keys of its paragraphs, those the user edited too.
    pub translated: HashSet<String>,
    pub paragraphs: FormerParagraphs,
    /// Its pages are only laid out again, so most runs ask the model for nothing.
    pub is_rebuild: bool,
}

/// What the translation works with. Without a `review` model there is no review.
pub struct Setup {
    pub draft: Model,
    pub review: Option<Model>,
    pub source_lang: String,
    pub memory: Arc<Memory>,
    /// The translation that this run changes.
    pub former: Option<Former>,
    pub overrides: Overrides,
    /// The memory answers, as in a rebuild.
    pub replay: bool,
    pub resume: Option<Arc<Resume>>,
    /// Put into the requests where BabelDOC misses them.
    pub glossary: GlossaryRows,
    /// The document's list of references without whitespace, for Japanese.
    pub reference_region: Option<String>,
    /// `review.jsonl`, and the run each of its lines belongs to.
    pub review_log: Option<PathBuf>,
    pub run_id: String,
    pub merger: Option<Merger>,
}

impl Setup {
    /// An English document, without anything that answers in place of the model.
    pub fn new(draft: Model, review: Option<Model>) -> Self {
        Self {
            draft,
            review,
            source_lang: "en".into(),
            memory: Arc::new(Memory::new(None, "en")),
            former: None,
            overrides: Overrides::new(),
            replay: false,
            resume: None,
            glossary: GlossaryRows::new(),
            reference_region: None,
            review_log: None,
            run_id: String::new(),
            merger: None,
        }
    }
}

#[derive(Default)]
struct State {
    counts: IndexMap<&'static str, u64>,
    stop_error: Option<LlmError>,
    file_error: Option<io::Error>,
    /// Of the newest call.
    last_error: Option<LlmError>,
    /// Some call succeeded.
    answered: bool,
    /// The paragraphs whose request failed, by key, the newest error last.
    unanswered: IndexMap<String, (String, LlmError)>,
    /// Why a paragraph kept its old translation, unless the model works and only ran into its limit.
    kept_because: Option<LlmError>,
    /// Why an edit of the user was not used, by key.
    rejected: IndexMap<String, &'static str>,
    /// The source texts that were read a little differently before, by the keys of the new ones.
    read_before: HashMap<String, String>,
    /// Review lines of paragraphs that are not finished yet.
    pending_reviews: HashMap<String, Vec<Value>>,
    /// Paragraphs whose review lines were taken over from the partial work.
    replayed: HashSet<String>,
}

/// May be asked from many threads at once.
pub struct Translator {
    setup: Setup,
    state: Mutex<State>,
}

impl Translator {
    pub fn new(setup: Setup) -> Self {
        let counts = COUNTERS.iter().map(|name| (*name, 0)).collect();
        Self { setup, state: Mutex::new(State { counts, ..State::default() }) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn count(&self, counter: &'static str, more: usize) {
        *self.state().counts.entry(counter).or_default() += more as u64;
    }

    pub fn memory(&self) -> &Memory {
        &self.setup.memory
    }

    /// How often each thing happened: `proxy_stats` of `result.json`.
    pub fn stats(&self) -> Map<String, Value> {
        self.state().counts.iter().map(|(name, count)| ((*name).to_owned(), (*count).into())).collect()
    }

    pub fn stat(&self, counter: &str) -> u64 {
        self.state().counts.get(counter).copied().unwrap_or(0)
    }

    /// The error after which no model is called any more.
    pub fn stop_error(&self) -> Option<LlmError> {
        self.state().stop_error.clone()
    }

    pub fn last_error(&self) -> Option<LlmError> {
        self.state().last_error.clone()
    }

    /// The paragraphs of the translation that this run changes.
    pub fn former_paragraphs(&self) -> Option<&FormerParagraphs> {
        self.setup.former.as_ref().map(|former| &former.paragraphs)
    }

    /// Looks among the former paragraphs of a page (from 0) for texts that were read from it just now: for each its places (see
    /// [`FormerParagraphs::find`]), the text as one reads it, and as the model gets it.
    pub fn find_former(&self, page: usize, read: &[([Bounds; 2], String, String)]) {
        let Some(former) = self.former_paragraphs() else { return };
        let texts: Vec<([Bounds; 2], &str)> = read.iter().map(|(places, text, _)| (*places, text.as_str())).collect();
        for ((_, _, source), found) in read.iter().zip(former.find(page, &texts)) {
            found.inspect(|found| self.take_for(source, found));
        }
    }

    /// Takes `source`, which was read from the page just now, for the paragraph `former`: from here on its edit and its translation are found,
    /// and everything is kept under its key. Does nothing when the texts are the same, when another paragraph has the new text, or when the
    /// old translation would not fit its formulas.
    pub fn take_for(&self, source: &str, former: &FormerParagraph) {
        let key = source_key(source);
        let is_known = self.setup.overrides.contains_key(&key) || self.former_paragraphs().is_some_and(|all| all.has(&key));
        if !is_known && have_same_marks(source, &former.raw) {
            self.state().read_before.entry(key).or_insert_with(|| former.raw.clone());
        }
    }

    /// The source as the translation that is there has it.
    fn as_before<'a>(&self, source: &'a str) -> Cow<'a, str> {
        let before = self.state().read_before.get(&source_key(source)).cloned();
        before.map_or(Cow::Borrowed(source), Cow::Owned)
    }

    /// Gives the records of paragraphs that were read a little differently their former names and texts, by which the edits know them.
    pub fn name_as_before(&self, records: &mut [Value]) {
        let Some(former) = self.former_paragraphs() else { return };
        let read_before = self.state().read_before.clone();
        let mut used: HashSet<String> = HashSet::new();
        for record in records {
            let Some(raw) = record["source_key"].as_str().and_then(|key| read_before.get(key)) else { continue };
            let (key, page) = (source_key(raw), record["page"].as_u64().unwrap_or(0) as usize);
            if let Some(found) = former.on_page(page.wrapping_sub(1), &key).filter(|found| used.insert(found.id.clone())) {
                record["id"] = found.id.as_str().into();
                record["src_text"] = found.text.as_str().into();
            }
            record["source_key"] = key.into();
            record["src_raw"] = raw.as_str().into();
        }
    }

    /// Whether the user has written a translation of this text by hand.
    pub fn is_edited(&self, source: &str) -> bool {
        self.setup.overrides.contains_key(&source_key(&self.as_before(source)))
    }

    /// Source keys of the user's edits that the guard refused, with the reasons.
    pub fn rejected_edits(&self) -> Vec<(String, &'static str)> {
        self.state().rejected.iter().map(|(key, reason)| (key.clone(), *reason)).collect()
    }

    /// Calls a model, unless the run is stopped.
    fn complete(&self, model: &Model, prompt: &str) -> Result<String, LlmError> {
        if let Some(error) = self.stop_error() {
            return Err(error);
        }
        let answer = model(prompt);
        let mut state = self.state();
        match &answer {
            Ok(_) => (state.last_error, state.answered) = (None, true),
            Err(error) => {
                state.last_error = Some(error.clone());
                if error.code.as_deref() == Some(TRUNCATED) {
                    *state.counts.entry("truncated").or_default() += 1;
                }
                if error.stops_run() {
                    state.stop_error.get_or_insert_with(|| error.clone());
                }
            }
        }
        answer
    }

    /// The translation of a paragraph that needs no model, and the counter for where it came from.
    fn known(&self, source: &str) -> Option<(String, &'static str)> {
        let source = &*self.as_before(source);
        let (key, source) = (source_key(source), strip(source));
        if let Some(edit) = self.setup.overrides.get(&key) {
            match override_problem(Some(source), edit) {
                None => return Some((edit.clone(), "override")),
                Some(reason) => drop(self.state().rejected.entry(key.clone()).or_insert(reason)),
            }
        }
        if let Some((resume, found)) = self.setup.resume.as_ref().and_then(|resume| Some((resume, resume.get(&key)?))) {
            if self.state().replayed.insert(key.clone()) {
                resume.reviews(&key).into_iter().for_each(|review| self.write_review(review));
            }
            self.setup.memory.put(&key, source, &found); // the memory holds the whole document when the run ends
            return Some((found, "resume"));
        }
        if let Some(found) = self.setup.memory.get(&key).filter(|_| self.setup.replay) {
            return Some((found, "memory"));
        }
        self.is_reference(source).then(|| {
            self.remember(source, source);
            (source.to_owned(), "reference")
        })
    }

    fn is_reference(&self, source: &str) -> bool {
        !source.is_empty() && is_reference_entry(source, &self.setup.source_lang, self.setup.reference_region.as_deref())
    }

    /// Puts a finished paragraph into the memory and the partial work.
    pub fn remember(&self, source: &str, translation: &str) {
        let source = &*self.as_before(source);
        let (key, source) = (source_key(source), strip(source));
        self.setup.memory.put(&key, source, translation);
        if let Some(resume) = &self.setup.resume {
            let reviews = self.state().pending_reviews.remove(&key).unwrap_or_default();
            resume.put(&key, source, translation, reviews);
        }
    }

    /// Keeps what was drawn on a picture without asking this translator, unless the memory has a translation. An edit is not what the model
    /// said: without it, its paragraph is asked for.
    pub fn remember_drawn(&self, source: &str, translation: &str) {
        if !self.is_edited(source) && self.setup.memory.get(&source_key(&self.as_before(source))).is_none() {
            self.remember(source, translation);
        }
    }

    /// Adds a line to `review.jsonl`. The line of a paragraph also goes into the partial work, once the paragraph is finished.
    fn log_review(&self, mut review: Value) {
        review["ts"] = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64().into();
        if let (Some(key), Some(_)) = (review["source_key"].as_str(), &self.setup.resume) {
            self.state().pending_reviews.entry(key.to_owned()).or_default().push(review.clone());
        }
        self.write_review(review);
    }

    fn write_review(&self, mut review: Value) {
        let Some(path) = &self.setup.review_log else { return };
        review["run_id"] = self.setup.run_id.as_str().into();
        let text = line(&review) + "\n";
        let _one_at_a_time = self.state();
        let written = OpenOptions::new().append(true).create(true).open(path).and_then(|mut file| file.write_all(text.as_bytes()));
        if let Err(e) = written {
            log(format!("   cảnh báo: không ghi được {}: {e}", path.display()));
        }
    }

    /// Notes paragraphs that got no answer: BabelDOC leaves them in the source language.
    pub fn fail(&self, sources: impl IntoIterator<Item = String>, error: &LlmError) {
        let sources: Vec<String> = sources.into_iter().map(|source| self.as_before(&source).into_owned()).collect();
        let mut state = self.state();
        for source in sources {
            let key = source_key(&source);
            state.unanswered.shift_remove(&key);
            state.unanswered.insert(key, (source, error.clone()));
        }
    }

    /// The error of a run that leaves paragraphs untranslated because requests failed.
    ///
    /// A paragraph that a later request translated does not count, nor one the provider refused for its content or could answer only in part:
    /// asking again would end the same way, and the document could never be finished. But it does count when it was translated before. And
    /// when nothing at all was translated, now or by an earlier run, the fault lies with the model and not with the content; a rebuild only
    /// says so when it wanted a new translation of something.
    pub fn failure(&self) -> Option<LlmError> {
        let failed: Vec<(String, (String, LlmError))> = self.state().unanswered.clone().into_iter().collect();
        let is_left = |(key, (source, _)): &(String, (String, LlmError))| self.setup.memory.get(key).is_none() && self.known(source).is_none();
        let nothing = !self.state().answered && self.setup.resume.as_ref().is_none_or(|resume| resume.is_empty());
        let former = self.setup.former.as_ref();
        let was_translated = |key: &str| former.is_some_and(|former| former.translated.contains(key));
        let is_rebuild = former.is_some_and(|former| former.is_rebuild);
        let is_counted = |(key, (_, error)): &(String, (String, LlmError))| !error.refuses_content() || was_translated(key) || nothing && !is_rebuild;
        let counted = failed.into_iter().filter(|one| is_left(one) && is_counted(one)).map(|(_, (_, error))| error);
        let kept_because = self.state().kept_because.clone().filter(|_| nothing); // on its own: `is_left` needs the state too
        let counted: Vec<LlmError> = counted.chain(kept_because).collect();
        let last = counted.last()?;
        let message = format!("{} đoạn chưa dịch được vì request tới nhà cung cấp bị lỗi: {last}", counted.len());
        Some(LlmError { message, code: Some(last.code.clone().unwrap_or_else(|| "internal".into())), retry_after: None })
    }

    /// The translations `sources` had before this run, when `error` is one that asking again would repeat and all of them had one. They are
    /// not partial work: the next run asks again.
    pub fn take_former(&self, sources: &[&str], error: &LlmError) -> Option<Vec<String>> {
        let memory = &self.setup.former.as_ref().filter(|_| error.refuses_content())?.memory;
        let sources: Vec<Cow<'_, str>> = sources.iter().map(|source| self.as_before(source)).collect();
        let found: Vec<String> = sources.iter().map(|source| memory.get(&source_key(source))).collect::<Option<_>>()?;
        for (source, translation) in sources.iter().zip(&found) {
            self.setup.memory.put(&source_key(source), strip(source), translation);
        }
        if error.code.as_deref() != Some(TRUNCATED) {
            self.state().kept_because = Some(error.clone());
        }
        self.count("former", sources.len());
        Some(found)
    }

    /// Writes what is translated so far.
    fn keep(&self) -> Result<(), LlmError> {
        let saved = self.setup.memory.save(false).and_then(|()| self.setup.resume.as_ref().map_or(Ok(()), |resume| resume.save(false)));
        saved.map_err(|e| {
            let error = LlmError { message: format!("không ghi được phần đã dịch: {e}"), code: None, retry_after: None };
            self.state().file_error = Some(e);
            error
        })
    }

    /// The answer to one request of BabelDOC.
    pub fn answer(&self, request: &str) -> Result<String, LlmError> {
        self.count("requests", 1);
        let request = if self.setup.glossary.is_empty() { request.to_owned() } else { with_glossary_terms(request, &self.setup.glossary) };
        let kind = kind_of(&request);
        let answer = match kind {
            Some(Kind::Single) => self.single(&request),
            Some(Kind::Batch) => self.batch(&request),
            None => self.complete(&self.setup.draft, &request).inspect(|_| self.count("passthrough", 1)),
        };
        if let Err(error) = &answer {
            self.count("errors", 1);
            if !error.stops_run() {
                match kind {
                    Some(Kind::Single) => self.fail([source_of_single(&request).to_owned()], error),
                    Some(Kind::Batch) => {
                        let sources = sources_of_batch(&request);
                        if sources.is_empty() {
                            self.fail([request.clone()], error); // a list that cannot be read
                        } else {
                            self.fail(sources.values().map(text), error);
                        }
                    }
                    None => {}
                }
            }
            return answer;
        }
        self.keep()?;
        answer
    }

    /// The problem with a file that made [`Self::answer`] fail: paying for more answers that cannot be kept makes no sense.
    pub fn take_file_error(&self) -> Option<io::Error> {
        self.state().file_error.take()
    }

    fn single(&self, request: &str) -> Result<String, LlmError> {
        let source = source_of_single(request);
        if let Some((translation, origin)) = self.known(source) {
            self.count(origin, 1);
            return Ok(translation);
        }
        self.count("llm_items", 1);
        let slot = self.setup.merger.as_ref().map(|merger| merger.slots.take()); // BabelDOC has more requests waiting than calls may run
        let translation = match self.translate(request, Kind::Single) {
            Ok(translation) => translation,
            Err(error) => return self.take_former(&[source], &error).map(|former| former.concat()).ok_or(error),
        };
        drop(slot);
        self.remember(source, &translation);
        Ok(translation)
    }

    /// Only the paragraphs nobody has translated yet go to the model.
    fn batch(&self, request: &str) -> Result<String, LlmError> {
        let Some(Batch { items, .. }) = split_batch(request) else {
            self.count("llm_items", 1);
            return self.translate(request, Kind::Batch);
        };
        let id = |item: &Value| text(&item["id"]);
        let mut known: HashMap<String, String> = HashMap::new();
        for item in &items {
            if let Some((translation, origin)) = self.known(&input_of(item)) {
                known.insert(id(item), translation);
                self.count(origin, 1);
            }
        }
        let written = |translations: &HashMap<String, String>| {
            let items = items.iter().map(|item| Some(json!({"id": item["id"], "output": translations.get(&id(item))?})));
            Some(line(&items.collect::<Option<Value>>()?))
        };
        let missing: Vec<Value> = items.iter().filter(|item| !known.contains_key(&id(item))).cloned().collect();
        if missing.is_empty() {
            return Ok(written(&known).unwrap_or_default());
        }
        self.count("llm_items", missing.len());
        let sent = if known.is_empty() { request.to_owned() } else { with_items(request, &missing) };
        let translate = |request: &str| self.translate(request, Kind::Batch);
        let answer = self.setup.merger.as_ref().map_or_else(|| translate(&sent), |merger| merger.submit(&sent, &translate))?;
        let Some(new) = parse_json_array(&answer).filter(|items| !items.is_empty()).and_then(|items| outputs(&items)) else { return Ok(answer) };
        let new: HashMap<String, String> = new.into_iter().collect();
        for item in &missing {
            if let Some(translation) = new.get(&id(item)) {
                self.remember(&input_of(item), translation);
            }
        }
        if known.is_empty() {
            return Ok(answer);
        }
        // when the model dropped paragraphs, the incomplete answer goes back as it is, and BabelDOC asks for each paragraph again
        known.extend(new);
        Ok(written(&known).unwrap_or(answer))
    }
}
