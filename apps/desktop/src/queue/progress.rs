//! How far a job is, in the words and numbers the user sees.

use std::time::{Duration, Instant};

use desktop_core::contracts::progress_event::Stage;

use super::jobs::{Job, Phase};
use crate::page_set::PageSet;

/// Downloads are not a step: they only happen the first time.
pub const STEPS: [(Stage, &str); 3] = [(Stage::Ocr, "Đọc chữ (OCR)"), (Stage::Glossary, "Rút thuật ngữ"), (Stage::Translate, "Dịch và dựng PDF")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    Done,
    Active,
    /// Not needed: the PDF has text, or the terms are there from an earlier run.
    Skipped,
    Todo,
}

/// From this percentage of the last step on the text is translated and the core finishes the PDF (`TRANSLATED` in its `pipeline/stages.rs`).
const FINISHING_FROM: f64 = 95.0;
/// A full bar while there is still work would look stuck.
const RUNNING_MOST: f64 = 99.0;

fn step_of(stage: Stage) -> Option<usize> {
    STEPS.iter().position(|(s, _)| *s == stage)
}

pub fn step_states(job: &Job) -> [StepState; 3] {
    let finished = matches!(job.phase, Phase::Done(_));
    let current = job.stage.and_then(step_of);
    std::array::from_fn(|i| {
        let seen = job.stages_seen.contains(&STEPS[i].0);
        let passed = finished || current.is_some_and(|current| i < current);
        match (seen, passed) {
            // Downloading can come after the first step.
            (true, _) if job.stage == Some(Stage::Prepare) => StepState::Done,
            _ if current == Some(i) && !finished => StepState::Active,
            (true, true) => StepState::Done,
            (false, true) => StepState::Skipped,
            _ => StepState::Todo,
        }
    })
}

/// The text is translated, and the core puts the PDF together.
pub fn is_finishing(job: &Job) -> bool {
    job.phase == Phase::Running && job.stage == Some(Stage::Translate) && job.percent >= FINISHING_FROM
}

/// How much of the text the last step has translated.
fn translated(percent: f64) -> f64 {
    (percent / FINISHING_FROM).clamp(0.0, 1.0)
}

/// Seconds left, when every step ahead was measured before.
pub fn seconds_left(job: &Job) -> Option<f64> {
    let estimate = job.order.estimate.as_ref()?;
    let steps = estimate.steps?;
    if is_finishing(job) || job.stage == Some(Stage::Prepare) {
        return None;
    }
    let mut left = steps.map?;
    for (i, state) in step_states(job).into_iter().enumerate() {
        let (seconds, done) = match STEPS[i].0 {
            Stage::Ocr => (steps.ocr, job.percent / 100.0),
            Stage::Glossary => (steps.glossary, job.percent / 100.0),
            _ => (steps.translate, translated(job.percent)),
        };
        left += match state {
            StepState::Done | StepState::Skipped => 0.0,
            StepState::Todo if STEPS[i].0 == Stage::Ocr && estimate.image_pages == 0 => 0.0,
            StepState::Todo => seconds?,
            StepState::Active => seconds? * (1.0 - done.clamp(0.0, 1.0)),
        };
    }
    Some(left)
}

/// Of the whole job, by time; without times the percentage of the step.
pub fn percent(job: &Job, now: Instant) -> Option<f64> {
    if matches!(job.phase, Phase::Waiting | Phase::Starting) || job.stage.is_none_or(|stage| stage == Stage::Prepare) {
        return None;
    }
    if is_finishing(job) {
        return Some(job.percent.min(RUNNING_MOST));
    }
    let worked = job.worked(now).map(|(_, working)| working.as_secs_f64());
    match seconds_left(job).zip(worked) {
        // Finishing starts there: beyond it the bar would go back.
        Some((left, worked)) if left + worked > 0.0 => Some((100.0 * worked / (worked + left)).min(FINISHING_FROM)),
        _ => Some(job.percent.min(RUNNING_MOST)),
    }
}

/// "1 giờ 05 phút", "12 phút", "45 giây"
pub fn duration_text(time: Duration) -> String {
    let seconds = time.as_secs_f64().round() as u64;
    let minutes = (seconds as f64 / 60.0).round() as u64;
    match (seconds, minutes) {
        (0..60, _) => format!("{seconds} giây"),
        (_, 0..60) => format!("{minutes} phút"),
        _ => format!("{} giờ {:02} phút", minutes / 60, minutes % 60),
    }
}

pub fn page_count(job: &Job) -> Option<usize> {
    let order = &job.order;
    order.estimate.as_ref().map(|estimate| estimate.pages).or_else(|| Some(PageSet::parse(order.pages.as_ref()?, order.page_count?)?.len()))
}

/// Pages translated when the job stopped, and all of them.
pub fn pages_done(job: &Job) -> Option<(usize, usize)> {
    let all = page_count(job)?;
    let share = if job.stage == Some(Stage::Translate) { translated(job.percent) } else { 0.0 };
    Some(((share * all as f64).floor() as usize, all))
}

/// What the working job does now.
pub fn line(job: &Job) -> String {
    let Some(stage) = job.stage.filter(|_| job.phase != Phase::Starting) else { return "Đang khởi động lõi dịch…".into() };
    let Some(step) = step_of(stage).filter(|_| job.phase != Phase::Cancelling) else {
        return if job.phase == Phase::Cancelling { "Đang dừng…".into() } else { format!("{} · {}%", job.message, job.percent.round()) };
    };
    let doing = match stage {
        _ if is_finishing(job) && job.message.is_empty() => "Đang hoàn tất".into(),
        _ if is_finishing(job) => format!("Đang hoàn tất · {}", job.message),
        // The last step has parts of its own.
        Stage::Translate if !job.message.is_empty() => job.message.clone(),
        _ => STEPS[step].1.into(),
    };
    format!("Bước {}/3: {doing}", step + 1)
}
