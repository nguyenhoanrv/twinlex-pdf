// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "The one stdout line of `twinlex catalog`, which is the answer of `twinlex-gateway catalog` unchanged: the provider table, plus the models of one provider when `--provider` is given (from the gateway's bundled list, or from the provider itself with `--live`). Rust forwards it unchanged to the interface."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ModelCatalog {
    #[doc = "Models of `provider`; null when no `--provider` was given."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub models: ::std::option::Option<::std::vec::Vec<ModelInfo>>,
    #[doc = "The provider the models belong to; null when no `--provider` was given."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub provider: ::std::option::Option<::std::string::String>,
    #[doc = "Every provider and account the app offers, in display order."]
    pub providers: ::std::vec::Vec<ProviderInfo>,
    #[doc = "`registry`: the gateway's bundled list (suggestions, fixed by its version); `live`: what the provider reports now. Null when no `--provider` was given."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub source: ::std::option::Option<ModelCatalogSource>,
}
#[doc = "`registry`: the gateway's bundled list (suggestions, fixed by its version); `live`: what the provider reports now. Null when no `--provider` was given."]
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
pub enum ModelCatalogSource {
    #[serde(rename = "registry")]
    Registry,
    #[serde(rename = "live")]
    Live,
}
impl ::std::fmt::Display for ModelCatalogSource {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Registry => f.write_str("registry"),
            Self::Live => f.write_str("live"),
        }
    }
}
impl ::std::str::FromStr for ModelCatalogSource {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "registry" => Ok(Self::Registry),
            "live" => Ok(Self::Live),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ModelCatalogSource {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ModelCatalogSource {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`ModelInfo`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ModelInfo {
    #[doc = "True when the model can translate text, false when its name says it cannot (speech, image, embedding, guard...), null when unknown (live lists keep such models, the UI labels them)."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub chat: ::std::option::Option<bool>,
    #[doc = "Model name to use, `<prefix>/<name>`."]
    pub id: ::std::string::String,
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub max_input_tokens: ::std::option::Option<u64>,
    #[doc = "Name to show."]
    pub name: ::std::string::String,
    #[doc = "USD per million input tokens; null when unknown, and for plans."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub price_in: ::std::option::Option<f64>,
    #[doc = "USD per million output tokens; null when unknown, and for plans."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub price_out: ::std::option::Option<f64>,
}
#[doc = "`ProviderField`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProviderField {
    pub label: ::std::string::String,
    #[doc = "Environment variable that carries the value (`TWINLEX_CUSTOM_API_KEY` for `other`, never `OPENAI_API_KEY`)."]
    pub name: ::std::string::String,
    #[doc = "True for a key: never shown, logged or written to `settings.json`."]
    pub secret: bool,
}
#[doc = "`ProviderInfo`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProviderInfo {
    #[doc = "`api_key`: the variables in `fields`; `account`: a sign-in (`twinlex-gateway login <id>`), no variables; `none`: no key needed, though one can be given in `fields`."]
    pub auth: ProviderInfoAuth,
    #[doc = "`plan`: calls use up a subscription and have no price of their own."]
    pub billing: ProviderInfoBilling,
    #[doc = "Model suggested first; null when the user must choose one."]
    #[serde(deserialize_with = "::std::option::Option::deserialize")]
    pub default_model: ::std::option::Option<::std::string::String>,
    #[doc = "What the user fills in, in display order."]
    pub fields: ::std::vec::Vec<ProviderField>,
    #[doc = "Stable id used by `--provider` and the app's settings (`other` is the self-chosen endpoint)."]
    pub id: ::std::string::String,
    pub label: ::std::string::String,
    #[doc = "Whether `--live` works for this provider."]
    pub live: bool,
    pub needs_base_url: bool,
    #[doc = "Model prefix: models of this provider are written `<prefix>/<name>`. The prefix alone decides who pays (`anthropic`: the API key, `claude`: the signed-in account)."]
    pub prefix: ::std::string::String,
    #[doc = "Sets of variables: the provider is configured when every variable of any one set has a value. Empty when nothing is required."]
    pub required_sets: ::std::vec::Vec<::std::vec::Vec<::std::string::String>>,
}
#[doc = "`api_key`: the variables in `fields`; `account`: a sign-in (`twinlex-gateway login <id>`), no variables; `none`: no key needed, though one can be given in `fields`."]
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
pub enum ProviderInfoAuth {
    #[serde(rename = "api_key")]
    ApiKey,
    #[serde(rename = "account")]
    Account,
    #[serde(rename = "none")]
    None,
}
impl ::std::fmt::Display for ProviderInfoAuth {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::ApiKey => f.write_str("api_key"),
            Self::Account => f.write_str("account"),
            Self::None => f.write_str("none"),
        }
    }
}
impl ::std::str::FromStr for ProviderInfoAuth {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "api_key" => Ok(Self::ApiKey),
            "account" => Ok(Self::Account),
            "none" => Ok(Self::None),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ProviderInfoAuth {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ProviderInfoAuth {
    type Error = self::error::ConversionError;
    fn try_from(
        value: ::std::string::String,
    ) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
#[doc = "`plan`: calls use up a subscription and have no price of their own."]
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
pub enum ProviderInfoBilling {
    #[serde(rename = "api")]
    Api,
    #[serde(rename = "plan")]
    Plan,
}
impl ::std::fmt::Display for ProviderInfoBilling {
    fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
        match *self {
            Self::Api => f.write_str("api"),
            Self::Plan => f.write_str("plan"),
        }
    }
}
impl ::std::str::FromStr for ProviderInfoBilling {
    type Err = self::error::ConversionError;
    fn from_str(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        match value {
            "api" => Ok(Self::Api),
            "plan" => Ok(Self::Plan),
            _ => Err("invalid value".into()),
        }
    }
}
impl ::std::convert::TryFrom<&str> for ProviderInfoBilling {
    type Error = self::error::ConversionError;
    fn try_from(value: &str) -> ::std::result::Result<Self, self::error::ConversionError> {
        value.parse()
    }
}
impl ::std::convert::TryFrom<::std::string::String> for ProviderInfoBilling {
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
