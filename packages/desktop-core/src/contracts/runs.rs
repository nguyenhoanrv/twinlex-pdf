// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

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
#[doc = "One line of `<out>/runs.jsonl`, the run ledger (`runs.py`): one line per translate, append or rebuild run, including failed and cancelled ones; only appended to. Read by Rust (`parse_runs`, line by line: a broken line is skipped) for the Statistics screen and the estimates. Keys in the order `Run.record` writes them. Fields Rust reads as optional are not required even when always written."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RunRecord {
    #[doc = "Always written since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub billing: ::std::option::Option<RunRecordBilling>,
    pub changed_items: u64,
    #[doc = "Characters of the text layer of those pages (the counter of `ocr.py`)."]
    pub chars: u64,
    #[doc = "Always written; null when a pass has an unknown price or was paid by a plan."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub cost_usd: ::std::option::Option<f64>,
    #[doc = "Only when the run first downloaded files it needs (stage `prepare`): seconds of `finished_at` - `started_at` that say nothing about the speed of translating."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub download_s: ::std::option::Option<f64>,
    #[doc = "ISO 8601 with offset."]
    pub finished_at: ::std::string::String,
    pub kind: RunRecordKind,
    #[doc = "Always written, may be null."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    pub page_count: u32,
    #[doc = "Pages of this run (1-based `--pages` string)."]
    pub pages: ::std::string::String,
    #[doc = "Always written; null when the review pass is off."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub review_model: ::std::option::Option<::std::string::String>,
    pub reviewed_items: u64,
    #[doc = "Start time plus a random part, e.g. `20261127T214200-e55ce2`."]
    pub run_id: ::std::string::String,
    #[doc = "Always written; missing in lines written before 2026-11-27 (then English)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source_lang: ::std::option::Option<RunRecordSourceLang>,
    #[doc = "ISO 8601 with offset."]
    pub started_at: ::std::string::String,
    pub status: RunRecordStatus,
    #[doc = "Seconds per step: `ocr_s`, `glossary_s`, `translate_s`, `map_s` always present (null when the step did not run), plus any other measured step."]
    pub timing: ::std::collections::BTreeMap<::std::string::String, ::std::option::Option<f64>>,
    #[doc = "Always the three passes `glossary`, `draft`, `review` (all zero when a pass made no call)."]
    pub usage: ::std::collections::BTreeMap<::std::string::String, PassUsage>,
}
#[doc = "Always written since 2026-12-24, missing before (then `api`): `plan` when some pass was paid by a subscription."]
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
pub enum RunRecordBilling {
    #[serde(rename = "api")]
    Api,
    #[serde(rename = "plan")]
    Plan,
}
impl ::std::fmt::Display for RunRecordBilling {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Api => f.write_str("api"),
            Self::Plan => f.write_str("plan"),
        }
    }
}
impl ::std::str::FromStr for RunRecordBilling {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "api" => Ok(Self::Api),
            "plan" => Ok(Self::Plan),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for RunRecordBilling {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for RunRecordBilling {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`RunRecordKind`"]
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
pub enum RunRecordKind {
    #[serde(rename = "translate")]
    Translate,
    #[serde(rename = "append")]
    Append,
    #[serde(rename = "rebuild")]
    Rebuild,
}
impl ::std::fmt::Display for RunRecordKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Translate => f.write_str("translate"),
            Self::Append => f.write_str("append"),
            Self::Rebuild => f.write_str("rebuild"),
        }
    }
}
impl ::std::str::FromStr for RunRecordKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "translate" => Ok(Self::Translate),
            "append" => Ok(Self::Append),
            "rebuild" => Ok(Self::Rebuild),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for RunRecordKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for RunRecordKind {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "Always written; missing in lines written before 2026-11-27 (then English)."]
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
pub enum RunRecordSourceLang {
    #[serde(rename = "en")]
    En,
    #[serde(rename = "ja")]
    Ja,
}
impl ::std::fmt::Display for RunRecordSourceLang {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::En => f.write_str("en"),
            Self::Ja => f.write_str("ja"),
        }
    }
}
impl ::std::str::FromStr for RunRecordSourceLang {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "en" => Ok(Self::En),
            "ja" => Ok(Self::Ja),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for RunRecordSourceLang {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for RunRecordSourceLang {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`RunRecordStatus`"]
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
pub enum RunRecordStatus {
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "cancelled")]
    Cancelled,
}
impl ::std::fmt::Display for RunRecordStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Ok => f.write_str("ok"),
            Self::Error => f.write_str("error"),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}
impl ::std::str::FromStr for RunRecordStatus {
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
impl ::std::convert::TryFrom<&str> for RunRecordStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for RunRecordStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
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
