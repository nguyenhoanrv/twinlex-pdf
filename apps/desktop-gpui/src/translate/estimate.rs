//! What a translation will cost and how long it takes: the only place that estimates. The rates are learned from the run logs of the whole
//! library, for the same model, language and review. The log counts characters with the core's own counter, so this is an approximation.

use chrono::DateTime;
use desktop_core::sidecar_files::{RunKind, RunRecord, RunStatus};

use super::plans::plan_of;
use super::source_lang::Lang;
use crate::page_set::PageSet;

/// Rates while nothing was translated yet, per character of the source.
struct Rates {
    usd: f64,
    seconds: f64,
    /// A page without text counts as an average page.
    image_page: usize,
}

/// Measured with the default model: English on the BERT paper (16 pages of 62,710 characters), Japanese on two JXIV papers. Japanese packs
/// more meaning into a character.
fn rates(lang: Lang) -> Rates {
    match lang {
        Lang::En => Rates { usd: 0.2734 / 62_710.0, seconds: 5.1 * 60.0 / 62_710.0, image_page: 3919 },
        Lang::Ja => Rates { usd: 0.0048 / 1000.0, seconds: 0.009, image_page: 3200 },
    }
}

/// A page with fewer characters is a picture.
const IMAGE_PAGE_BELOW: usize = 40;

const ROUGH_NOTE: &str = "ước tính thô, đo từ một bài với model mặc định";

/// Seconds of each step; `None` for one that was never measured. `ocr` only with pages that are pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Steps {
    pub ocr: Option<f64>,
    pub glossary: Option<f64>,
    pub translate: Option<f64>,
    pub map: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Estimate {
    pub pages: usize,
    pub chars: usize,
    /// `None` when no run told its price, or a plan pays.
    pub usd: Option<f64>,
    /// The plan that pays.
    pub plan: Option<&'static str>,
    pub seconds: f64,
    /// `None` without runs to learn from.
    pub steps: Option<Steps>,
    /// No run with this model, language and review yet.
    pub rough: bool,
    pub image_pages: usize,
    /// How many runs it was learned from.
    pub runs: usize,
}

impl Estimate {
    /// Of two translations that become one, of different pages.
    pub fn with(&self, other: &Self) -> Self {
        let add = |a: Option<f64>, b: Option<f64>| Some(a? + b?);
        let steps = self.steps.zip(other.steps).map(|(a, b)| Steps {
            ocr: add(a.ocr, b.ocr),
            glossary: add(a.glossary, b.glossary),
            translate: add(a.translate, b.translate),
            map: add(a.map, b.map),
        });
        Self {
            pages: self.pages + other.pages,
            chars: self.chars + other.chars,
            usd: add(self.usd, other.usd),
            plan: self.plan.filter(|plan| other.plan == Some(plan)),
            seconds: self.seconds + other.seconds,
            steps,
            rough: self.rough || other.rough,
            image_pages: self.image_pages + other.image_pages,
            runs: self.runs.max(other.runs),
        }
    }

    pub fn price(&self) -> String {
        match (self.plan, self.usd) {
            (Some(plan), _) => format!("dùng gói {plan}"),
            (None, None) => "chưa biết giá".into(),
            (None, Some(usd)) => format!("khoảng {}", usd_text(usd)),
        }
    }

    pub fn time(&self) -> String {
        if self.seconds < 90.0 { "dưới 2 phút".into() } else { format!("khoảng {} phút", (self.seconds / 60.0).round()) }
    }

    /// Why the numbers may be far off.
    pub fn note(&self) -> Option<String> {
        let notes = [self.rough.then_some(ROUGH_NOTE), (self.image_pages > 0).then_some("có trang ảnh, tính thô")];
        Some(notes.into_iter().flatten().collect::<Vec<_>>().join("; ")).filter(|note| !note.is_empty())
    }

    /// "34 trang · khoảng 0,45 USD · khoảng 6 phút (…)"
    pub fn line(&self) -> String {
        let note = self.note().map(|note| format!(" ({note})")).unwrap_or_default();
        format!("{} trang · {} · {}{note}", self.pages, self.price(), self.time())
    }
}

/// "0,45 USD"
pub fn usd_text(usd: f64) -> String {
    if usd > 0.0 && usd < 0.01 { "dưới 0,01 USD".into() } else { format!("{usd:.2} USD").replace('.', ",") }
}

/// What the rates depend on.
pub struct Basis<'a> {
    pub history: &'a [&'a RunRecord],
    /// `None`: runs of any model count.
    pub model: Option<&'a str>,
    pub review: bool,
    pub lang: Lang,
}

/// How much text there is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Amount {
    pub chars: usize,
    pub image_pages: usize,
}

impl Amount {
    /// `None` while a page was not counted. `chars` takes pages from 0.
    pub fn of(pages: &PageSet, lang: Lang, chars: impl Fn(usize) -> Option<usize>) -> Option<Self> {
        let mut amount = Self::default();
        for page in pages.iter() {
            let n = chars(page)?;
            if n < IMAGE_PAGE_BELOW {
                amount.image_pages += 1;
                amount.chars += rates(lang).image_page;
            } else {
                amount.chars += n;
            }
        }
        Some(amount)
    }
}

impl Basis<'_> {
    /// Runs that ended well and called the model for everything: a rebuild takes most of it from memory.
    fn learns_from(&self, run: &RunRecord) -> bool {
        run.status == RunStatus::Ok
            && run.kind != RunKind::Rebuild
            && run.chars > 0
            && self.model.is_none_or(|model| run.model.as_deref() == Some(model))
            && run.review_model.is_some() == self.review
            && Lang::of(run.source_lang.as_deref()) == self.lang
    }

    /// `None` while characters are still being counted. The pages of `free` take time but cost nothing: they come from memory.
    pub fn estimate(&self, pages: &PageSet, free: &PageSet, chars: impl Fn(usize) -> Option<usize>) -> Option<Estimate> {
        let amount = Amount::of(pages, self.lang, &chars)?;
        let free = Amount::of(free, self.lang, &chars)?;
        let all = self.of_amount(pages.len(), amount);
        let paid = amount.chars.saturating_sub(free.chars) as f64 / amount.chars.max(1) as f64;
        Some(Estimate { usd: all.usd.map(|usd| usd * paid), ..all })
    }

    /// For text that was counted before.
    pub fn of_amount(&self, pages: usize, amount: Amount) -> Estimate {
        let plan = plan_of(self.model).map(|plan| plan.name);
        let runs: Vec<&RunRecord> = self.history.iter().copied().filter(|run| self.learns_from(run)).collect();
        let chars = amount.chars as f64;
        let per_char = |value: &dyn Fn(&RunRecord) -> Option<f64>| rate(&runs, value, |run| run.chars as f64).map(|rate| rate * chars);
        let known = Estimate { pages, chars: amount.chars, usd: None, plan, seconds: 0.0, steps: None, rough: false, image_pages: amount.image_pages, runs: runs.len() };
        let Some(seconds) = per_char(&wall_seconds) else {
            let rates = rates(self.lang);
            return Estimate { usd: plan.is_none().then_some(chars * rates.usd), seconds: chars * rates.seconds, rough: true, runs: 0, ..known };
        };
        let timing = |step: &'static str| move |run: &RunRecord| run.timing.get(step).copied().flatten();
        let ocr = rate(&runs, &timing("ocr_s"), |run| run.page_count as f64).filter(|_| amount.image_pages > 0);
        let steps = Steps {
            ocr: ocr.map(|per_page| per_page * amount.image_pages as f64),
            glossary: per_char(&timing("glossary_s")),
            translate: per_char(&timing("translate_s")),
            map: per_char(&timing("map_s")),
        };
        Estimate { usd: per_char(&|run| run.cost_usd).filter(|_| plan.is_none()), seconds, steps: Some(steps), ..known }
    }
}

/// How long a run worked, without the downloads of the first use.
pub fn wall_seconds(run: &RunRecord) -> Option<f64> {
    let time = |text: &str| DateTime::parse_from_rfc3339(text).ok();
    let whole = (time(&run.finished_at)? - time(&run.started_at)?).as_seconds_f64();
    Some(whole - run.download_s.unwrap_or(0.0)).filter(|s| *s > 0.0)
}

/// The sum of a value by the sum of a unit, over the runs that have the value.
fn rate(runs: &[&RunRecord], value: &dyn Fn(&RunRecord) -> Option<f64>, unit: impl Fn(&RunRecord) -> f64) -> Option<f64> {
    let (mut values, mut units) = (0.0, 0.0);
    for run in runs {
        if let Some(value) = value(run).filter(|v| v.is_finite()) {
            values += value;
            units += unit(run);
        }
    }
    (units > 0.0).then_some(values / units)
}
