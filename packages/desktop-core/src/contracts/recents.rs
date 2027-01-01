// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "`RecentEntry`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct RecentEntry {
    #[doc = "ISO 8601 time the item entered the library; missing in items added by older versions (never written as null)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub added_at: ::std::option::Option<::std::string::String>,
    #[doc = "ISO 8601 date of the translation."]
    pub date: ::std::string::String,
    #[doc = "Always written (null when never read); missing in older files. 1-based page being read, set only by `set_last_page`."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_page: ::std::option::Option<u32>,
    #[doc = "Always written (null when never read); missing in older files."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub last_read_at: ::std::option::Option<::std::string::String>,
    #[doc = "Always written (null when unknown); read as optional."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub model: ::std::option::Option<::std::string::String>,
    #[doc = "ISO 8601 time of the last opening; the library is sorted by it."]
    pub opened_at: ::std::string::String,
    #[doc = "Absolute path of the translation directory."]
    pub out_dir: ::std::string::String,
    #[doc = "Always written: translated pages as a `--pages` string, null for the whole document; read as optional."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub pages: ::std::option::Option<::std::string::String>,
    #[doc = "Absolute path of the original PDF."]
    pub pdf: ::std::string::String,
    pub status: RecentStatus,
    #[doc = "Always written (null when unknown); missing in older files. Title from `result.json`, cleaned and cut to 300 characters."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title: ::std::option::Option<::std::string::String>,
    #[doc = "Always written (null when unknown); missing in older files."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub title_vi: ::std::option::Option<::std::string::String>,
    #[doc = "Always written (null when unknown); read as optional."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub total_pages: ::std::option::Option<u32>,
}
#[doc = "`new`: opened but never translated; `needs_retranslate`: `result.json` is not in the core's current format."]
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
pub enum RecentStatus {
    #[serde(rename = "new")]
    New,
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "needs_retranslate")]
    NeedsRetranslate,
}
impl ::std::fmt::Display for RecentStatus {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::New => f.write_str("new"),
            Self::Ok => f.write_str("ok"),
            Self::Error => f.write_str("error"),
            Self::NeedsRetranslate => f.write_str("needs_retranslate"),
        }
    }
}
impl ::std::str::FromStr for RecentStatus {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "new" => Ok(Self::New),
            "ok" => Ok(Self::Ok),
            "error" => Ok(Self::Error),
            "needs_retranslate" => Ok(Self::NeedsRetranslate),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for RecentStatus {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for RecentStatus {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`recents.json` in the app's data directory: the library. Written and read only by Rust (`recents.rs`); the interface gets `RecentView` items over IPC. Each item is read on its own: an item this version cannot read is kept verbatim and written back, so items may carry unknown keys."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct RecentsFile(pub ::std::vec::Vec<RecentEntry>);
impl ::std::ops::Deref for RecentsFile {
    type Target = ::std::vec::Vec<RecentEntry>;
    fn deref(&self) -> &::std::vec::Vec<RecentEntry> {
        &self.0
    }
}
impl ::std::convert::From<RecentsFile> for ::std::vec::Vec<RecentEntry> {
    fn from(value: RecentsFile) -> Self {
        value.0
    }
}
impl ::std::convert::From<::std::vec::Vec<RecentEntry>> for RecentsFile {
    fn from(value: ::std::vec::Vec<RecentEntry>) -> Self {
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
