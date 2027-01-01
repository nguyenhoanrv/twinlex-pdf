//! The ledger of runs, `runs.jsonl` in the output folder: each translation, append or rebuild writes exactly one line, a failed or cancelled
//! one too.
//!
//! `result.json` is overwritten by every rebuild or append, and a failed run keeps no cost, so the app's statistics and estimates read this
//! ledger. It is only appended to. A run refused before it did anything writes nothing. Shape of a line:
//! packages/contracts/schema/runs.schema.json.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::PathBuf;

use chrono::Local;
use serde_json::{Map, Value, json};

use crate::json::{line, round, truthy};
use crate::llm::{Billing, Usage};

pub const LEDGER_FILE: &str = "runs.jsonl";
pub const PASSES: [&str; 3] = ["glossary", "draft", "review"];
/// Always in a line's `timing`, null when the step did not run.
const TIMING_KEYS: [&str; 4] = ["ocr_s", "glossary_s", "translate_s", "map_s"];

pub fn now() -> String {
    Local::now().format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// The start time, which sorts, and a random part, so that two runs in the same second differ.
fn new_run_id() -> String {
    format!("{}-{:06x}", Local::now().format("%Y%m%dT%H%M%S"), rand::random::<u32>() >> 8)
}

/// What the passes cost together: 0 while none has called a model, null when one has an unknown price.
pub fn cost<'a>(usages: impl IntoIterator<Item = &'a Usage>) -> Value {
    let mut costs = usages.into_iter().filter(|usage| usage.calls > 0).map(|usage| usage.cost_usd).peekable();
    if costs.peek().is_none() {
        return 0.into();
    }
    costs.sum::<Option<f64>>().map(|sum| round(sum, 6)).into()
}

/// `plan` when some pass was paid by a subscription: a null cost then means "no price of its own", not "unknown".
pub fn billing<'a>(usages: impl IntoIterator<Item = &'a Usage>) -> Billing {
    let plan = usages.into_iter().any(|usage| usage.calls > 0 && usage.billing == Billing::Plan);
    if plan { Billing::Plan } else { Billing::Api }
}

/// One run of the `translate` command, from its start to its line in the ledger.
#[derive(Clone, Debug)]
pub struct Run {
    pub run_id: String,
    /// `translate`, `append` or `rebuild`.
    pub kind: &'static str,
    /// The real output folder: an append or a rebuild works in a temporary one.
    pub home: Option<PathBuf>,
    pub started_at: String,
    pub model: Option<String>,
    /// `None` with the review off.
    pub review_model: Option<String>,
    pub pages: String,
    pub page_count: u64,
    /// Characters of the text layer of those pages.
    pub chars: u64,
    /// What each pass that was set up has used, by its name in [`PASSES`].
    pub usage: Vec<(&'static str, Usage)>,
    /// The content of `result.json` so far.
    pub result: Value,
    /// Time spent downloading files the run needed first, which is not translation.
    pub download_s: f64,
    /// The input was accepted and the work began.
    pub started: bool,
}

impl Run {
    pub fn new(kind: &'static str, home: Option<PathBuf>) -> Self {
        Self {
            run_id: new_run_id(),
            kind,
            home,
            started_at: now(),
            model: None,
            review_model: None,
            pages: String::new(),
            page_count: 0,
            chars: 0,
            usage: Vec::new(),
            result: Value::Null,
            download_s: 0.0,
            started: false,
        }
    }

    fn record(&self, status: &str) -> Value {
        let usages = || self.usage.iter().map(|(_, usage)| usage);
        let of_pass = |pass| usage_of(&self.usage, pass).to_json();
        let mut timing: Map<String, Value> = self.result["timing"].as_object().cloned().unwrap_or_default();
        timing.retain(|_, seconds| seconds.is_number());
        for key in TIMING_KEYS {
            timing.entry(key).or_insert(Value::Null);
        }
        let stat = |name| self.result["proxy_stats"][name].as_u64().unwrap_or(0);
        let source_lang = Some(&self.result["source_lang"]).filter(|lang| truthy(lang)).cloned();
        let mut record = json!({
            "run_id": self.run_id,
            "kind": self.kind,
            "status": status,
            "source_lang": source_lang.unwrap_or_else(|| "en".into()),
            "started_at": self.started_at,
            "finished_at": now(),
            "model": self.model,
            "review_model": self.review_model,
            "pages": self.pages,
            "page_count": self.page_count,
            "chars": self.chars,
            "usage": PASSES.iter().map(|pass| ((*pass).to_owned(), of_pass(pass))).collect::<Map<_, _>>(),
            "cost_usd": cost(usages()),
            "billing": billing(usages()).name(),
            "timing": timing,
            "reviewed_items": stat("reviewed_items"),
            "changed_items": stat("changed_items"),
        });
        if self.download_s > 0.0 {
            record["download_s"] = round(self.download_s, 1).into();
        }
        record
    }

    /// Appends the run's line, `status` being `ok`, `error` or `cancelled`, and returns it. A run that never started writes nothing.
    pub fn write(&self, status: &str) -> io::Result<Option<Value>> {
        let Some(home) = self.home.as_ref().filter(|home| self.started && home.is_dir()) else { return Ok(None) };
        let record = self.record(status);
        let mut ledger = OpenOptions::new().append(true).create(true).open(home.join(LEDGER_FILE))?;
        ledger.write_all((line(&record) + "\n").as_bytes())?; // one write: the line does not mix with another process's
        Ok(Some(record))
    }
}

/// The usage of a pass; one that made no call used nothing.
fn usage_of(usages: &[(&'static str, Usage)], pass: &str) -> Usage {
    usages.iter().find(|(name, _)| *name == pass).map(|(_, usage)| *usage).unwrap_or_default()
}
