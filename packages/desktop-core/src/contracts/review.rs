// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "An edit of the review pass that was kept (`changed`, also the verbatim reference entries and the Japanese output repairs) or rejected by the guard (`rejected`). Keys in the order the core writes them; `run_id` comes last."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReviewEntry {
    #[doc = "Always written: the draft translation."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub draft: ::std::option::Option<::std::string::String>,
    #[doc = "`rejected` only: the reviewer's text that was rejected."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub edited: ::std::option::Option<::std::string::String>,
    #[doc = "`changed` only: the translation that was used."]
    #[serde(
        rename = "final",
        skip_serializing_if = "::std::option::Option::is_none"
    )]
    pub final_: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent: why the guard rejected it, or what was changed without the reviewer (reference kept verbatim, Japanese repairs)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub reason: ::std::option::Option<::std::string::String>,
    #[doc = "Always written since 2026-11-24; older lines have none and are ignored by Rust."]
    pub run_id: ::std::string::String,
    #[doc = "Joins the paragraph in `paragraphs.json`."]
    pub source_key: ::std::string::String,
    #[doc = "May be absent: length of the source text."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub src_chars: ::std::option::Option<u64>,
    pub status: ReviewEntryStatus,
    #[doc = "Always written: Unix time (seconds, fractional)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ts: ::std::option::Option<f64>,
}
#[doc = "`ReviewEntryStatus`"]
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
pub enum ReviewEntryStatus {
    #[serde(rename = "changed")]
    Changed,
    #[serde(rename = "rejected")]
    Rejected,
}
impl ::std::fmt::Display for ReviewEntryStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Changed => f.write_str("changed"),
            Self::Rejected => f.write_str("rejected"),
        }
    }
}
impl ::std::str::FromStr for ReviewEntryStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "changed" => Ok(Self::Changed),
            "rejected" => Ok(Self::Rejected),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ReviewEntryStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ReviewEntryStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ReviewItemOutcome`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReviewItemOutcome {
    pub changed: bool,
    pub has_digit: bool,
    pub src_chars: u64,
}
#[doc = "The outcome of every paragraph of one reviewed batch, including unchanged ones."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ReviewItems {
    pub items: ::std::vec::Vec<ReviewItemOutcome>,
    #[doc = "Always written since 2026-11-24."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub run_id: ::std::option::Option<::std::string::String>,
    pub status: ReviewItemsStatus,
    #[doc = "Always written."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub ts: ::std::option::Option<f64>,
}
#[doc = "`ReviewItemsStatus`"]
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
pub enum ReviewItemsStatus {
    #[serde(rename = "items")]
    Items,
}
impl ::std::fmt::Display for ReviewItemsStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Items => f.write_str("items"),
        }
    }
}
impl ::std::str::FromStr for ReviewItemsStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "items" => Ok(Self::Items),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ReviewItemsStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ReviewItemsStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "One line of `<out>/review.jsonl`, the review-pass log (`review.ProxyState.log`): only appended to (append and rebuild add to the old log; a new plain translation keeps only the lines of its `run_ids`). Two kinds of line: an edit kept or rejected (`changed`, `rejected`) and the per-batch outcome (`items`). Rust (`parse_review`) reads only the first kind, line by line, and skips every other line (broken, `items`, or without `run_id`)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum ReviewLine {
    Entry(ReviewEntry),
    Items(ReviewItems),
}
impl ::std::convert::From<ReviewEntry> for ReviewLine {
    fn from(value: ReviewEntry) -> Self {
        Self::Entry(value)
    }
}
impl ::std::convert::From<ReviewItems> for ReviewLine {
    fn from(value: ReviewItems) -> Self {
        Self::Items(value)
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
