// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "`ChatCitation`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChatCitation {
    #[doc = "May be absent: box of the cited excerpt on the original page, `[x0, y0, x1, y1]` normalized 0..1 in the frame of `paragraphs.json` `src_box` (unrotated CropBox, top-left origin). Once the page gets translated, the app joins it to the paragraph it overlaps most."]
    #[serde(rename = "box", skip_serializing_if = "::std::option::Option::is_none")]
    pub box_: ::std::option::Option<[f64; 4usize]>,
    #[doc = "Number of the `[n]` marker in the answer, from 1. 0 is rejected by Rust `check_items` and the interface, not by the shape."]
    pub n: u32,
    #[doc = "1-based page number of the cited excerpt. Page 0 is rejected by Rust `check_items` and the interface, not by the shape."]
    pub page: u32,
    #[doc = "May be absent (page not translated, or no paragraph matched): paragraph of the translation the excerpt belongs to."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paragraph_id: ::std::option::Option<::std::string::String>,
    #[doc = "Whether the page was translated when the answer was given."]
    pub translated: bool,
}
#[doc = "`ChatEntry`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChatEntry {
    #[doc = "May be absent (no citation): the `[n]` markers of an assistant answer and the place each one points to. Book excerpts are never stored."]
    #[serde(default, skip_serializing_if = "::std::vec::Vec::is_empty")]
    pub citations: ::std::vec::Vec<ChatCitation>,
    pub content: ::std::string::String,
    #[doc = "ISO 8601."]
    pub created_at: ::std::string::String,
    #[doc = "Non-empty (checked by Rust `check_items`)."]
    pub id: ::std::string::String,
    #[doc = "May be absent: paragraph used as context of a user message."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub paragraph_id: ::std::option::Option<::std::string::String>,
    #[doc = "May be absent: selection quoted at the top of a user message."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub quote: ::std::option::Option<::std::string::String>,
    pub role: ChatRole,
    #[doc = "May be absent (an answer about the open passage): what an assistant answer was grounded on."]
    #[serde(skip_serializing_if = "::std::option::Option::is_none")]
    pub scope: ::std::option::Option<ChatScope>,
}
#[doc = "`<out>/chat.json`: the \"Ask AI\" conversation of one translation. Written by the app (Rust `save_chat`, compact JSON plus a newline); read by Rust (strict) and the interface (`sanitizeChat`, field by field). The core never reads it."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChatFile {
    pub messages: ::std::vec::Vec<ChatEntry>,
    #[doc = "Format version, always 2 (assistant answers may carry `scope` and `citations`). Version 1 had neither field; Rust upgrades it on read (the file is only rewritten when the conversation changes), the interface does not check the version."]
    pub version: u32,
}
#[doc = "`ChatRole`"]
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
pub enum ChatRole {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "assistant")]
    Assistant,
}
impl ::std::fmt::Display for ChatRole {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::User => f.write_str("user"),
            Self::Assistant => f.write_str("assistant"),
        }
    }
}
impl ::std::str::FromStr for ChatRole {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "user" => Ok(Self::User),
            "assistant" => Ok(Self::Assistant),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ChatRole {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ChatRole {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`passage`: the open passage, its summary and the glossary; `book`: excerpts found in the whole book."]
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
pub enum ChatScope {
    #[serde(rename = "passage")]
    Passage,
    #[serde(rename = "book")]
    Book,
}
impl ::std::fmt::Display for ChatScope {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Passage => f.write_str("passage"),
            Self::Book => f.write_str("book"),
        }
    }
}
impl ::std::str::FromStr for ChatScope {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "passage" => Ok(Self::Passage),
            "book" => Ok(Self::Book),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ChatScope {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ChatScope {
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
