// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "Normalized rectangle [x0, y0, x1, y1] in 0..1 of the unrotated CropBox, origin top left, 5 decimals."]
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
#[doc = "`<out>/paragraphs.json`, the paragraph map (`parmap.write_map`): for each paragraph, its boxes on the original and on the translation and both texts. Written by the core (indent 1); read by Rust (`load_paragraph_map`: only checks `version` 1 and a `paragraphs` array, then passes the JSON through), the interface (`parseParagraphMap`, record by record) and the core. Up to 64 MB."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ParagraphMapFile {
    #[doc = "May be absent (then 0): commit count of a book translated in parts, equal to `result.json` `book_rev` when both files belong to the same commit."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub book_rev: ::std::option::Option<u64>,
    #[doc = "Which rules found the paragraphs: `twinlex <version>` BabelDOC's own, `twinlex-engine <version>` those of the Rust engine. A paragraph that is found differently has another `source_key`, so a document keeps the rules of its first translation."]
    pub generator: ::std::string::String,
    #[doc = "Sorted by page, then by the index in the id."]
    pub paragraphs: ::std::vec::Vec<ParagraphRecord>,
    #[doc = "ISO 8601 with offset."]
    pub run_started_at: ::std::string::String,
    #[doc = "File name of the original PDF."]
    pub source_pdf: ::std::string::String,
    #[doc = "Always 1."]
    pub version: u64,
}
#[doc = "`ParagraphRecord`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct ParagraphRecord {
    pub dst_boxes: ::std::vec::Vec<Box4>,
    #[doc = "Raw translation with placeholders: what the app's editor shows."]
    pub dst_raw: ::std::string::String,
    #[doc = "Readable translation (style tags removed, placeholders replaced)."]
    pub dst_text: ::std::string::String,
    #[doc = "`p<page>-<index, 2 digits>-<6 hex of the source text hash>`."]
    pub id: ::std::string::String,
    pub kind: ParagraphRecordKind,
    #[doc = "Always written since 2026-11-24 (missing before): BabelDOC layout label (`title`, `text`, `caption`...); null for `toc` and `image`, and when BabelDOC gave none."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub layout_label: ::std::option::Option<::std::string::String>,
    #[doc = "1-based."]
    pub page: ::std::num::NonZeroU64,
    pub source_key: ::std::string::String,
    pub src_box: Box4,
    #[doc = "Source text exactly as the proxy received it (with placeholders)."]
    pub src_raw: ::std::string::String,
    pub src_text: ::std::string::String,
}
#[doc = "`ParagraphRecordKind`"]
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
pub enum ParagraphRecordKind {
    #[serde(rename = "body")]
    Body,
    #[serde(rename = "toc")]
    Toc,
    #[serde(rename = "image")]
    Image,
}
impl ::std::fmt::Display for ParagraphRecordKind {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Body => f.write_str("body"),
            Self::Toc => f.write_str("toc"),
            Self::Image => f.write_str("image"),
        }
    }
}
impl ::std::str::FromStr for ParagraphRecordKind {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "body" => Ok(Self::Body),
            "toc" => Ok(Self::Toc),
            "image" => Ok(Self::Image),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ParagraphRecordKind {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ParagraphRecordKind {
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
