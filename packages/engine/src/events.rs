//! Progress events of a translation run.
//!
//! Two modes: normally the log goes to stdout and there are no events; with `--progress-json` stdout holds only JSON, one event per line,
//! and the log goes to stderr. Shape of an event: packages/contracts/schema/progress-event.schema.json, where new fields may only be added.
//!
//! The `prepare` stage only occurs when a file has to be downloaded first, once per set of files. It comes before every call that costs
//! money, and `percent` starts again at 0 in the stage after it.
//!
//! `cost_usd` is the money this run has spent so far: it never decreases, and the last event before `done` equals the `cost_usd` of
//! `result.json`; null when some call has no known price, or was paid by a plan. `code` of `error` is there when failed model calls, a file
//! that could not be downloaded, or a file problem ended the run.

use std::io::{self, Write};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

use crate::json::{line, round};
use crate::redact::{log, redact};

type CostSource = Box<dyn Fn() -> Value + Send + Sync>;

pub struct Progress {
    jsonl: bool,
    /// Where the events go; `None` in normal mode, and after the reader closed.
    events: Mutex<Option<Box<dyn Write + Send>>>,
    cost: Mutex<Option<CostSource>>,
}

impl Progress {
    pub fn new(jsonl: bool) -> Self {
        let out: Option<Box<dyn Write + Send>> = if jsonl { Some(Box::new(io::stdout())) } else { None };
        Self { jsonl, events: Mutex::new(out), cost: Mutex::new(None) }
    }

    #[cfg(test)]
    pub fn writing_to(out: impl Write + Send + 'static) -> Self {
        Self { jsonl: true, events: Mutex::new(Some(Box::new(out))), cost: Mutex::new(None) }
    }

    /// What tells the money spent by the run, read at every event. Without one, nothing was spent yet.
    pub fn set_cost_source(&self, source: impl Fn() -> Value + Send + Sync + 'static) {
        *self.cost.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(source));
    }

    fn cost_usd(&self) -> Value {
        self.cost.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or_else(|| json!(0.0), |cost| cost())
    }

    /// A line for the person reading along.
    pub fn log(&self, message: impl std::fmt::Display) {
        if self.jsonl {
            log(message);
        } else {
            let _ = writeln!(io::stdout(), "{}", redact(&message.to_string())); // nobody reading must not stop the work
        }
    }

    fn emit(&self, event: &Value) {
        let mut events = self.events.lock().unwrap_or_else(PoisonError::into_inner); // held for the whole line, so lines stay whole
        if let Some(out) = events.as_mut() {
            let text = redact(&line(event)) + "\n";
            if out.write_all(text.as_bytes()).and_then(|()| out.flush()).is_err() {
                *events = None; // the reader closed: go on to finish the file
            }
        }
    }

    pub fn stage(&self, name: &str, message: &str) {
        self.emit(&json!({"type": "stage", "stage": name, "message": message, "cost_usd": self.cost_usd()}));
    }

    /// `units` is how many are done, of how many.
    pub fn progress(&self, stage: &str, percent: f64, units: Option<(u64, u64)>, message: &str) {
        self.emit(&json!({
            "type": "progress",
            "stage": stage,
            "percent": round(percent.clamp(0.0, 100.0), 1),
            "current": units.map(|units| units.0),
            "total": units.map(|units| units.1),
            "message": message,
            "cost_usd": self.cost_usd(),
        }));
    }

    /// For a step that only knows how many units are done, such as the chunks of the glossary.
    pub fn units(&self, stage: &str, current: u64, total: u64) {
        let percent = if total == 0 { 100.0 } else { 100.0 * current as f64 / total as f64 };
        self.progress(stage, percent, Some((current, total)), "");
    }

    /// `result` is the content of `result.json`.
    pub fn done(&self, result: &Value) {
        self.emit(&json!({"type": "done", "result": result}));
    }

    pub fn error(&self, message: &str, log_path: Option<&Path>, cancelled: bool, code: Option<&str>) {
        let log_path = log_path.map(|path| path.to_string_lossy());
        let mut event = json!({"type": "error", "message": message, "log_path": log_path, "cancelled": cancelled});
        if let Some(code) = code {
            event["code"] = code.into();
        }
        self.emit(&event);
    }
}
