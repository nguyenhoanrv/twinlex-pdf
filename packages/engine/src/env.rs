//! The environment this process works with: its own variables, and those of the configuration file on top.
//!
//! Variables that set the engine up:
//!   TWINLEX_MODEL           translation model (default openrouter/deepseek/deepseek-chat)
//!   TWINLEX_REVIEW_MODEL    model of the review pass (default: the translation model)
//!   TWINLEX_GLOSSARY_MODEL  model that extracts the glossary (default: the translation model)
//!   TWINLEX_API_BASE        base URL of a self-chosen OpenAI-compatible server
//!   TWINLEX_QPS             requests per second to the provider (default 8)
//!   TWINLEX_MERGE_BATCHES   how many of BabelDOC's batches may share one call (default 3)
//!   TWINLEX_WORKERS         parallel calls of the glossary and of the contents pages (default 16)
//!   TWINLEX_PROVIDER_SORT   how OpenRouter picks providers, see `llm::check_provider_sort`
//!   TWINLEX_ENGINE          `python` or `rust`: which core translates, see `CHOICE`
//!   TWINLEX_GATEWAY         path of the model gateway's executable, see `gateway::executable`

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::redact::{is_secret_name, register_secret};

/// What the sample file has in place of a key.
const PLACEHOLDER: &str = "DIEN-KEY";
/// Names of the first scripts of this project: accepted as the key of OpenRouter.
const LEGACY_KEY_VARS: [&str; 2] = ["PDF2ZH_OPENAI_COMPATIBLE_API_KEY", "PDF2ZH_TERM_OPENAI_COMPATIBLE_API_KEY"];
const OPENROUTER_KEY_VAR: &str = "OPENROUTER_API_KEY";

static LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$").expect("a valid pattern"));

/// A copy of the environment, so that a key from the file never becomes a variable of this process (and of every program it starts).
#[derive(Clone, Default)]
pub struct Env(BTreeMap<String, OsString>);

impl Env {
    pub fn of_this_process() -> Self {
        let mut env = Self::default();
        for (name, value) in std::env::vars_os() {
            if let Ok(name) = name.into_string() {
                env.set(&name, value);
            }
        }
        env
    }

    /// Windows does not tell `Path` from `PATH`.
    fn key(name: &str) -> String {
        if cfg!(windows) { name.to_uppercase() } else { name.to_owned() }
    }

    pub fn set(&mut self, name: &str, value: impl Into<OsString>) {
        let value = value.into();
        if is_secret_name(name)
            && let Some(secret) = value.to_str().filter(|value| !value.contains(PLACEHOLDER))
        {
            register_secret(secret);
        }
        self.0.insert(Self::key(name), value);
    }

    pub fn remove(&mut self, name: &str) {
        self.0.remove(&Self::key(name));
    }

    pub fn contains(&self, name: &str) -> bool {
        self.0.contains_key(&Self::key(name))
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(&Self::key(name))?.to_str()
    }

    /// The value without the spaces around it; `None` when it is missing, empty or still the placeholder of the sample file.
    pub fn real(&self, name: &str) -> Option<&str> {
        self.get(name).map(str::trim).filter(|value| !value.is_empty() && !value.contains(PLACEHOLDER))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &OsStr)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value.as_os_str()))
    }

    /// The environment without secrets.
    pub fn without_secrets(&self) -> Self {
        Self(self.0.iter().filter(|(name, _)| !is_secret_name(name)).map(|(name, value)| (name.clone(), value.clone())).collect())
    }

    /// Adds the `KEY=value` lines of a file; a variable that is already there, or came earlier in the file, keeps its value.
    pub fn load_file(&mut self, path: &Path) -> io::Result<()> {
        for line in std::fs::read_to_string(path)?.split(['\n', '\r']) {
            let Some(found) = LINE.captures(line) else { continue };
            let (name, value) = (&found[1], &found[2]);
            let quoted = ['"', '\''].iter().find_map(|quote| value.strip_prefix(*quote)?.strip_suffix(*quote));
            if !self.contains(name) {
                self.set(name, quoted.unwrap_or(value));
            }
        }
        Ok(())
    }

    /// Lets an old script's key stand in for a missing key of OpenRouter.
    pub fn adopt_legacy_openrouter_key(&mut self) {
        if self.real(OPENROUTER_KEY_VAR).is_none()
            && let Some(key) = LEGACY_KEY_VARS.iter().find_map(|name| self.real(name)).map(str::to_owned)
        {
            self.set(OPENROUTER_KEY_VAR, key);
        }
    }
}
