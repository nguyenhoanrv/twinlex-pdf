// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "`OverrideItem`"]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OverrideItem {
    #[doc = "Key of the source text the proxy receives (`memory.source_key`), from the paragraph's `source_key`; non-empty."]
    pub source_key: ::std::string::String,
    #[doc = "Source text, only for people reading the file."]
    pub src_text: ::std::string::String,
    #[doc = "Raw translation (keeps the `{vN}` placeholders and `<style>` tags), checked by `review.override_problem`."]
    pub translation: ::std::string::String,
}
#[doc = "`<out>/overrides.json`: the user's translation of single paragraphs, applied by the core on every run. Written by the app (Rust `save_overrides`, keys sorted, compact JSON plus a newline); read by Rust (strict), the interface (`sanitizeOverrides`, item by item) and the core (`edits.load_overrides`, item by item: a malformed item is reported in `override_rejected`)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OverridesFile {
    #[doc = "Paragraph id (from `paragraphs.json`, non-empty) to its override."]
    pub items: ::std::collections::BTreeMap<::std::string::String, OverrideItem>,
    #[doc = "Format version, always 1."]
    pub version: u32,
}
