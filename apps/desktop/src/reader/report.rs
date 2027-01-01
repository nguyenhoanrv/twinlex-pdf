//! What the core says about a translation: what to look at again, what it cost and how it was made. Every run counts, also the ones that
//! failed or were stopped: they cost time and money too.

use chrono::{DateTime, Duration, Local, SecondsFormat};
use desktop_core::contracts::runs::RunRecordBilling;
use desktop_core::sidecar_files::{DocRun, PassUsage, ReviewEntry, ReviewStatus, RunKind, RunRecord, RunStatus};
use serde_json::Value;

use super::paragraph_map::{Paragraph, ParagraphMap};
use crate::models::catalog::short_model;
use crate::stats::runs::{Pass, Sum, passes};
use crate::translate::estimate::wall_seconds;

const STEPS: [(&str, &str); 3] = [("ocr_s", "Nhận dạng chữ (OCR)"), ("glossary_s", "Rút thuật ngữ"), ("translate_s", "Dịch")];

pub struct Report {
    /// Of the first translation: it names the plan that paid.
    pub model: Option<String>,
    /// Short names of every model that was used.
    pub models: Vec<String>,
    pub sum: Sum,
    pub seconds: Option<f64>,
    pub passes: [Pass; 3],
    /// Every pass has a price, so they are compared by money and not by tokens.
    pub by_money: bool,
    /// The newest first.
    pub runs: Vec<RunRecord>,
    pub steps: Vec<(&'static str, f64)>,
    /// Paragraphs the review looked at and changed, in the runs the translation is made of.
    pub reviewed: Option<(u64, u64)>,
    pub review_off: bool,
    /// Where the paragraphs of the last run came from: the model, memory, the user.
    pub sources: Option<[u64; 3]>,
    pub finished_at: String,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// A line of the log made from `result.json`, for a translation without a log.
fn record_of(part: &Value, result: &Value, kind: RunKind) -> RunRecord {
    let finished_at = text(part, "finished_at").or_else(|| text(result, "finished_at")).unwrap_or_default();
    let seconds = part["elapsed_s"].as_i64().unwrap_or(0);
    let started = DateTime::parse_from_rfc3339(&finished_at).ok().map(|end| (end - Duration::seconds(seconds)).to_rfc3339_opts(SecondsFormat::Secs, false));
    let usage = part["usage"].as_object().into_iter().flatten();
    RunRecord {
        source_lang: None,
        run_id: String::new(),
        kind,
        status: RunStatus::Ok,
        started_at: started.unwrap_or_else(|| finished_at.clone()),
        finished_at,
        model: text(part, "model").or_else(|| text(result, "model")),
        review_model: text(result, "review_model"),
        pages: String::new(),
        page_count: 0,
        chars: 0,
        usage: usage.filter_map(|(pass, usage)| Some((pass.clone(), serde_json::from_value::<PassUsage>(usage.clone()).ok()?))).collect(),
        cost_usd: part["cost_usd"].as_f64(),
        billing: serde_json::from_value::<RunRecordBilling>(part["billing"].clone()).ok(),
        timing: part["timing"].as_object().into_iter().flatten().map(|(step, seconds)| (step.clone(), seconds.as_f64())).collect(),
        download_s: None,
        reviewed_items: 0,
        changed_items: 0,
    }
}

impl Report {
    /// `runs` are the logs of the whole library.
    pub fn new(out_dir: &str, result: &Value, runs: &[DocRun]) -> Self {
        let made = |part, kind| DocRun { pdf: String::new(), out_dir: String::new(), run: record_of(part, result, kind) };
        let mut own: Vec<DocRun> = runs.iter().filter(|run| run.out_dir == out_dir).cloned().collect();
        own.sort_by(|a, b| a.run.started_at.cmp(&b.run.started_at));
        let ids: Vec<&str> = result["run_ids"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let current: Vec<&DocRun> = own.iter().filter(|run| ids.contains(&run.run.run_id.as_str())).collect();
        let used = (!current.is_empty()).then(|| Sum::of(current.iter().copied())).map(|sum| (sum.reviewed, sum.changed));
        let stats = result.get("proxy_stats").filter(|stats| stats.is_object());
        let stat = |key: &str| stats.and_then(|stats| stats[key].as_u64());
        let first = current.iter().find(|run| run.run.kind != RunKind::Rebuild).or(current.first()).map(|run| run.run.model.clone());
        if own.is_empty() {
            let rebuilt = result["rebuild"] == true;
            own.extend(result.get("first_run").filter(|first| first.is_object()).map(|first| made(first, RunKind::Translate)));
            own.push(made(result, if rebuilt { RunKind::Rebuild } else { RunKind::Translate }));
        }

        let passes = passes(&own);
        let mut models: Vec<String> = Vec::new();
        let named = result["models"].as_array().into_iter().flatten().filter_map(Value::as_str);
        for model in own.iter().filter_map(|run| run.run.model.as_deref()).chain(named).map(short_model) {
            if !models.iter().any(|known| known == model) {
                models.push(model.into());
            }
        }
        let seconds: f64 = own.iter().filter_map(|run| wall_seconds(&run.run)).sum();
        let steps = STEPS.into_iter().filter_map(|(key, label)| {
            let seconds: f64 = own.iter().filter_map(|run| run.run.timing.get(key).copied().flatten()).sum();
            let label = if key == "translate_s" && passes[2].calls > 0 { "Dịch và soát" } else { label };
            (seconds > 0.0).then_some((label, seconds))
        });
        Self {
            model: first.unwrap_or_else(|| own.first().and_then(|run| run.run.model.clone())),
            models,
            sum: Sum::of(&own),
            seconds: (seconds > 0.0).then_some(seconds),
            by_money: passes.iter().all(|pass| pass.unpriced + pass.by_plan == 0) && passes.iter().any(|pass| pass.usd > 0.0),
            steps: steps.collect(),
            passes,
            reviewed: used.or_else(|| Some((stat("reviewed_items")?, stat("changed_items")?))),
            review_off: result.get("review_model").is_some_and(Value::is_null),
            sources: stats.map(|_| ["llm_items", "memory", "override"].map(|key| stat(key).unwrap_or(0))),
            finished_at: text(result, "finished_at").unwrap_or_default(),
            runs: own.into_iter().rev().map(|run| run.run).collect(),
        }
    }

    /// `None` when no run has a price.
    pub fn usd(&self) -> Option<f64> {
        (self.sum.unpriced + self.sum.by_plan < self.sum.runs).then_some(self.sum.usd)
    }

    /// How much of the whole each pass is, from 0 to 1.
    pub fn shares(&self) -> [f64; 3] {
        let size = |pass: &Pass| if self.by_money { pass.usd } else { pass.tokens() as f64 };
        let whole: f64 = self.passes.iter().map(size).sum();
        self.passes.each_ref().map(|pass| if whole > 0.0 { size(pass) / whole } else { 0.0 })
    }
}

/// "24/11/2026 21:42", on the clock of this machine; empty when it cannot be read.
pub fn time_text(iso: &str) -> String {
    DateTime::parse_from_rfc3339(iso).map_or_else(|_| String::new(), |time| time.with_timezone(&Local).format("%d/%m/%Y %H:%M").to_string())
}

/// Why the review changed a paragraph or its change was refused. The core writes some of it in English.
pub fn reason_text(reason: &str) -> String {
    match reason {
        "reference kept verbatim" => "giữ nguyên văn tài liệu tham khảo".into(),
        "placeholder" => "bản soát làm mất ký hiệu công thức hoặc thẻ kiểu chữ".into(),
        "numbers" => "bản soát làm sai số".into(),
        _ if reason.starts_with("length ratio") => "bản soát dài hoặc ngắn bất thường".into(),
        _ => match reason.strip_prefix("retranslated, numbers differed from source: ") {
            Some(numbers) => format!("dịch lại vì số khác bản gốc: {numbers}"),
            None => reason.into(),
        },
    }
}

/// A paragraph the review changed, or whose change was refused.
#[derive(Clone, Debug, PartialEq)]
pub struct Reviewed {
    /// The first paragraph with this text; `None` when it is no longer in the document.
    pub paragraph: Option<Paragraph>,
    pub draft: String,
    /// What the review made of it, when that was taken.
    pub text: Option<String>,
    pub reason: Option<String>,
}

/// The paragraphs with a `status`, in the order of the document. The ones that are not in it any more come last.
pub fn reviewed(map: &ParagraphMap, entries: &[ReviewEntry], status: ReviewStatus) -> Vec<Reviewed> {
    let entries = entries.iter().filter(|entry| entry.status == status && (status == ReviewStatus::Rejected || entry.final_text.is_some()));
    let mut rows: Vec<Reviewed> = entries
        .map(|entry| Reviewed {
            paragraph: map.with_key(&entry.source_key).next().cloned(),
            draft: entry.draft.clone().unwrap_or_default(),
            text: entry.final_text.clone(),
            reason: entry.reason.as_deref().map(reason_text),
        })
        .collect();
    rows.sort_by_key(|row| row.paragraph.as_ref().map_or(usize::MAX, |p| map.place(&p.id).unwrap_or(usize::MAX)));
    rows
}
