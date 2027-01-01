// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "Normalized rectangle [x0, y0, x1, y1] in 0..1, origin top left."]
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
#[doc = "`Highlight`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Highlight {
    pub color: HighlightColor,
    #[doc = "ISO 8601."]
    pub created_at: ::std::string::String,
    #[doc = "Non-empty (checked by Rust `check_items`, not by the shape)."]
    pub id: ::std::string::String,
    #[doc = "May be absent; written only as `true` (text no longer found after a rebuild, the highlight now covers the whole paragraph)."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub needs_review: ::std::option::Option<bool>,
    #[doc = "May be absent (no note). Never empty when written by the interface."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub note: ::std::option::Option<::std::string::String>,
    #[doc = "Position of `text` in the paragraph's text; -1 when unknown."]
    pub offset: i64,
    #[doc = "1-based page number. Page 0 is rejected by Rust `check_items`, the interface and the core, not by the shape."]
    pub page: u32,
    #[doc = "Paragraph of `paragraphs.json`; empty when the highlight was made without a paragraph map or outside every paragraph."]
    pub paragraph_id: ::std::string::String,
    #[doc = "Rectangles in the page's rotated view; the interface keeps at most 500."]
    pub rects: ::std::vec::Vec<Box4>,
    pub side: Side,
    #[doc = "Selected text (the interface keeps at most 4000 characters)."]
    pub text: ::std::string::String,
}
#[doc = "yellow: key point, blue: to review, red: mistranslated, green: to remember."]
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
pub enum HighlightColor {
    #[serde(rename = "yellow")]
    Yellow,
    #[serde(rename = "blue")]
    Blue,
    #[serde(rename = "red")]
    Red,
    #[serde(rename = "green")]
    Green,
}
impl ::std::fmt::Display for HighlightColor {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Yellow => f.write_str("yellow"),
            Self::Blue => f.write_str("blue"),
            Self::Red => f.write_str("red"),
            Self::Green => f.write_str("green"),
        }
    }
}
impl ::std::str::FromStr for HighlightColor {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "yellow" => Ok(Self::Yellow),
            "blue" => Ok(Self::Blue),
            "red" => Ok(Self::Red),
            "green" => Ok(Self::Green),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for HighlightColor {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for HighlightColor {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`<out>/notes.json`: highlights and notes of one translation. Written by the app (Rust `save_notes`, compact JSON plus a newline); read by Rust (strict: unknown keys and other versions are rejected), the interface (`sanitizeNotes`, field by field) and the core (`annotate.py`, item by item)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NotesFile {
    pub highlights: ::std::vec::Vec<Highlight>,
    #[doc = "Format version, always 2 (highlights with a color). Version 1 had no `color`; Rust and the core reject it, the interface drops its items."]
    pub version: u32,
}
#[doc = "Which PDF: `src` the original, `dst` the translation."]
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
pub enum Side {
    #[serde(rename = "src")]
    Src,
    #[serde(rename = "dst")]
    Dst,
}
impl ::std::fmt::Display for Side {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Src => f.write_str("src"),
            Self::Dst => f.write_str("dst"),
        }
    }
}
impl ::std::str::FromStr for Side {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "src" => Ok(Self::Src),
            "dst" => Ok(Self::Dst),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for Side {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for Side {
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
