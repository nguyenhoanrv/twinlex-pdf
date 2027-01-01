//! The queue of translations, without anything that runs them.
//!
//! - One job works at a time.
//! - A document has at most one translation that waits or works.
//! - A rebuild goes in front of the documents that wait, after rebuilds that did so before. It joins one that waits, but not one that works:
//!   that one read the edits when it started. It also joins a translation of the same document, which applies the edits as well.
//! - Adding pages joins a job that waits to add pages to the same document. It never joins one that works, and a rebuild never joins it: it
//!   does not touch the pages that are there, so the rebuild comes after the last of them.
//! - A job keeps the choices made when it was added, whatever the settings become.
//! - Jobs that ended stay to be seen until they are removed. The queue is gone when the app quits.

use std::time::{Duration, Instant};

use desktop_core::contracts::progress_event::{Stage, TranslateEvent};
use serde_json::Value;

use crate::page_set::PageSet;
use crate::translate::estimate::Estimate;
use crate::translate::source_lang::Lang;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Translate,
    Rebuild,
    Append,
}

/// How pages that are translated already are translated again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    /// Laid out again from the translation memory, at almost no cost.
    Reuse,
    /// Asked of the model again.
    Fresh,
}

impl Again {
    pub fn code(self) -> &'static str {
        match self {
            Again::Reuse => "reuse",
            Again::Fresh => "fresh",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// For translating and reviewing; `None` leaves it to the core.
    pub model: Option<String>,
    pub review: bool,
    /// Throw away what an earlier run translated.
    pub ignore_cache: bool,
    /// `None`: the core finds out.
    pub lang: Option<Lang>,
    /// When adding pages: the ones among them that are translated already.
    pub again: Option<Again>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub log_path: Option<String>,
    /// The last lines of the log.
    pub tail: Vec<String>,
    /// What kind of failure, in the core's words (`auth`, `plan_limit`, `network`…).
    pub code: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Waiting,
    Starting,
    Running,
    Cancelling,
    /// With the core's `result.json`.
    Done(Value),
    Failed(Failure),
    Cancelled,
}

impl Phase {
    /// Holds the only place there is for a working job.
    pub fn is_active(&self) -> bool {
        matches!(self, Phase::Starting | Phase::Running | Phase::Cancelling)
    }

    pub fn is_finished(&self) -> bool {
        matches!(self, Phase::Done(_) | Phase::Failed(_) | Phase::Cancelled)
    }
}

/// The last word of the core, which counts once its process has ended.
#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Done(Value),
    Failed { message: String, log_path: Option<String>, code: Option<String> },
}

/// A job to add.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub pdf: String,
    /// Where the translation is or will be.
    pub out_dir: String,
    /// `None` is the whole document.
    pub pages: Option<String>,
    /// Of the document, when known: to join the pages of two orders.
    pub page_count: Option<usize>,
    pub options: Options,
    /// Models that translated part of it before, oldest first.
    pub earlier_models: Vec<String>,
    pub estimate: Option<Estimate>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: String,
    pub kind: Kind,
    pub order: Order,
    pub phase: Phase,
    pub stage: Option<Stage>,
    /// Of the stage.
    pub percent: f64,
    pub message: String,
    pub started_at: Option<Instant>,
    pub stages_seen: Vec<Stage>,
    /// Time spent downloading what the first translation needs, and since when it does so now.
    downloaded: Duration,
    downloading: Option<Instant>,
    /// Never goes down. `None` when the price is not known.
    pub cost_usd: Option<f64>,
    log: Vec<String>,
    outcome: Option<Outcome>,
}

const LOG_LINES: usize = 200;
pub const TAIL_LINES: usize = 20;
/// Beyond this many jobs that ended the oldest goes.
pub const MOST_FINISHED: usize = 50;

impl Job {
    fn new(id: String, kind: Kind, order: Order) -> Self {
        Self {
            id,
            kind,
            order,
            phase: Phase::Waiting,
            stage: None,
            percent: 0.0,
            message: String::new(),
            started_at: None,
            stages_seen: Vec::new(),
            downloaded: Duration::ZERO,
            downloading: None,
            cost_usd: Some(0.0),
            log: Vec::new(),
            outcome: None,
        }
    }

    fn is_pending(&self) -> bool {
        !self.phase.is_finished()
    }

    pub fn failure(&self) -> Option<&Failure> {
        if let Phase::Failed(failure) = &self.phase { Some(failure) } else { None }
    }

    pub fn log_lines(&self) -> &[String] {
        &self.log
    }

    /// How long the job worked, and how long of it on translating rather than downloading.
    pub fn worked(&self, now: Instant) -> Option<(Duration, Duration)> {
        let all = now.saturating_duration_since(self.started_at?);
        Some((all, all.saturating_sub(self.downloaded)))
    }

    fn at_stage(&mut self, stage: Stage, now: Instant) {
        if stage == Stage::Prepare {
            self.downloading.get_or_insert(now);
        } else if let Some(since) = self.downloading.take() {
            self.downloaded += now.saturating_duration_since(since);
        }
        self.stage = Some(stage);
        if !self.stages_seen.contains(&stage) {
            self.stages_seen.push(stage);
        }
    }

    fn spent(&mut self, reported: Option<f64>) {
        self.cost_usd = reported.map(|usd| usd.max(self.cost_usd.unwrap_or(0.0)));
    }

    fn apply(&mut self, event: TranslateEvent, now: Instant) {
        match event {
            TranslateEvent::Stage { cost_usd, message, stage } => {
                self.at_stage(stage, now);
                (self.percent, self.message) = (0.0, message);
                self.spent(cost_usd);
            }
            TranslateEvent::Progress { cost_usd, message, percent, stage, .. } => {
                self.at_stage(stage, now);
                self.percent = percent;
                if !message.is_empty() {
                    self.message = message;
                }
                self.spent(cost_usd);
            }
            TranslateEvent::Error { cancelled: Some(true), .. } => {}
            TranslateEvent::Error { code, log_path, message, .. } => self.outcome = Some(Outcome::Failed { message, log_path, code }),
            // Kept as the core wrote it, in `event`.
            TranslateEvent::Done { .. } => {}
        }
    }

    /// The process has ended.
    fn end(&mut self, code: Option<i32>, cancelled: bool) {
        self.log.drain(..self.log.len().saturating_sub(TAIL_LINES));
        let tail = self.log.clone();
        self.phase = match self.outcome.take() {
            Some(Outcome::Done(result)) if code == Some(0) => {
                self.percent = 100.0;
                Phase::Done(result)
            }
            _ if cancelled => Phase::Cancelled,
            Some(Outcome::Failed { message, log_path, code }) => Phase::Failed(Failure { message, log_path, tail, code }),
            _ => {
                let how = code.map_or("bị tín hiệu hệ thống dừng".into(), |code| format!("mã {code}"));
                Phase::Failed(Failure { message: format!("Lõi dịch đã thoát bất ngờ ({how})."), tail, ..Default::default() })
            }
        };
    }
}

/// Two orders to add pages can be one run unless both translate pages again, in different ways: without that all their pages are new.
fn go_together(a: Option<Again>, b: Option<Again>) -> bool {
    a.is_none() || b.is_none() || a == b
}

/// What an order to add pages became.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    New,
    /// Part of a job that waits.
    Joined,
}

/// Methods that change something tell whether they did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Jobs(Vec<Job>);

impl Jobs {
    pub fn all(&self) -> &[Job] {
        &self.0
    }

    pub fn get(&self, id: &str) -> Option<&Job> {
        self.0.iter().find(|job| job.id == id)
    }

    fn active_mut(&mut self, id: &str) -> Option<&mut Job> {
        self.0.iter_mut().find(|job| job.id == id && job.phase.is_active())
    }

    pub fn active(&self) -> Option<&Job> {
        self.0.iter().find(|job| job.phase.is_active())
    }

    pub fn waiting(&self) -> impl Iterator<Item = &Job> {
        self.0.iter().filter(|job| job.phase == Phase::Waiting)
    }

    /// The job to start now.
    pub fn next(&self) -> Option<&Job> {
        self.waiting().next().filter(|_| self.active().is_none())
    }

    /// The jobs of a document that wait or work.
    pub fn pending<'a>(&'a self, pdf: &'a str) -> impl Iterator<Item = &'a Job> {
        self.0.iter().filter(move |job| job.order.pdf == pdf && job.is_pending())
    }

    /// The job that will apply the edits of a document made so far.
    pub fn applies_edits<'a>(&'a self, pdf: &'a str) -> Option<&'a Job> {
        self.pending(pdf).find(|job| match job.phase {
            Phase::Waiting => job.kind != Kind::Append,
            _ => job.kind == Kind::Translate,
        })
    }

    /// Drops what the document's new job replaces, and the oldest of too many jobs that ended.
    fn make_room(&mut self, pdf: &str) {
        self.0.retain(|job| job.order.pdf != pdf || job.is_pending());
        let mut extra = self.0.iter().filter(|job| job.phase.is_finished()).count().saturating_sub(MOST_FINISHED);
        self.0.retain(|job| {
            let drop = job.phase.is_finished() && extra > 0;
            extra -= drop as usize;
            !drop
        });
    }

    pub fn translate(&mut self, id: String, order: Order) -> bool {
        if self.pending(&order.pdf).next().is_some() {
            return false;
        }
        self.make_room(&order.pdf);
        self.0.push(Job::new(id, Kind::Translate, order));
        true
    }

    pub fn rebuild(&mut self, id: String, order: Order) -> bool {
        if self.applies_edits(&order.pdf).is_some() {
            return false;
        }
        self.make_room(&order.pdf);
        let front = self.0.iter().position(|job| job.phase == Phase::Waiting && job.kind != Kind::Rebuild).unwrap_or(self.0.len());
        let after_appends = self.0.iter().rposition(|job| job.order.pdf == order.pdf && job.kind == Kind::Append).map_or(0, |i| i + 1);
        // The core reuses the pages of the translation that is there.
        self.0.insert(front.max(after_appends), Job::new(id, Kind::Rebuild, Order { pages: None, page_count: None, ..order }));
        true
    }

    /// `pages` and `page_count` are needed.
    pub fn append(&mut self, id: String, order: Order) -> Added {
        let joins = |job: &&mut Job| {
            job.order.pdf == order.pdf && job.kind == Kind::Append && job.phase == Phase::Waiting && go_together(job.order.options.again, order.options.again)
        };
        if let Some(job) = self.0.iter_mut().find(joins) {
            let count = job.order.page_count.max(order.page_count).unwrap_or(0);
            let set = |pages: &Option<String>| PageSet::parse(pages.as_deref().unwrap_or(""), count).unwrap_or_default();
            job.order.pages = Some(set(&job.order.pages).union(&set(&order.pages)).to_spec(count).unwrap_or_else(|| format!("1-{count}")));
            job.order.page_count = Some(count);
            job.order.options.again = job.order.options.again.or(order.options.again);
            job.order.estimate = job.order.estimate.as_ref().zip(order.estimate.as_ref()).map(|(a, b)| a.with(b));
            return Added::Joined;
        }
        self.make_room(&order.pdf);
        self.0.push(Job::new(id, Kind::Append, order));
        Added::New
    }

    /// A job that failed or was stopped, once more with the same choices. What it translated is kept, so nothing is paid twice. `model`: go
    /// on with this one.
    pub fn retry(&mut self, id: &str, new_id: String, model: Option<&str>) -> bool {
        let Some(job) = self.get(id).filter(|job| matches!(job.phase, Phase::Failed(_) | Phase::Cancelled)) else { return false };
        let kind = job.kind;
        let mut order = job.order.clone();
        order.options.ignore_cache = false;
        if let Some(model) = model.filter(|model| order.options.model.as_deref() != Some(model)) {
            if let Some(before) = order.options.model.replace(model.into()) {
                order.earlier_models.retain(|m| *m != before);
                order.earlier_models.push(before);
            }
            if let Some(estimate) = &mut order.estimate {
                (estimate.usd, estimate.plan) = (None, None); // was for the other model
            }
        }
        match kind {
            Kind::Translate => self.translate(new_id, order),
            Kind::Rebuild => self.rebuild(new_id, order),
            Kind::Append => {
                self.append(new_id, order);
                true
            }
        }
    }

    /// Takes out a job that does not work, with the place `restore` needs.
    pub fn remove(&mut self, id: &str) -> Option<(usize, Job)> {
        let at = self.0.iter().position(|job| job.id == id && !job.phase.is_active())?;
        Some((at, self.0.remove(at)))
    }

    /// Undoes `remove`, unless the document has got another job since.
    pub fn restore(&mut self, (at, job): (usize, Job)) -> bool {
        if self.get(&job.id).is_some() || (job.phase == Phase::Waiting && self.pending(&job.order.pdf).next().is_some()) {
            return false;
        }
        self.0.insert(at.min(self.0.len()), job);
        true
    }

    pub fn starting(&mut self, id: &str, now: Instant) -> bool {
        if self.next().is_none_or(|next| next.id != id) {
            return false;
        }
        let Some(job) = self.0.iter_mut().find(|job| job.id == id) else { return false };
        (job.phase, job.started_at) = (Phase::Starting, Some(now));
        true
    }

    /// The core runs.
    pub fn started(&mut self, id: &str) {
        if let Some(job) = self.active_mut(id).filter(|job| job.phase == Phase::Starting) {
            job.phase = Phase::Running;
        }
    }

    pub fn start_failed(&mut self, id: &str, message: String) {
        if let Some(job) = self.active_mut(id) {
            // What the user stopped did not fail.
            let stopped = job.phase == Phase::Cancelling;
            job.phase = if stopped { Phase::Cancelled } else { Phase::Failed(Failure { message, ..Default::default() }) };
        }
    }

    /// The user wants the working job to stop; it still works until its process has ended.
    pub fn cancelling(&mut self, id: &str) -> bool {
        let job = self.active_mut(id).filter(|job| job.phase != Phase::Cancelling);
        job.map(|job| job.phase = Phase::Cancelling).is_some()
    }

    /// One line the core wrote for the app.
    pub fn event(&mut self, id: &str, event: &Value, now: Instant) {
        let Some(job) = self.active_mut(id) else { return };
        if event["type"] == "done" {
            job.cost_usd = event["result"]["cost_usd"].as_f64();
            job.outcome = Some(Outcome::Done(event["result"].clone()));
            return;
        }
        match serde_json::from_value(event.clone()) {
            Ok(event) => job.apply(event, now),
            Err(why) => job.log.push(format!("sự kiện lạ của lõi: {why}")),
        }
    }

    /// One line of the core's log.
    pub fn log(&mut self, id: &str, line: String) {
        if let Some(job) = self.active_mut(id) {
            job.log.push(line);
            job.log.drain(..job.log.len().saturating_sub(LOG_LINES));
        }
    }

    pub fn exited(&mut self, id: &str, code: Option<i32>, cancelled: bool) {
        if let Some(job) = self.active_mut(id) {
            job.end(code, cancelled);
        }
    }
}
