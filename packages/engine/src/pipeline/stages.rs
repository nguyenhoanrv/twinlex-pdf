//! What the user sees while BabelDOC works: one percentage over all its stages, and a sentence for each.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use babeldoc_engine::{Hooks, Stage};

use crate::blocking::Blocking;
use crate::events::Progress;

pub const TRANSLATE: &str = "translate";
/// The translate stage reaches this percentage when the PDF is written; the rest is for what follows. The app knows the number too:
/// `FINISHING_FROM` in apps/desktop/src/queue/progress.rs.
pub const TRANSLATED: f64 = 95.0;
/// At most one event in this time, apart from the first and the last of a stage.
const PAUSE: Duration = Duration::from_millis(100);

/// Each stage with its usual share of the time, without the calls of a model, and what the user reads.
const STAGES: [(Step, f64, &str); 9] = [
    (Step::Of(Stage::Parse), 14.12, "Đang đọc nội dung PDF"),
    (Step::Of(Stage::DetectScan), 2.45, "Đang xem PDF có phải bản quét"),
    (Step::Of(Stage::Layout), 15.03, "Đang nhận diện bố cục trang"),
    (Step::Of(Stage::Paragraphs), 6.26, "Đang tách đoạn văn"),
    (Step::Of(Stage::Styles), 1.66, "Đang nhận diện công thức và kiểu chữ"),
    (Step::Of(Stage::Translate), 46.96, "AI đang dịch"),
    (Step::Of(Stage::Typeset), 4.71, "Đang dàn chữ tiếng Việt vào trang"),
    (Step::Of(Stage::Write), 2.57, "Đang vẽ lại trang"),
    (Step::Save, 7.26, "Đang ghi PDF"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Of(Stage),
    /// After BabelDOC's last stage: unused glyphs are taken out of the fonts, and the PDF is saved.
    Save,
}

#[derive(Default)]
struct Shown {
    percent: f64,
    step: Option<Step>,
    at: Option<Instant>,
}

/// Turns BabelDOC's progress into the events of the translate stage.
pub struct Stages<'a> {
    progress: &'a Progress,
    blocking: &'a Blocking,
    log: &'a (dyn Fn(String) + Sync),
    /// The part of the bar that is for BabelDOC; image pages are drawn after it.
    share: f64,
    shown: Mutex<Shown>,
}

impl<'a> Stages<'a> {
    pub fn new(progress: &'a Progress, blocking: &'a Blocking, log: &'a (dyn Fn(String) + Sync), share: f64) -> Self {
        Self { progress, blocking, log, share, shown: Mutex::default() }
    }

    fn show(&self, step: Step, done: u64, total: u64) {
        let Some(at) = STAGES.iter().position(|(other, ..)| *other == step) else { return };
        let (_, weight, message) = STAGES[at];
        let share = if total == 0 { 0.0 } else { done as f64 / total as f64 };
        let before: f64 = STAGES[..at].iter().map(|(_, weight, _)| weight).sum();
        let all: f64 = STAGES.iter().map(|(_, weight, _)| weight).sum();

        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner); // held, so that no event goes back
        let is_new = shown.step != Some(step);
        if !is_new && done < total && shown.at.is_some_and(|at| at.elapsed() < PAUSE) {
            return;
        }
        shown.percent = shown.percent.max(TRANSLATED * self.share * (before + weight * share) / all);
        (shown.step, shown.at) = (Some(step), Some(Instant::now()));
        if is_new {
            (self.log)(format!("   [{:3.0}%] {message}", shown.percent));
        }
        // the count is part of the message when translating: the first answers take a while, and the bar stands still
        let counted = step == Step::Of(Stage::Translate) && total > 0;
        let message = if counted { format!("{message}: {done}/{total} đoạn") } else { message.to_owned() };
        self.progress.progress(TRANSLATE, shown.percent, Some((done, total)), &message);
    }

    pub fn saving(&self) {
        self.show(Step::Save, 0, 1);
    }

    pub fn saved(&self) {
        self.show(Step::Save, 1, 1);
    }
}

impl Hooks for Stages<'_> {
    fn progress(&self, stage: Stage, done: u64, total: u64) {
        self.show(Step::Of(stage), done, total);
    }
    fn is_cancelled(&self) -> bool {
        self.blocking.cancel.is_cancelled()
    }
}

/// The work left once the PDF is written; `done` goes from 0 to 1. A bar that stood at 100% here looked like a hang.
pub fn finishing(progress: &Progress, message: &str, done: f64) {
    progress.progress(TRANSLATE, TRANSLATED + (100.0 - TRANSLATED) * done, None, message);
}
