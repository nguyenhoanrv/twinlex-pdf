//! Puts batches that wait at the same time into one call of the model.
//!
//! BabelDOC cuts its batches at about 200 tokens of source text, while every request carries about 1,700 tokens of rules: most of what is
//! sent is the same text again, and a provider that limits the number of requests is reached early. So a batch is held for a moment, the
//! paragraphs of a few batches go into one list with new ids, and each batch gets its own paragraphs back.
//!
//! Only what differs between batches (hints, glossary rows, paragraphs) is merged. A batch whose paragraphs are missing from the merged
//! answer, or whose merged answer was cut at the length limit, is sent again on its own, so merging cannot lose a paragraph.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Value, json};

use crate::json::{indented, line};
use crate::llm::{LlmError, TRUNCATED};
use crate::review::requests::{BATCH_MARKER, GLOSSARY_HEADER, input_of, outputs, parse_json_array, split_batch};

/// Source characters of one merged call: a longer list makes weaker models skip paragraphs.
const MAX_CHARS: usize = 4500;
/// How long the first batch waits for others; batches answered together also come back together.
const WINDOW: Duration = Duration::from_millis(if cfg!(test) { 1000 } else { 150 });
const HINTS_TITLE: &str = "## Contextual Hints for Better Translation";
const TABLES_TITLE: &str = "## Glossary Tables";

static VARIABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?m)^(?:{HINTS_TITLE}|{TABLES_TITLE})\s*$")).expect("a valid pattern"));
static HINT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^\d+\. (.+)$").expect("a valid pattern"));
static TABLE_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^### Glossary: .+$").expect("a valid pattern"));

/// The final translation of a batch, or why there is none.
pub type Answer = Result<String, LlmError>;

struct Job {
    request: String,
    /// The text before the hints and the glossary: the same in every batch of a run.
    rules: String,
    /// Hints and glossary rows of this batch.
    variable: String,
    items: Vec<Value>,
    tail: String,
}

impl Job {
    fn of(request: &str) -> Option<Self> {
        let batch = split_batch(request)?;
        let end = batch.head.find(BATCH_MARKER)?;
        let cut = VARIABLE.find(batch.head).map_or(end, |found| found.start());
        Some(Self {
            request: request.to_owned(),
            rules: batch.head[..cut].to_owned(),
            variable: batch.head.get(cut..end).unwrap_or_default().to_owned(),
            tail: batch.tail.to_owned(),
            items: batch.items,
        })
    }

    fn chars(&self) -> usize {
        self.items.iter().map(|item| input_of(item).chars().count()).sum()
    }
}

fn add_new<'a>(all: &mut Vec<&'a str>, more: impl Iterator<Item = &'a str>) {
    for one in more {
        if !all.contains(&one) {
            all.push(one);
        }
    }
}

/// One request for all `jobs`. Their paragraphs get the ids 0, 1, 2... in order.
fn merged_request(jobs: &[Job]) -> String {
    let (mut hints, mut rows, mut names, mut items) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for job in jobs {
        add_new(&mut hints, HINT.captures_iter(&job.variable).filter_map(|found| Some(found.get(1)?.as_str())));
        add_new(&mut names, TABLE_NAME.find_iter(&job.variable).map(|found| found.as_str()));
        let is_row = |line: &&str| line.starts_with('|') && !GLOSSARY_HEADER.contains(&format!("{line}\n"));
        add_new(&mut rows, job.variable.lines().filter(is_row));
        for item in &job.items {
            let mut item = item.clone();
            item["id"] = items.len().into();
            items.push(item);
        }
    }
    let mut head = jobs[0].rules.clone();
    if !hints.is_empty() {
        let hints: Vec<String> = (1..).zip(hints).map(|(number, hint)| format!("{number}. {hint}")).collect();
        head += &format!("{HINTS_TITLE}\n{}\n\n\n", hints.join("\n"));
    }
    if !rows.is_empty() {
        let name = names.first().unwrap_or(&"### Glossary");
        head += &format!("{TABLES_TITLE}\n\n{name}\n\n{GLOSSARY_HEADER}{}\n\n\n", rows.join("\n"));
    }
    format!("{head}{BATCH_MARKER}\n\n{}{}", indented(&items.into(), 2), jobs[0].tail)
}

#[derive(Default)]
struct Group {
    jobs: Vec<Job>,
    /// In the order of `jobs`, once the call is over.
    answers: Option<Vec<Answer>>,
    full: bool,
}

/// A group and the signal that it is full or answered.
type Shared = Arc<(Mutex<Group>, Condvar)>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How many calls may run at the same time.
pub struct Slots(Mutex<usize>, Condvar);

pub struct Slot<'a>(&'a Slots);

impl Slots {
    pub fn new(count: usize) -> Self {
        Self(Mutex::new(count.max(1)), Condvar::new())
    }

    /// Waits for a free one; dropping it gives it back.
    pub fn take(&self) -> Slot<'_> {
        let free = self.1.wait_while(lock(&self.0), |free| *free == 0);
        *free.unwrap_or_else(PoisonError::into_inner) -= 1;
        Slot(self)
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *lock(&self.0.0) += 1;
        self.0.1.notify_one();
    }
}

/// One call holds at most `max_requests` batches and runs in a slot; batches that arrive while all slots are taken join the group that waits.
pub struct Merger {
    pub slots: Slots,
    max_requests: usize,
    waiting: Mutex<HashMap<String, Shared>>,
}

impl Merger {
    pub fn new(parallel: usize, max_requests: usize) -> Self {
        Self { slots: Slots::new(parallel), max_requests, waiting: Mutex::default() }
    }

    /// `translate`, which drafts and reviews one request, applied to `request` alone or together with others. Returns when this batch is
    /// answered.
    pub fn submit(&self, request: &str, translate: &dyn Fn(&str) -> Answer) -> Answer {
        let Some(job) = Job::of(request).filter(|_| self.max_requests > 1) else { return translate(request) };
        let key = line(&json!([job.rules, job.tail]));
        let mut waiting = lock(&self.waiting);
        if let Some(shared) = waiting.get(&key).cloned() {
            let mut group = lock(&shared.0);
            if group.jobs.iter().map(Job::chars).sum::<usize>() + job.chars() <= MAX_CHARS {
                let at = group.jobs.len();
                group.jobs.push(job);
                if group.jobs.len() == self.max_requests {
                    waiting.remove(&key);
                    group.full = true;
                    shared.1.notify_all();
                }
                drop(waiting);
                let group = shared.1.wait_while(group, |group| group.answers.is_none()).unwrap_or_else(PoisonError::into_inner);
                return group.answers.as_ref().and_then(|answers| answers.get(at)).cloned().unwrap_or_else(|| Err(no_answer()));
            }
        }
        // the first batch of a group makes the call for all of them
        let shared = Shared::default();
        lock(&shared.0).jobs.push(job);
        waiting.insert(key.clone(), shared.clone());
        drop(waiting);
        let give_up = Answers(&shared);
        drop(wait_until_full(&shared));
        let _slot = self.slots.take();
        {
            let mut waiting = lock(&self.waiting);
            if waiting.get(&key).is_some_and(|group| Arc::ptr_eq(group, &shared)) {
                waiting.remove(&key);
            }
        }
        let jobs = std::mem::take(&mut lock(&shared.0).jobs); // nobody can join any more
        let answers = answer(&jobs, translate);
        let mine = answers.first().cloned().unwrap_or_else(|| Err(no_answer()));
        lock(&shared.0).answers = Some(answers);
        drop(give_up);
        mine
    }
}

fn wait_until_full(shared: &Shared) -> MutexGuard<'_, Group> {
    let until = Instant::now() + WINDOW;
    let waited = shared.1.wait_timeout_while(lock(&shared.0), until.saturating_duration_since(Instant::now()), |group| !group.full);
    waited.unwrap_or_else(PoisonError::into_inner).0
}

/// Wakes the batches that wait for this group, also when making the call panicked.
struct Answers<'a>(&'a Shared);

impl Drop for Answers<'_> {
    fn drop(&mut self) {
        lock(&self.0.0).answers.get_or_insert_default();
        self.0.1.notify_all();
    }
}

fn no_answer() -> LlmError {
    LlmError { message: "lượt gọi gộp không trả lời".into(), code: None, retry_after: None }
}

fn answer(jobs: &[Job], translate: &dyn Fn(&str) -> Answer) -> Vec<Answer> {
    let mut answers: Vec<Option<Answer>> = vec![None; jobs.len()];
    if jobs.len() > 1 {
        match translate(&merged_request(jobs)) {
            Ok(merged) => answers = split_answer(jobs, &merged),
            // the answer of the merged call is longer than that of each batch alone
            Err(error) if error.code.as_deref() == Some(TRUNCATED) => {}
            Err(error) => return vec![Err(error); jobs.len()],
        }
    }
    jobs.iter().zip(answers).map(|(job, answer)| answer.unwrap_or_else(|| translate(&job.request))).collect()
}

/// Each batch's part of a merged answer; `None` where paragraphs are missing.
fn split_answer(jobs: &[Job], merged: &str) -> Vec<Option<Answer>> {
    let good: Vec<Value> = parse_json_array(merged).unwrap_or_default();
    let found: HashMap<String, String> = good.iter().filter_map(|item| outputs(std::slice::from_ref(item))?.pop()).collect();
    let mut next = 0..;
    let mut part = |job: &Job| {
        let ids: Vec<String> = next.by_ref().take(job.items.len()).map(|id: usize| id.to_string()).collect();
        let parts = job.items.iter().zip(&ids).map(|(item, id)| Some(json!({"id": item["id"], "output": found.get(id)?})));
        Some(Ok(line(&parts.collect::<Option<Value>>()?)))
    };
    jobs.iter().map(&mut part).collect()
}
