// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "`Box4`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct Box4(pub [f64; 4usize]);
impl ::std::ops::Deref for Box4 {
    type Target = [f64; 4usize];
    fn deref(&self) -> &[f64; 4usize] {
        &self.0
    }
}
impl ::std::convert::From<Box4> for [f64; 4usize] {
    fn from(value: Box4) -> Self {
        value.0
    }
}
impl ::std::convert::From<[f64; 4usize]> for Box4 {
    fn from(value: [f64; 4usize]) -> Self {
        Self(value)
    }
}
#[doc = "`DrawnFigure`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct DrawnFigure {
    #[serde(rename = "box")]
    pub box_: Box4,
    pub page: ::std::num::NonZeroU64,
}
#[doc = "`FailedFigure`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct FailedFigure {
    pub error: ::std::string::String,
    pub page: ::std::num::NonZeroU64,
}
#[doc = "Three forms: `{\"found\": 0, \"drawn\": []}` when no figure was found, the report of `imagepage.figures.translate_figures` (`found`, `drawn`, `failed`, `skipped_outputs`, `warnings`, `untranslated`), or `{\"error\"}` when the step failed. Every key is optional so that all forms read."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct FiguresReport {
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub drawn: ::std::vec::Vec<DrawnFigure>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub failed: ::std::vec::Vec<FailedFigure>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub found: ::std::option::Option<u64>,
    #[doc = "File names of the outputs the labels could not be drawn on."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub skipped_outputs: ::std::vec::Vec<::std::string::String>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub untranslated: ::std::vec::Vec<PageText>,
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub warnings: ::std::vec::Vec<LayoutWarning>,
}
#[doc = "The keys of the first translation's `result.json` among `model`, `review_model`, `glossary_report`, `glossary_usage`, `usage`, `cost_usd`, `billing`, `elapsed_s`, `finished_at`, `proxy_stats`, `timing` that it had."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct FirstRun {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub billing: ::std::option::Option<FirstRunBilling>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cost_usd: ::std::option::Option<f64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub elapsed_s: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub finished_at: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub glossary_report: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub glossary_usage: ::std::option::Option<PassUsage>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub proxy_stats: ::std::option::Option<ProxyStats>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub review_model: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub timing: ::std::option::Option<Timing>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<Usage>,
}
#[doc = "`FirstRunBilling`"]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum FirstRunBilling {
    #[serde(rename = "api")]
    Api,
    #[serde(rename = "plan")]
    Plan,
}
impl ::std::fmt::Display for FirstRunBilling {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Api => f.write_str("api"),
            Self::Plan => f.write_str("plan"),
        }
    }
}
impl ::std::str::FromStr for FirstRunBilling {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "api" => Ok(Self::Api),
            "plan" => Ok(Self::Plan),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for FirstRunBilling {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for FirstRunBilling {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`LayoutWarning`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct LayoutWarning {
    pub block: u64,
    pub page: ::std::num::NonZeroU64,
    #[doc = "First 60 characters."]
    pub text: ::std::string::String,
    #[serde(rename = "type")]
    pub type_: ::std::string::String,
}
#[doc = "`PageText`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PageText {
    pub page: ::std::num::NonZeroU64,
    pub text: ::std::string::String,
}
#[doc = "Usage of one LLM pass (`LLM.usage_report`)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct PassUsage {
    #[doc = "Always written since 2026-12-24, missing before (then `api`): who paid the calls of this pass, an API key or a subscription (`plan`; then `cost_usd` is null because such a call has no price of its own)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub billing: ::std::option::Option<PassUsageBilling>,
    pub calls: u64,
    pub completion_tokens: u64,
    #[doc = "Always written; null when a call has no known price (neither the provider nor the catalog has one) or was paid by a plan."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cost_usd: ::std::option::Option<f64>,
    pub prompt_tokens: u64,
}
#[doc = "Always written since 2026-12-24, missing before (then `api`): who paid the calls of this pass, an API key or a subscription (`plan`; then `cost_usd` is null because such a call has no price of its own)."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum PassUsageBilling {
    #[serde(rename = "api")]
    Api,
    #[serde(rename = "plan")]
    Plan,
}
impl ::std::fmt::Display for PassUsageBilling {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Api => f.write_str("api"),
            Self::Plan => f.write_str("plan"),
        }
    }
}
impl ::std::str::FromStr for PassUsageBilling {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "api" => Ok(Self::Api),
            "plan" => Ok(Self::Plan),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for PassUsageBilling {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for PassUsageBilling {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Counters of the review proxy. `reviewed`, `rejected` count requests (batches); `changed`, `reviewed_items`, `changed_items` count paragraphs; `override`, `memory`, `resume`, `llm_items` count paragraphs by source. Counters that appear only when used (e.g. `placeholder_retries`) may be added."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ProxyStats {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub changed: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub changed_items: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub errors: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub llm_items: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub memory: ::std::option::Option<u64>,
    #[serde(
        rename = "override",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub override_: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub passthrough: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rejected: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub requests: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub resume: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reviewed: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reviewed_items: ::std::option::Option<u64>,
    #[serde(flatten)]
    pub extra: ::std::collections::BTreeMap<::std::string::String, u64>,
}
#[doc = "`RejectedOverride`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RejectedOverride {
    #[doc = "Paragraph id of `overrides.json` (the `source_key` when unknown)."]
    pub id: ::std::string::String,
    pub reason: ::std::string::String,
}
#[doc = "One part of a book (`book.segment_of`). Every key is always written."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct Segment {
    pub finished_at: ::std::string::String,
    #[doc = "Null when the price is unknown."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub glossary_usd: ::std::option::Option<f64>,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub model: ::std::option::Option<::std::string::String>,
    #[doc = "Canonical pages of the part; null for the whole document."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub pages: ::std::option::Option<::std::string::String>,
    #[doc = "The rest of `elapsed_s`."]
    pub setup_s: f64,
    #[doc = "Seconds of the steps measured in `timing`."]
    pub translate_s: f64,
    #[doc = "Null when the price is unknown."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub translate_usd: ::std::option::Option<f64>,
}
#[doc = "`prepare`: downloading files the run needs and the app does not carry (first use only, once per set of files), before any call that costs money."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum Stage {
    #[serde(rename = "prepare")]
    Prepare,
    #[serde(rename = "ocr")]
    Ocr,
    #[serde(rename = "glossary")]
    Glossary,
    #[serde(rename = "translate")]
    Translate,
}
impl ::std::fmt::Display for Stage {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Prepare => f.write_str("prepare"),
            Self::Ocr => f.write_str("ocr"),
            Self::Glossary => f.write_str("glossary"),
            Self::Translate => f.write_str("translate"),
        }
    }
}
impl ::std::str::FromStr for Stage {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "prepare" => Ok(Self::Prepare),
            "ocr" => Ok(Self::Ocr),
            "glossary" => Ok(Self::Glossary),
            "translate" => Ok(Self::Translate),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Stage {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Stage {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Seconds per measured step (`glossary_s`, `translate_s`, `toc_s`, `figures_s`, `map_s`, `retouch_s`, `ocr_s`, `vision_s`, `render_s`); a step that did not run is absent."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct Timing(pub ::std::collections::BTreeMap<::std::string::String, f64>);
impl ::std::ops::Deref for Timing {
    type Target = ::std::collections::BTreeMap<::std::string::String, f64>;
    fn deref(&self) -> &::std::collections::BTreeMap<::std::string::String, f64> {
        &self.0
    }
}
impl ::std::convert::From<Timing> for ::std::collections::BTreeMap<::std::string::String, f64> {
    fn from(value: Timing) -> Self {
        value.0
    }
}
impl ::std::convert::From<::std::collections::BTreeMap<::std::string::String, f64>> for Timing {
    fn from(value: ::std::collections::BTreeMap<::std::string::String, f64>) -> Self {
        Self(value)
    }
}
#[doc = "Two forms: the report of `tocpage.retouch_contents` (`pages`, `skipped`, `scanned`) or `{\"error\"}` when the step failed. Every key is optional so that both forms (and older files) read."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, Default, PartialEq)]
pub struct TocReport {
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[doc = "1-based pages redrawn."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub pages: ::std::vec::Vec<::std::num::NonZeroU64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scanned: ::std::option::Option<bool>,
    #[doc = "1-based contents pages left as they were."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub skipped: ::std::vec::Vec<::std::num::NonZeroU64>,
}
#[doc = "One stdout line of `twinlex translate --progress-json` (`events.Progress`), flushed at once; logs for people go to stderr. Rust (`translate.rs`) parses each line as a `serde_json::Value` and forwards it on `translate://event`; the interface casts it. New keys may be added, existing ones never change meaning."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "type")]
pub enum TranslateEvent {
    #[doc = "StageEvent\n\nA stage starts."]
    #[serde(rename = "stage")]
    Stage {
        #[doc = "Always written: USD spent by this run so far, never decreasing, equal to `result.cost_usd` at the last event before `done`; null when a price is unknown or a plan pays."]
        #[serde(skip_serializing_if = "::std::option::Option::is_none")]
        cost_usd: ::std::option::Option<f64>,
        message: ::std::string::String,
        stage: Stage,
    },
    #[doc = "ProgressEvent"]
    #[serde(rename = "progress")]
    Progress {
        #[doc = "Always written, as in `stage`."]
        #[serde(skip_serializing_if = "::std::option::Option::is_none")]
        cost_usd: ::std::option::Option<f64>,
        #[doc = "Always written; null when the step only knows a percentage."]
        #[serde(deserialize_with = "::std::option::Option::deserialize")]
        current: ::std::option::Option<u64>,
        message: ::std::string::String,
        #[doc = "0 to 100, one decimal."]
        percent: f64,
        stage: Stage,
        #[doc = "Always written; null when the step only knows a percentage."]
        #[serde(deserialize_with = "::std::option::Option::deserialize")]
        total: ::std::option::Option<u64>,
    },
    #[doc = "DoneEvent\n\nThe run finished; written after the `runs.jsonl` line."]
    #[serde(rename = "done")]
    Done { result: TranslateResult },
    #[doc = "ErrorEvent"]
    #[serde(rename = "error")]
    Error {
        #[doc = "Always written by the current core: the run was cancelled, not failed."]
        #[serde(skip_serializing_if = "::std::option::Option::is_none")]
        cancelled: ::std::option::Option<bool>,
        #[doc = "May be absent: as `error_code` of `result.json` (`auth`, `plan_limit`, `billing`, `gateway`, `network`, `rate_limit`, `truncated`, `pdf_password`, `pdf_broken`, `pdf_translated`, `disk_full`, `file_access`, `asset_download`...)."]
        #[serde(skip_serializing_if = "::std::option::Option::is_none")]
        code: ::std::option::Option<::std::string::String>,
        #[doc = "Always written; null when there is no log yet."]
        #[serde(deserialize_with = "::std::option::Option::deserialize")]
        log_path: ::std::option::Option<::std::string::String>,
        message: ::std::string::String,
    },
}
#[doc = "`<out>/result.json`, written by the core after every run (also failed and cancelled ones, which go to `last-run.json` when a good translation already exists) and the payload of the `done` progress event. Indent 2. Readers: Rust takes single keys out of a `serde_json::Value` (`status`, `finished_at`, `paragraph_map_error`, `run_ids`, `input`, titles); the interface casts it; the core reads it as a dict. Every reader must tolerate older files, so only keys written since `status` exists (2026-11-20) are required; each key's description says whether it is always written (maybe null) or may be absent. Key order depends on the path the run took (image pages, rebuild, append, the no-op rebuild each insert some keys at another point), so the order of `properties` is the order of a plain text run, with the keys of the other paths where they most often appear. Keys typed by a definition may be absent: `timing` (failed early), `glossary_usage` (glossary reused or given), `proxy_stats` (failed before the proxy started), `toc` (contents step off or not reached), `figures` (figure-label step off, not reached or no OCR engine), `usage` (no LLM created yet; then also no `cost_usd`), `first_run` (written by append and rebuild: the first translation's figures)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TranslateResult {
    #[doc = "May be absent: pages of the last append."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub appended: ::std::option::Option<::std::string::String>,
    #[doc = "Always written together with `usage` since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription. A null `cost_usd` then means that there is no price, not that it is unknown."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub billing: ::std::option::Option<TranslateResultBilling>,
    #[doc = "May be absent (then 0): commit count of the book, as in `paragraphs.json`."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub book_rev: ::std::option::Option<u64>,
    #[doc = "May be absent: written when `cost_usd` is null."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cost_note: ::std::option::Option<::std::string::String>,
    #[doc = "Written together with `usage`; null when a pass has an unknown price."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cost_usd: ::std::option::Option<f64>,
    #[doc = "Always written: whole seconds."]
    pub elapsed_s: u64,
    #[doc = "May be absent: error message of a failed run."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent: why the run failed, when there is a code for it. Model calls. At once, because no call can succeed any more: `auth`, the key or the sign-in is refused; `plan_limit`, the plan's quota is used up; `billing`, out of money or credits; `gateway`, the model gateway cannot run. At the end, because requests that failed after their retries left paragraphs untranslated: `network`, `rate_limit`, `internal`, or `bad_request` or `truncated` (answers cut at the model's length limit) when nothing was translated at all. In every case the next run translates only what is missing. Files: `disk_full`, `file_access` (no permission, or another program holds the file). `asset_download`: a file the run needs first could not be downloaded; nothing was paid for. An input PDF refused before the run (`pdf_password`, `pdf_broken`, `pdf_translated`) writes no result.json: those codes come only with the `error` event. Other values may be added."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub error_code: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub figures: ::std::option::Option<FiguresReport>,
    #[doc = "Always written: ISO 8601 with offset."]
    pub finished_at: ::std::string::String,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub first_run: ::std::option::Option<FirstRun>,
    #[doc = "May be absent (failed early): path of the glossary CSV used."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub glossary: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent: core glossary merged with `glossary-user.csv`."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub glossary_effective: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent: path of the glossary report (not written with `--glossary`)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub glossary_report: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent; only `true`."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub glossary_reused: ::std::option::Option<bool>,
    #[doc = "May be absent: user terms that changed since the last successful run."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub glossary_terms_changed: ::std::vec::Vec<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub glossary_usage: ::std::option::Option<PassUsage>,
    #[doc = "May be absent (failed early)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub image_mode: ::std::option::Option<TranslateResultImageMode>,
    #[doc = "May be absent: 1-based pages translated by redrawing an image."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub image_pages: ::std::vec::Vec<::std::num::NonZeroU64>,
    #[doc = "May be absent."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub image_unchanged: ::std::vec::Vec<PageText>,
    #[doc = "May be absent."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub image_untranslated: ::std::vec::Vec<PageText>,
    #[doc = "Always written: absolute path of the original PDF."]
    pub input: ::std::string::String,
    #[doc = "May be absent: redraw warnings of image pages."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub layout_warnings: ::std::vec::Vec<LayoutWarning>,
    #[doc = "Always written."]
    pub model: ::std::string::String,
    #[doc = "May be absent: every model that worked on this translation, in order. Written when the run went on with the paragraphs another model had translated before its calls failed; `model` is the last one."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub models: ::std::vec::Vec<::std::string::String>,
    #[doc = "May be absent: path of the OCRed PDF of a scan."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ocr: ::std::option::Option<::std::string::String>,
    #[doc = "Always written: absolute path of the translation directory."]
    pub out_dir: ::std::string::String,
    #[doc = "May be absent (failed before the PDFs existed): absolute paths of `<name>.vi.*.pdf`."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub outputs: ::std::vec::Vec<::std::string::String>,
    #[doc = "May be absent: overrides that were not applied."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub override_rejected: ::std::vec::Vec<RejectedOverride>,
    #[doc = "Always written: pages translated so far (canonical `--pages` string), null for the whole document."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub pages: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paragraph_count: ::std::option::Option<u64>,
    #[doc = "May be absent: path of `paragraphs.json`."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paragraph_map: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent: why no paragraph map was built (the translation is still readable)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paragraph_map_error: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paragraph_map_llm_items: ::std::option::Option<u64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub proxy_stats: ::std::option::Option<ProxyStats>,
    #[doc = "Always written since 2026-11-20."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub qps: ::std::option::Option<f64>,
    #[doc = "May be absent; only `true` after a rebuild."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rebuild: ::std::option::Option<bool>,
    #[doc = "May be absent: pages rebuilt by the last rebuild (empty when nothing had to be rebuilt)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub rebuilt_pages: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent: how those pages were translated again; `reuse` (translation memory first) or `fresh` (sent to the LLM again)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retranslate_mode: ::std::option::Option<TranslateResultRetranslateMode>,
    #[doc = "May be absent: already translated pages that the last append translated again (`--retranslate`)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub retranslated: ::std::option::Option<::std::string::String>,
    #[doc = "Always written; null when the review pass is off."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub review_model: ::std::option::Option<::std::string::String>,
    #[doc = "Always written since 2026-11-24: the run that wrote this file."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub run_id: ::std::option::Option<::std::string::String>,
    #[doc = "Always written since 2026-11-24: every run still part of this translation (filters `review.jsonl`)."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub run_ids: ::std::vec::Vec<::std::string::String>,
    #[doc = "Written on success since 2026-11-23: parts of a book translated in parts; missing before (then one part)."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub segments: ::std::vec::Vec<Segment>,
    #[doc = "Always written since 2026-11-27; missing before (then English)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source_lang: ::std::option::Option<TranslateResultSourceLang>,
    #[doc = "May be absent: sha256 of the original PDF (append and rebuild)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source_sha256: ::std::option::Option<::std::string::String>,
    #[doc = "Always written. A file without it predates the format and has to be translated again."]
    pub status: TranslateResultStatus,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub timing: ::std::option::Option<Timing>,
    #[doc = "Always written on success since 2026-11-24; null when unknown."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
    #[doc = "Always written on success since 2026-11-24; null when unknown."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title_vi: ::std::option::Option<::std::string::String>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub toc: ::std::option::Option<TocReport>,
    #[doc = "May be absent (the run failed before counting pages)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total_pages: ::std::option::Option<u64>,
    #[doc = "May be absent: 1-based pages that are pictures and were not read, so they stay as they are. A picture that was read and has no text is not among them."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub unread_pages: ::std::vec::Vec<::std::num::NonZeroU64>,
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub usage: ::std::option::Option<Usage>,
    #[doc = "Always written: core version."]
    pub version: ::std::string::String,
    #[doc = "May be absent: PDF with the hidden text layer of the image pages."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub vision_layer: ::std::option::Option<::std::string::String>,
    #[doc = "Always written since 2026-11-20."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub workers: ::std::option::Option<u64>,
}
#[doc = "Always written together with `usage` since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription. A null `cost_usd` then means that there is no price, not that it is unknown."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum TranslateResultBilling {
    #[serde(rename = "api")]
    Api,
    #[serde(rename = "plan")]
    Plan,
}
impl ::std::fmt::Display for TranslateResultBilling {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Api => f.write_str("api"),
            Self::Plan => f.write_str("plan"),
        }
    }
}
impl ::std::str::FromStr for TranslateResultBilling {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "api" => Ok(Self::Api),
            "plan" => Ok(Self::Plan),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for TranslateResultBilling {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TranslateResultBilling {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "May be absent (failed early)."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum TranslateResultImageMode {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "overlay")]
    Overlay,
    #[serde(rename = "babeldoc")]
    Babeldoc,
}
impl ::std::fmt::Display for TranslateResultImageMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Auto => f.write_str("auto"),
            Self::Overlay => f.write_str("overlay"),
            Self::Babeldoc => f.write_str("babeldoc"),
        }
    }
}
impl ::std::str::FromStr for TranslateResultImageMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "auto" => Ok(Self::Auto),
            "overlay" => Ok(Self::Overlay),
            "babeldoc" => Ok(Self::Babeldoc),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for TranslateResultImageMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TranslateResultImageMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "May be absent: how those pages were translated again; `reuse` (translation memory first) or `fresh` (sent to the LLM again)."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum TranslateResultRetranslateMode {
    #[serde(rename = "reuse")]
    Reuse,
    #[serde(rename = "fresh")]
    Fresh,
}
impl ::std::fmt::Display for TranslateResultRetranslateMode {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Reuse => f.write_str("reuse"),
            Self::Fresh => f.write_str("fresh"),
        }
    }
}
impl ::std::str::FromStr for TranslateResultRetranslateMode {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "reuse" => Ok(Self::Reuse),
            "fresh" => Ok(Self::Fresh),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for TranslateResultRetranslateMode {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TranslateResultRetranslateMode {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Always written since 2026-11-27; missing before (then English)."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum TranslateResultSourceLang {
    #[serde(rename = "en")]
    En,
    #[serde(rename = "ja")]
    Ja,
}
impl ::std::fmt::Display for TranslateResultSourceLang {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::En => f.write_str("en"),
            Self::Ja => f.write_str("ja"),
        }
    }
}
impl ::std::str::FromStr for TranslateResultSourceLang {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "en" => Ok(Self::En),
            "ja" => Ok(Self::Ja),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for TranslateResultSourceLang {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TranslateResultSourceLang {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Always written. A file without it predates the format and has to be translated again."]
#[derive(
    :: serde :: Deserialize,
    :: serde :: Serialize,
    Clone,
    Copy,
    Debug,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
)]
pub enum TranslateResultStatus {
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "cancelled")]
    Cancelled,
}
impl ::std::fmt::Display for TranslateResultStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Ok => f.write_str("ok"),
            Self::Error => f.write_str("error"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}
impl ::std::str::FromStr for TranslateResultStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "ok" => Ok(Self::Ok),
            "error" => Ok(Self::Error),
            "cancelled" => Ok(Self::Cancelled),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for TranslateResultStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TranslateResultStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Pass name (`glossary`, `draft`, `review`) to its usage."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct Usage(pub ::std::collections::BTreeMap<::std::string::String, PassUsage>);
impl ::std::ops::Deref for Usage {
    type Target = ::std::collections::BTreeMap<::std::string::String, PassUsage>;
    fn deref(&self) -> &::std::collections::BTreeMap<::std::string::String, PassUsage> {
        &self.0
    }
}
impl ::std::convert::From<Usage>
    for ::std::collections::BTreeMap<::std::string::String, PassUsage>
{
    fn from(value: Usage) -> Self {
        value.0
    }
}
impl ::std::convert::From<::std::collections::BTreeMap<::std::string::String, PassUsage>>
    for Usage
{
    fn from(value: ::std::collections::BTreeMap<::std::string::String, PassUsage>) -> Self {
        Self(value)
    }
}
#[doc = " Error types."]
pub mod error {
    #[doc = r" Error from a `TryFrom` or `FromStr` implementation."]
    pub struct ConversionError(::std::borrow::Cow<'static, str>);
    impl ::std::error::Error for ConversionError {}
    impl ::std::fmt::Display for ConversionError {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> Result<(), ::std::fmt::Error> {
            ::std::fmt::Display::fmt(&self.0, f)
        }
    }
    impl ::std::fmt::Debug for ConversionError {
        fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> Result<(), ::std::fmt::Error> {
            ::std::fmt::Debug::fmt(&self.0, f)
        }
    }
    impl From<&'static str> for ConversionError {
        fn from(value: &'static str) -> Self {
            Self(value.into())
        }
    }
    impl From<String> for ConversionError {
        fn from(value: String) -> Self {
            Self(value.into())
        }
    }
}
