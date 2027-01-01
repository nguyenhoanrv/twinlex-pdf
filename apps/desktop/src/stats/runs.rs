//! What the run logs of the library add up to: by month, by pass, by model and by document. Failed and stopped runs cost money too.

use std::collections::HashSet;

use chrono::{Datelike as _, NaiveDate};
use desktop_core::contracts::runs::{PassUsageBilling, RunRecordBilling};
use desktop_core::recents::{RecentStatus, RecentView};
use desktop_core::sidecar_files::{DocRun, PassUsage, RunKind, RunRecord, RunStatus};

use crate::translate::estimate::wall_seconds;

/// In the order the core runs them.
pub const PASSES: [(&str, &str); 3] = [("glossary", "Rút thuật ngữ"), ("draft", "Dịch nháp"), ("review", "Soát")];

/// "1,84"
pub fn money(usd: f64) -> String {
    format!("{usd:.2}").replace('.', ",")
}

pub fn usd(usd: f64) -> String {
    format!("{} USD", money(usd))
}

/// "0,017": one page, and often one document, costs less than a cent.
pub fn small_money(usd: f64) -> String {
    format!("{usd:.3}").replace('.', ",")
}

/// "12.345"
pub fn count(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text
}

/// "12,5%", "12%"
pub fn percent(share: f64) -> String {
    let text = format!("{:.1}", share * 100.0);
    format!("{}%", text.strip_suffix(".0").unwrap_or(&text).replace('.', ","))
}

/// A month, counted from the year 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Month(i32);

impl Month {
    pub fn of(date: NaiveDate) -> Self {
        Self(date.year() * 12 + date.month0() as i32)
    }

    /// The month a run started in, on the clock of the machine that ran it. `None` when its time cannot be read.
    fn of_run(run: &RunRecord) -> Option<Self> {
        NaiveDate::parse_from_str(run.started_at.get(..10)?, "%Y-%m-%d").ok().map(Self::of)
    }

    pub fn back(self, months: i32) -> Self {
        Self(self.0 - months)
    }

    fn until(self, last: Self) -> impl Iterator<Item = Self> {
        (self.0..=last.0).map(Self)
    }

    pub fn year(self) -> i32 {
        self.0.div_euclid(12)
    }

    pub fn number(self) -> i32 {
        self.0.rem_euclid(12) + 1
    }

    /// "T11", or "T11/2025" in another year than `now`.
    pub fn short(self, now: Self) -> String {
        if self.year() == now.year() { format!("T{}", self.number()) } else { format!("T{}/{}", self.number(), self.year()) }
    }

    /// "Tháng 11/2026"
    pub fn long(self) -> String {
        format!("Tháng {}/{}", self.number(), self.year())
    }

    /// "T6–T11/2026", or "T11/2025–T2/2026".
    pub fn span(self, last: Self) -> String {
        let end = format!("T{}/{}", last.number(), last.year());
        if self.year() == last.year() { format!("T{}–{end}", self.number()) } else { format!("T{}/{}–{end}", self.number(), self.year()) }
    }
}

/// Who paid.
#[derive(Clone, Copy, PartialEq)]
enum Paid {
    Usd(f64),
    Plan,
    Unknown,
}

fn paid(cost: Option<f64>, plan: bool) -> Paid {
    match cost.filter(|cost| cost.is_finite()) {
        Some(usd) => Paid::Usd(usd),
        None if plan => Paid::Plan,
        None => Paid::Unknown,
    }
}

fn paid_run(run: &RunRecord) -> Paid {
    paid(run.cost_usd, run.billing == Some(RunRecordBilling::Plan))
}

fn paid_pass(pass: &PassUsage) -> Paid {
    paid(pass.cost_usd, pass.billing == Some(PassUsageBilling::Plan))
}

/// It translated pages that were not translated before.
fn adds_pages(run: &RunRecord) -> bool {
    run.status == RunStatus::Ok && run.kind != RunKind::Rebuild
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sum {
    pub runs: usize,
    pub failed: usize,
    pub usd: f64,
    /// Runs without a known price.
    pub unpriced: usize,
    /// Runs a subscription paid for: they have no price, and are not unknown either.
    pub by_plan: usize,
    pub pages: u32,
    /// Documents with new pages.
    pub documents: usize,
    paid_pages: u32,
    /// Paragraphs the review looked at, and how many of them it changed.
    pub reviewed: u64,
    pub changed: u64,
}

impl Sum {
    pub fn of<'a>(runs: impl IntoIterator<Item = &'a DocRun>) -> Self {
        let mut sum = Self::default();
        let mut documents = HashSet::new();
        for DocRun { pdf, run, .. } in runs {
            sum.runs += 1;
            match paid_run(run) {
                Paid::Usd(usd) => sum.usd += usd,
                Paid::Plan => sum.by_plan += 1,
                Paid::Unknown => sum.unpriced += 1,
            }
            sum.failed += usize::from(run.status != RunStatus::Ok);
            if adds_pages(run) {
                sum.pages += run.page_count;
                if paid_run(run) != Paid::Plan {
                    sum.paid_pages += run.page_count;
                }
                if run.page_count > 0 {
                    documents.insert(pdf);
                }
            }
            sum.reviewed += run.reviewed_items;
            sum.changed += run.changed_items;
        }
        sum.documents = documents.len();
        sum
    }

    pub fn usd_per_page(&self) -> Option<f64> {
        (self.paid_pages > 0).then(|| self.usd / f64::from(self.paid_pages))
    }

    /// Share of the paragraphs the review had to change.
    pub fn changed_share(&self) -> Option<f64> {
        (self.reviewed > 0).then_some(self.changed as f64 / self.reviewed as f64)
    }

    /// Nothing but subscriptions paid: that is not the same as free.
    pub fn is_plan_only(&self) -> bool {
        self.usd == 0.0 && self.by_plan > 0 && self.unpriced == 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pass {
    pub usd: f64,
    pub unpriced: usize,
    pub by_plan: usize,
    /// Of what was asked, and of the answers.
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub calls: u64,
}

impl Pass {
    pub fn tokens(&self) -> u64 {
        self.prompt_tokens + self.completion_tokens
    }
}

/// What each pass cost, in the order of `PASSES`.
pub fn passes<'a>(runs: impl IntoIterator<Item = &'a DocRun>) -> [Pass; 3] {
    let mut passes = [Pass::default(); 3];
    for DocRun { run, .. } in runs {
        for ((name, _), pass) in PASSES.iter().zip(&mut passes) {
            let Some(usage) = run.usage.get(*name).filter(|usage| usage.calls > 0) else { continue };
            pass.prompt_tokens += usage.prompt_tokens;
            pass.completion_tokens += usage.completion_tokens;
            pass.calls += usage.calls;
            match paid_pass(usage) {
                Paid::Usd(usd) => pass.usd += usd,
                Paid::Plan => pass.by_plan += 1,
                Paid::Unknown => pass.unpriced += 1,
            }
        }
    }
    passes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    /// The last months, this one included.
    Months(i32),
    All,
}

pub struct View {
    /// Every month from the oldest, also those without a run.
    pub months: Vec<(Month, Sum)>,
    pub total: Sum,
    pub passes: [Pass; 3],
    /// How many months there are when that is fewer than the range.
    pub only: Option<usize>,
    pub now: Month,
}

impl View {
    pub fn new(all: &[DocRun], range: Range, now: Month) -> Self {
        let known = || all.iter().filter_map(|run| Month::of_run(&run.run));
        let first = known().min().unwrap_or(now);
        let last = known().max().unwrap_or(now).max(now);
        let (start, only) = match range {
            Range::Months(n) if first > now.back(n - 1) => (first, Some(first.until(now).count().max(1))),
            Range::Months(n) => (now.back(n - 1), None),
            Range::All => (first, None),
        };
        // Runs whose time cannot be read belong to no month.
        let inside: Vec<&DocRun> = all.iter().filter(|run| range == Range::All || Month::of_run(&run.run).is_some_and(|month| month >= start)).collect();
        let of = |month| Sum::of(inside.iter().copied().filter(|run| Month::of_run(&run.run) == Some(month)));
        Self {
            months: if all.is_empty() { Vec::new() } else { start.until(last).map(|month| (month, of(month))).collect() },
            total: Sum::of(inside.iter().copied()),
            passes: passes(inside.iter().copied()),
            only,
            now,
        }
    }

    pub fn span(&self) -> String {
        self.months.first().zip(self.months.last()).map_or(String::new(), |((first, _), (last, _))| first.span(*last))
    }

    /// This month beside the months before it.
    pub fn hint(&self) -> String {
        let spent = self.months.iter().find(|(month, _)| *month == self.now).map_or(0.0, |(_, sum)| sum.usd);
        let before: Vec<f64> = self.months.iter().filter(|(month, _)| *month < self.now).map(|(_, sum)| sum.usd).collect();
        if before.is_empty() {
            return if spent > 0.0 {
                format!("Mới có số liệu của tháng này ({}), chưa có tháng trước để so.", usd(spent))
            } else {
                "Chưa có tháng trước để so.".into()
            };
        }
        let average = before.iter().sum::<f64>() / before.len() as f64;
        let span = format!("trung bình {} mỗi tháng của {} tháng trước", usd(average), before.len());
        if spent == 0.0 {
            return format!("Tháng này chưa tốn gì; {span}.");
        }
        if average == 0.0 {
            return format!("Tháng này {}, các tháng trước trong khoảng không tốn gì.", usd(spent));
        }
        let more = (spent - average) / average;
        if more.abs() < 0.05 {
            return format!("Tháng này {}, gần bằng {span}.", usd(spent));
        }
        format!("Tháng này {}, {} hơn {} so với {span}.", usd(spent), if more > 0.0 { "cao" } else { "thấp" }, percent(more.abs()))
    }
}

/// The runs of each value of `key`, in the order they first come.
fn grouped<K: PartialEq>(runs: &[DocRun], key: impl Fn(&DocRun) -> K) -> Vec<(K, Vec<&DocRun>)> {
    let mut groups: Vec<(K, Vec<&DocRun>)> = Vec::new();
    for run in runs {
        let k = key(run);
        match groups.iter_mut().find(|(known, _)| *known == k) {
            Some((_, own)) => own.push(run),
            None => groups.push((k, vec![run])),
        }
    }
    groups
}

pub struct ModelRow {
    /// `None` when the core could not write it down.
    pub model: Option<String>,
    pub sum: Sum,
    pub seconds_per_page: Option<f64>,
}

/// The most expensive first.
pub fn by_model(runs: &[DocRun]) -> Vec<ModelRow> {
    let rows = grouped(runs, |run| run.run.model.clone()).into_iter().map(|(model, own)| {
        let timed = own.iter().filter(|run| adds_pages(&run.run)).filter_map(|run| Some((wall_seconds(&run.run)?, run.run.page_count)));
        let (seconds, pages) = timed.fold((0.0, 0), |(s, p), (seconds, pages)| (s + seconds, p + pages));
        ModelRow { model, sum: Sum::of(own), seconds_per_page: (pages > 0).then(|| seconds / f64::from(pages)) }
    });
    let mut rows: Vec<_> = rows.collect();
    rows.sort_by(|a, b| b.sum.usd.total_cmp(&a.sum.usd));
    rows
}

pub struct DocumentRow {
    pub pdf: String,
    pub sum: Sum,
    pub passes: [Pass; 3],
}

/// The most expensive first.
pub fn by_document(runs: &[DocRun]) -> Vec<DocumentRow> {
    let rows = grouped(runs, |run| run.pdf.clone()).into_iter();
    let mut rows: Vec<_> = rows.map(|(pdf, own)| DocumentRow { pdf, sum: Sum::of(own.iter().copied()), passes: passes(own) }).collect();
    rows.sort_by(|a, b| b.sum.usd.total_cmp(&a.sum.usd));
    rows
}

/// Translated documents without a run in the log: made before there was one, or the log is gone.
pub fn without_runs(runs: &[DocRun], library: &[RecentView]) -> usize {
    let logged: HashSet<&str> = runs.iter().map(|run| run.out_dir.as_str()).collect();
    let translated = library.iter().filter(|view| view.entry.status != RecentStatus::New && view.outputs_exist).map(|view| view.entry.out_dir.as_str());
    translated.collect::<HashSet<_>>().difference(&logged).count()
}
