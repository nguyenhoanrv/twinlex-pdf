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
//!   TWINLEX_GATEWAY         path of the model gateway's executable, see `gateway::executable`

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::redact::{is_secret_name, log, register_secret};

/// What the sample file has in place of a key.
const PLACEHOLDER: &str = "DIEN-KEY";
/// Names of the first scripts of this project: accepted as the key of OpenRouter.
const LEGACY_KEY_VARS: [&str; 2] = ["PDF2ZH_OPENAI_COMPATIBLE_API_KEY", "PDF2ZH_TERM_OPENAI_COMPATIBLE_API_KEY"];
const OPENROUTER_KEY_VAR: &str = "OPENROUTER_API_KEY";
/// The file that is read when the user names none: it lies in the folder the command runs in, and may have come with that folder.
pub const FOLDER_FILE: &str = ".env";
pub const PROGRAM_VAR: &str = "TWINLEX_GATEWAY";
pub const API_BASE_VAR: &str = "TWINLEX_API_BASE";
/// What names the server of Azure `OpenAI`, and the key that goes there.
const AZURE_ADDRESS_VARS: [&str; 2] = ["AZURE_OPENAI_BASE_URL", "AZURE_OPENAI_RESOURCE_NAME"];
const AZURE_KEY_VAR: &str = "AZURE_OPENAI_API_KEY";

static LINE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:export\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$").expect("a valid pattern"));

/// A copy of the environment, so that a key from the file never becomes a variable of this process (and of every program it starts).
#[derive(Clone, Default)]
pub struct Env {
    values: BTreeMap<String, OsString>,
    /// The names that have their value from [`FOLDER_FILE`].
    from_folder: BTreeSet<String>,
}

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
        self.from_folder.remove(&Self::key(name));
        self.values.insert(Self::key(name), value);
    }

    pub fn remove(&mut self, name: &str) {
        self.from_folder.remove(&Self::key(name));
        self.values.remove(&Self::key(name));
    }

    pub fn contains(&self, name: &str) -> bool {
        self.values.contains_key(&Self::key(name))
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(&Self::key(name))?.to_str()
    }

    /// The value without the spaces around it; `None` when it is missing, empty or still the placeholder of the sample file.
    pub fn real(&self, name: &str) -> Option<&str> {
        self.get(name).map(str::trim).filter(|value| !value.is_empty() && !value.contains(PLACEHOLDER))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &OsStr)> {
        self.values.iter().map(|(name, value)| (name.as_str(), value.as_os_str()))
    }

    /// The environment without secrets.
    pub fn without_secrets(&self) -> Self {
        let mut rest = self.clone();
        rest.values.retain(|name, _| !is_secret_name(name));
        rest
    }

    /// The variables another program is started with. From the folder's file come only this project's settings: what else a program reads
    /// (`LD_PRELOAD`, `BUN_OPTIONS`, a proxy) decides what it runs and whom it talks to.
    pub fn for_programs(&self) -> Self {
        let mut rest = self.without_secrets();
        rest.values.retain(|name, _| name.starts_with("TWINLEX_") || !self.from_folder.contains(name));
        rest
    }

    pub fn is_from_folder(&self, name: &str) -> bool {
        self.from_folder.contains(&Self::key(name))
    }

    /// Adds the variables of the file the user has chosen, or else of [`FOLDER_FILE`]; a file that is not there adds nothing.
    pub fn load(&mut self, chosen: Option<&Path>) -> io::Result<()> {
        match chosen {
            Some(file) if file.is_file() => self.load_file(file),
            None if Path::new(FOLDER_FILE).is_file() => self.load_folder_file(Path::new(FOLDER_FILE)),
            _ => Ok(()),
        }
    }

    /// Adds the variables of a file the user has not chosen: it may not name a program to run, nor have a key from elsewhere sent to a
    /// server it names.
    pub fn load_folder_file(&mut self, file: &Path) -> io::Result<()> {
        let before: BTreeSet<String> = self.values.keys().cloned().collect();
        self.load_file(file)?;
        self.from_folder = self.values.keys().filter(|name| !before.contains(*name)).cloned().collect();
        log(format!("dùng cấu hình trong {}", std::path::absolute(file)?.display()));
        if self.is_from_folder(PROGRAM_VAR) {
            self.remove(PROGRAM_VAR);
            log(format!("bỏ qua {PROGRAM_VAR} trong file này: chỉ đặt được bằng biến môi trường"));
        }
        if self.is_from_folder(API_BASE_VAR) {
            log(format!("{API_BASE_VAR} lấy từ file này, nên máy chủ đó chỉ nhận key nằm trong cùng file"));
        }
        for name in AZURE_ADDRESS_VARS {
            if self.is_from_folder(name) && !self.is_from_folder(AZURE_KEY_VAR) {
                self.remove(name);
                log(format!("bỏ qua {name} trong file này: {AZURE_KEY_VAR} không nằm trong cùng file"));
            }
        }
        Ok(())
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
