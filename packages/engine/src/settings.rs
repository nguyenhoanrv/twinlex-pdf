//! Which model does what, and how fast, from the environment.
//!
//! A model is written `<prefix>/<name>`, for example `openrouter/deepseek/deepseek-chat`, `anthropic/claude-sonnet-4-5`, or
//! `openai/<name>` together with TWINLEX_API_BASE for a self-chosen OpenAI-compatible server (Ollama, LM Studio...). The prefix alone
//! decides who pays: a provider's prefix uses the key in that provider's variable, an account's prefix (`claude/`, `chatgpt/`...) uses the
//! sign-in the gateway keeps. `twinlex catalog` lists them all.

use crate::env::Env;
use crate::redact::log;

pub const DEFAULT_MODEL: &str = "openrouter/deepseek/deepseek-chat";

/// Models their provider has switched off, and the successor it names, called with the same key. DeepSeek discontinued `deepseek-chat` on
/// 2026-07-24 and sends V4 Flash on to the model behind `deepseek-flash`: https://api-docs.deepseek.com/updates. OpenRouter's own
/// `openrouter/deepseek/deepseek-chat` is another service and stays as it is.
const SUCCESSORS: [(&str, &str); 1] = [("deepseek/deepseek-chat", "deepseek/deepseek-flash")];

fn successor(model: &str) -> Option<&'static str> {
    SUCCESSORS.iter().find(|(old, _)| *old == model).map(|(_, successor)| *successor)
}

fn log_successor(old: &str, successor: &str) {
    log(format!("model {old} đã bị nhà cung cấp ngừng, dùng bản thay thế {successor}"));
}

/// The model to call for `model`, so that a saved setting keeps working after the provider switched its model off. A self-chosen server gives
/// its own meaning to a name.
pub fn current_model(model: &str, api_base: Option<&str>) -> String {
    let Some(successor) = successor(model).filter(|_| api_base.is_none()) else { return model.to_owned() };
    log_successor(model, successor);
    successor.to_owned()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub model: String,
    pub review_model: String,
    pub glossary_model: String,
    pub api_base: Option<String>,
    pub qps: f64,
    pub workers: usize,
    pub merge_batches: usize,
}

#[derive(Debug, thiserror::Error)]
#[error("{name}={value:?} không hợp lệ: cần một số")]
pub struct NotANumber {
    name: &'static str,
    value: String,
}

fn number<T: std::str::FromStr>(env: &Env, name: &'static str, default: T) -> Result<T, NotANumber> {
    let Some(value) = env.get(name) else { return Ok(default) };
    value.trim().parse().map_err(|_| NotANumber { name, value: value.to_owned() })
}

/// Requests per second to the provider.
pub fn qps(env: &Env) -> Result<f64, NotANumber> {
    number(env, "TWINLEX_QPS", 8.0)
}

impl Settings {
    /// `model` is the one chosen on the command line.
    pub fn from_variables(env: &mut Env, model: Option<&str>) -> Result<Self, NotANumber> {
        let chosen = |name| env.get(name).filter(|value| !value.is_empty()).map(str::to_owned);
        let model = model.or(env.get("TWINLEX_MODEL")).unwrap_or(DEFAULT_MODEL).to_owned();
        let mut settings = Self {
            review_model: chosen("TWINLEX_REVIEW_MODEL").unwrap_or_else(|| model.clone()),
            glossary_model: chosen("TWINLEX_GLOSSARY_MODEL").unwrap_or_else(|| model.clone()),
            model,
            api_base: chosen("TWINLEX_API_BASE"),
            qps: qps(env)?,
            workers: number(env, "TWINLEX_WORKERS", 16)?,
            merge_batches: number(env, "TWINLEX_MERGE_BATCHES", 3)?,
        };
        // A self-chosen server gives its own meaning to a name, and needs no key of a provider.
        if settings.api_base.is_none() {
            for (old, successor) in SUCCESSORS {
                let models = [&mut settings.model, &mut settings.review_model, &mut settings.glossary_model];
                let gone: Vec<_> = models.into_iter().filter(|model| *model == old).collect();
                if !gone.is_empty() {
                    log_successor(old, successor);
                }
                gone.into_iter().for_each(|model| *model = successor.to_owned());
            }
            if settings.models().iter().any(|model| model.starts_with("openrouter/")) {
                env.adopt_legacy_openrouter_key();
            }
        }
        Ok(settings)
    }

    /// The models in use, each once.
    pub fn models(&self) -> Vec<&str> {
        let mut models = vec![self.model.as_str()];
        for model in [&self.review_model, &self.glossary_model] {
            if !models.contains(&model.as_str()) {
                models.push(model);
            }
        }
        models
    }
}

/// The prefix of a model's name, which names its provider or account.
pub fn provider_of(model: &str) -> &str {
    model.split_once('/').map_or("openai", |(prefix, _)| prefix)
}
