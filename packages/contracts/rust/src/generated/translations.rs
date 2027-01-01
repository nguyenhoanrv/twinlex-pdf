// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "`MemoryItem`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct MemoryItem {
    #[doc = "Final translation (after review and guards)."]
    pub out: ::std::string::String,
    #[doc = "Source text as received, stripped."]
    pub src: ::std::string::String,
}
#[doc = "`<out>/translations.json`, the translation memory (`memory.TranslationMemory.save`): source text the proxy received to its final translation. Written by the core (atomic, compact); read by the core (`load`: whole file refused on another version, model or source language; items that are not two strings are dropped one by one) and by Rust (`load_rebuild_baseline`, read only: `version` 1, then `out` of each item, other items dropped)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct TranslationMemoryFile {
    #[doc = "Written by the Rust engine only: sha256 of the glossary table the translations were made with, before the user's terms. That engine answers from the memory only when the table in use has the same content; without this key it compares the `glossary` of result.json and the age of the files."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub glossary_sha256: ::std::option::Option<::std::string::String>,
    #[doc = "`source_key` to its entry."]
    pub items: ::std::collections::BTreeMap<::std::string::String, MemoryItem>,
    #[doc = "Always written: model that produced the translations; may be null."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub model: ::std::option::Option<::std::string::String>,
    #[doc = "Always written since 2026-11-27; missing before (then English)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub source_lang: ::std::option::Option<TranslationMemoryFileSourceLang>,
    #[doc = "Always 1."]
    pub version: u64,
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
pub enum TranslationMemoryFileSourceLang {
    #[serde(rename = "en")]
    En,
    #[serde(rename = "ja")]
    Ja,
}
impl ::std::fmt::Display for TranslationMemoryFileSourceLang {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::En => f.write_str("en"),
            Self::Ja => f.write_str("ja"),
        }
    }
}
impl ::std::str::FromStr for TranslationMemoryFileSourceLang {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "en" => Ok(Self::En),
            "ja" => Ok(Self::Ja),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for TranslationMemoryFileSourceLang {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for TranslationMemoryFileSourceLang {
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
