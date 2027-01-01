// generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.
#![allow(clippy::redundant_closure_call)]
#![allow(clippy::needless_lifetimes)]
#![allow(clippy::match_single_binding)]
#![allow(clippy::clone_on_copy)]

#[doc = "`<out>/glossary-user.applied.json`: snapshot of `glossary-user.csv` at the last successful run (`edits.save_applied`, indent 1), so that the next rebuild knows which terms changed. Read by the core (`edits.load_applied`: items without both keys dropped) and by Rust (`load_rebuild_baseline`, read only, same rule)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
#[serde(transparent)]
pub struct AppliedGlossaryFile(
    pub ::std::collections::BTreeMap<::std::string::String, AppliedTerm>,
);
impl ::std::ops::Deref for AppliedGlossaryFile {
    type Target = ::std::collections::BTreeMap<::std::string::String, AppliedTerm>;
    fn deref(&self) -> &::std::collections::BTreeMap<::std::string::String, AppliedTerm> {
        &self.0
    }
}
impl ::std::convert::From<AppliedGlossaryFile>
    for ::std::collections::BTreeMap<::std::string::String, AppliedTerm>
{
    fn from(value: AppliedGlossaryFile) -> Self {
        value.0
    }
}
impl ::std::convert::From<::std::collections::BTreeMap<::std::string::String, AppliedTerm>>
    for AppliedGlossaryFile
{
    fn from(value: ::std::collections::BTreeMap<::std::string::String, AppliedTerm>) -> Self {
        Self(value)
    }
}
#[doc = "Keyed by the normalized source term (`glossary.norm`)."]
#[derive(:: serde :: Deserialize, :: serde :: Serialize, Clone, Debug, PartialEq)]
pub struct AppliedTerm {
    pub source: ::std::string::String,
    pub target: ::std::string::String,
}
