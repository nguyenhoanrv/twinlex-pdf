// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "An AG-UI event: camelCase keys, `type` in SCREAMING_SNAKE_CASE (`RUN_STARTED`, `TEXT_MESSAGE_CONTENT`, `RUN_ERROR`...). `RUN_ERROR.code` is `cancelled` (the user pressed Stop: what has arrived is kept), `interrupted` (the process stopped or was restarted: nothing is kept), or an error of the question (`bad_request`, `busy`, `timeout`, `llm`, `internal`)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AgUiEvent {
    #[serde(rename = "type")]
    pub type_: ::std::string::String,
}
#[doc = "One stdout line of `twinlex assist --stdio` (`assist.serve`); logs go to stderr. A line is either outside any question (`ready`, a session `error` with no `id`) or one AG-UI event of the question `id`, wrapped in an envelope because several questions share one stdout and AG-UI text events carry no run id. This schema describes the envelope only; the AG-UI event inside is checked with `ag-ui-protocol` (core) and `@ag-ui/core` (UI). Rust (`assist.rs`) parses each line as a `serde_json::Value`, reads only `id`, `event.type` and `event.code`, and forwards it on `assist://event`; it also writes `RUN_ERROR` lines of its own (process gone, Stop before the question reached the core)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum AssistEvent {
    ReadyEvent {
        #[serde(rename = "type")]
        type_: ReadyEventType,
        #[doc = "Core version."]
        version: ::std::string::String,
    },
    SessionErrorEvent {
        message: ::std::string::String,
        #[serde(rename = "type")]
        type_: SessionErrorEventType,
    },
    RunEventLine {
        event: AgUiEvent,
        #[doc = "Request id of the question (also the AG-UI `runId`)."]
        id: ::std::string::String,
    },
}
#[doc = "`ReadyEventType`"]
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
pub enum ReadyEventType {
    #[serde(rename = "ready")]
    Ready,
}
impl ::std::fmt::Display for ReadyEventType {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Ready => f.write_str("ready"),
        }
    }
}
impl ::std::str::FromStr for ReadyEventType {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "ready" => Ok(Self::Ready),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ReadyEventType {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ReadyEventType {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`SessionErrorEventType`"]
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
pub enum SessionErrorEventType {
    #[serde(rename = "error")]
    Error,
}
impl ::std::fmt::Display for SessionErrorEventType {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Error => f.write_str("error"),
        }
    }
}
impl ::std::str::FromStr for SessionErrorEventType {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "error" => Ok(Self::Error),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for SessionErrorEventType {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for SessionErrorEventType {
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
