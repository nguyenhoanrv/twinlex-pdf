//! Checks whether the env file the user picked has a key for the model that will be used, so Settings can warn before translating.
//!
//! Returns only yes/no and variable names: key values never leave this function and never pass through the interface. The model names
//! (`TWINLEX_MODEL`, `TWINLEX_REVIEW_MODEL`, `TWINLEX_GLOSSARY_MODEL`) are returned so Settings can show them
//! read-only. The file-reading and key-checking rules follow the core (`packages/core/src/twinlex/config.py`: `load_env_file`,
//! `ensure_provider_key`, `Settings.from_env`) so the result matches what happens when the core actually runs. Which variables a provider
//! needs, and which models use a sign-in instead, comes from the core's catalog (`provider_table`).

use crate::backend::Backend;
use crate::accounts::{self, AccountState};
use crate::contracts::model_catalog::{ProviderInfo, ProviderInfoAuth};
use crate::provider_table::{is_provider_var, provider_of};
use crate::translate::normalize_model;
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;

/// The core's default model when the env file does not set `TWINLEX_MODEL` (`config.DEFAULT_MODEL`).
pub const DEFAULT_MODEL: &str = "openrouter/deepseek/deepseek-chat";
/// Placeholder value in `.env.example`: treated as no key filled in (`config.PLACEHOLDER`).
const PLACEHOLDER: &str = "DIEN-KEY";
/// Variable names from the spike scripts, which the core accepts as fallback keys for OpenRouter (the fallback key list in the core's `config.py`).
const FALLBACK_OPENROUTER_VARS: [&str; 2] = ["PDF2ZH_OPENAI_COMPATIBLE_API_KEY", "PDF2ZH_TERM_OPENAI_COMPATIBLE_API_KEY"];
/// An env file is a few dozen lines; a file larger than this is almost certainly the wrong pick.
const MAX_ENV_FILE_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvStatus {
    /// Every model has a key (or the file sets `TWINLEX_API_BASE`; a self-chosen server may need no key).
    Ok,
    /// The user has not picked an env file.
    NoFile,
    /// The picked file is no longer on disk.
    NotFound,
    /// The file exists but cannot be read (permissions, not UTF-8, too large).
    Unreadable,
    /// At least one model is missing its key.
    MissingKey,
    /// Every key is there, but a model uses an account that is not signed in, or whose sign-in has ended.
    SignedOut,
    /// The model in Settings has invalid syntax.
    InvalidModel,
}

/// One model missing its key: the model name and what to set, worded like the core (`A`, or `A, hoặc B + C` when there is a choice). No value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingKey {
    pub model: String,
    pub key_var: String,
}

/// One model whose account has to be signed in to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedOut {
    pub model: String,
    /// Account id (the catalog's provider id).
    pub account: String,
    pub label: String,
    pub expired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvCheck {
    pub status: EnvStatus,
    /// Human-readable explanation when the status is not `ok`.
    pub message: Option<String>,
    /// Model the core will translate with: the model in Settings, else the file's `TWINLEX_MODEL`, then the default.
    pub model: String,
    /// `TWINLEX_MODEL` in the env file, if any.
    pub file_model: Option<String>,
    /// `TWINLEX_REVIEW_MODEL` in the env file, if any (still in effect; Settings shows it read-only).
    pub review_model: Option<String>,
    /// `TWINLEX_GLOSSARY_MODEL` in the env file, if any.
    pub glossary_model: Option<String>,
    /// The file sets `TWINLEX_API_BASE` (a self-chosen OpenAI-compatible server); the URL is not returned.
    pub custom_api_base: bool,
    pub missing: Vec<MissingKey>,
    pub signed_out: Vec<SignedOut>,
    /// Names (never values) of the provider variables that hold a real value: the app uses it to say "key saved" without ever seeing the key.
    pub key_vars_present: Vec<String>,
    /// Models that could not be checked here (a provider the catalog does not list, or no catalog): the core checks them when it translates.
    pub unverified: Vec<String>,
}

/// Reads `KEY=value` like `config.load_env_file`: skips empty lines and `#` lines, accepts `export `, strips one pair of surrounding quotes.
/// A variable that appears several times keeps its first value (the core does not overwrite variables already loaded).
pub(crate) fn parse_env(text: &str) -> HashMap<String, String> {
    let mut vars = HashMap::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let body = trimmed.strip_prefix("export").filter(|rest| rest.starts_with(char::is_whitespace)).map(str::trim_start).unwrap_or(trimmed);
        let Some((key, value)) = body.split_once('=') else {
            continue;
        };
        let key = key.trim_end();
        let valid_key = key.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid_key {
            continue;
        }
        let mut value = value.trim();
        let bytes = value.as_bytes();
        if bytes.len() >= 2 && bytes[0] == bytes[bytes.len() - 1] && (bytes[0] == b'"' || bytes[0] == b'\'') {
            value = &value[1..value.len() - 1];
        }
        vars.entry(key.to_string()).or_insert_with(|| value.to_string());
    }
    vars
}

/// A real value: not empty and no longer the `DIEN-KEY` placeholder (`config.real_value`).
fn has_real_value(vars: &HashMap<String, String>, name: &str) -> bool {
    vars.get(name).is_some_and(|v| !v.trim().is_empty() && !v.contains(PLACEHOLDER))
}

fn non_empty(vars: &HashMap<String, String>, name: &str) -> Option<String> {
    vars.get(name).map(|v| v.trim()).filter(|v| !v.is_empty()).map(str::to_string)
}

/// What `provider` still needs, or `None` when one of its sets of variables is complete (`config.missing_key`).
fn missing_vars(provider: &ProviderInfo, vars: &HashMap<String, String>) -> Option<String> {
    let sets = &provider.required_sets;
    if sets.is_empty() || sets.iter().any(|set| set.iter().all(|name| has_real_value(vars, name))) {
        return None;
    }
    if provider.id == "openrouter" && FALLBACK_OPENROUTER_VARS.iter().any(|v| has_real_value(vars, v)) {
        return None;
    }
    Some(sets.iter().map(|set| set.join(" + ")).collect::<Vec<_>>().join(", hoặc "))
}

/// Checks the contents of an env file for the chosen model (empty means take it from the file, then the default). `providers` is empty when
/// the core gave no catalog. Every model that uses an account is in `signed_out` until `with_accounts` has seen the accounts.
pub fn check_text(text: &str, chosen_model: Option<&str>, providers: &[ProviderInfo]) -> EnvCheck {
    let vars = parse_env(text);
    let file_model = non_empty(&vars, "TWINLEX_MODEL");
    let model = chosen_model.map(str::to_string).or_else(|| file_model.clone()).unwrap_or_else(|| DEFAULT_MODEL.to_string());
    let review_model = non_empty(&vars, "TWINLEX_REVIEW_MODEL");
    let glossary_model = non_empty(&vars, "TWINLEX_GLOSSARY_MODEL");
    let custom_api_base = non_empty(&vars, "TWINLEX_API_BASE").is_some();

    let mut missing: Vec<MissingKey> = Vec::new();
    let mut signed_out: Vec<SignedOut> = Vec::new();
    let mut unverified: Vec<String> = Vec::new();
    // The core checks all three models (translate, review, pass 0) unless a separate API base is set.
    if !custom_api_base {
        let mut seen: Vec<&String> = Vec::new();
        for m in [Some(&model), review_model.as_ref(), glossary_model.as_ref()].into_iter().flatten() {
            if seen.contains(&m) {
                continue;
            }
            seen.push(m);
            match provider_of(providers, m) {
                None => unverified.push(m.clone()),
                Some(p) if p.auth == ProviderInfoAuth::Account => {
                    signed_out.push(SignedOut { model: m.clone(), account: p.id.clone(), label: p.label.clone(), expired: false });
                }
                Some(p) => missing.extend(missing_vars(p, &vars).map(|key_var| MissingKey { model: m.clone(), key_var })),
            }
        }
    }
    let (status, message) = if !missing.is_empty() {
        let parts: Vec<String> = missing.iter().map(|x| format!("{} cho model {}", x.key_var, x.model)).collect();
        (EnvStatus::MissingKey, Some(format!("File cấu hình thiếu key (hoặc còn giá trị giữ chỗ {PLACEHOLDER}): {}.", parts.join("; "))))
    } else if signed_out.is_empty() {
        (EnvStatus::Ok, None)
    } else {
        (EnvStatus::SignedOut, None)
    };
    // Without a catalog the usual ending of a key's name is all there is to go by.
    let is_key = |name: &str| if providers.is_empty() { name.ends_with("_API_KEY") } else { is_provider_var(providers, name) };
    let mut key_vars_present: Vec<String> = vars.keys().filter(|name| is_key(name) && has_real_value(&vars, name)).cloned().collect();
    key_vars_present.sort();
    EnvCheck { status, message, model, file_model, review_model, glossary_model, custom_api_base, missing, signed_out, key_vars_present, unverified }
}

/// Keeps in `signed_out` only the accounts that really are signed out. When the accounts could not be read, their models count as unverified.
fn with_accounts(mut check: EnvCheck, accounts: Result<Vec<AccountState>, String>) -> EnvCheck {
    match accounts {
        Ok(accounts) => check.signed_out.retain_mut(|s| {
            let account = accounts.iter().find(|a| a.id == s.account);
            s.expired = account.is_some_and(|a| a.expired);
            s.expired || !account.is_some_and(|a| a.signed_in)
        }),
        Err(_) => check.unverified.extend(check.signed_out.drain(..).map(|s| s.model)),
    }
    if check.status == EnvStatus::SignedOut && check.signed_out.is_empty() {
        check.status = EnvStatus::Ok;
    }
    check
}

fn empty(status: EnvStatus, message: String, model: Option<&str>) -> EnvCheck {
    EnvCheck {
        status,
        message: Some(message),
        model: model.unwrap_or(DEFAULT_MODEL).to_string(),
        file_model: None,
        review_model: None,
        glossary_model: None,
        custom_api_base: false,
        missing: vec![],
        signed_out: vec![],
        key_vars_present: vec![],
        unverified: vec![],
    }
}

/// Reads the env file at `env_file` for `model` (both come from the interface, so they are checked again here): the model and the file's text,
/// or the finished check when there is nothing to look into.
fn read(env_file: Option<&str>, model: Option<&str>) -> Result<(Option<String>, String), Box<EnvCheck>> {
    let model = normalize_model(model).map_err(|e| Box::new(empty(EnvStatus::InvalidModel, e, None)))?;
    let stop = |status, message: String| Box::new(empty(status, message, model.as_deref()));
    let Some(path) = env_file.map(str::trim).filter(|p| !p.is_empty()) else {
        let why = "Chưa chọn file cấu hình chứa key. Lõi sẽ chạy không có key nào; hãy chọn file (cùng định dạng .env.example).";
        return Err(stop(EnvStatus::NoFile, why.into()));
    };
    let path = Path::new(path);
    if !path.is_file() {
        return Err(stop(EnvStatus::NotFound, format!("File cấu hình {} không còn tồn tại. Hãy chọn lại.", path.display())));
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_ENV_FILE_BYTES) {
        return Err(stop(EnvStatus::Unreadable, format!("File {} quá lớn để là file cấu hình. Hãy chọn đúng file chứa key.", path.display())));
    }
    let text = std::fs::read_to_string(path).map_err(|e| stop(EnvStatus::Unreadable, format!("Không đọc được file cấu hình {}: {e}", path.display())))?;
    Ok((model, text))
}

impl Backend {
    /// `core_path` is only used when the provider table has not been loaded yet. A core that gives no catalog does not fail the check: the
    /// models are then reported as unverified, and the screens that need the core say what is wrong with it.
    pub async fn check_env_file(&self, env_file: Option<String>, model: Option<String>, core_path: Option<String>) -> Result<EnvCheck, String> {
        let file = tokio::task::spawn_blocking(move || read(env_file.as_deref(), model.as_deref())).await.map_err(|e| e.to_string())?;
        let (model, text) = match file {
            Ok(found) => found,
            Err(stopped) => return Ok(*stopped),
        };
        let providers = self.providers.get(core_path).await.unwrap_or_default();
        let check = check_text(&text, model.as_deref(), &providers);
        if check.signed_out.is_empty() {
            return Ok(check);
        }
        Ok(with_accounts(check, accounts::list_accounts().await))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider_table::sample_table;

    const KEY: &str = "sk-or-v1-abcdef0123456789";

    fn check_text(text: &str, model: Option<&str>) -> EnvCheck {
        super::check_text(text, model, &sample_table())
    }

    /// The check of a file, without looking at the accounts.
    fn check(env_file: Option<&str>, model: Option<&str>) -> EnvCheck {
        read(env_file, model).map_or_else(|stopped| *stopped, |(model, text)| check_text(&text, model.as_deref()))
    }

    fn write(name: &str, text: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("twinlex-envcheck-{}-{name}.settings", std::process::id()));
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn key_present_for_chosen_model() {
        let c = check_text(&format!("OPENROUTER_API_KEY={KEY}\n"), Some("openrouter/deepseek/deepseek-chat"));
        assert_eq!(c.status, EnvStatus::Ok);
        assert!(c.missing.is_empty());
        assert_eq!(c.model, "openrouter/deepseek/deepseek-chat");
    }

    #[test]
    fn key_missing_for_chosen_provider() {
        let c = check_text(&format!("OPENROUTER_API_KEY={KEY}\n"), Some("anthropic/claude-sonnet-4-5"));
        assert_eq!(c.status, EnvStatus::MissingKey);
        assert_eq!(c.missing, [MissingKey { model: "anthropic/claude-sonnet-4-5".into(), key_var: "ANTHROPIC_API_KEY".into() }]);
        assert!(c.message.unwrap().contains("ANTHROPIC_API_KEY"));
    }

    #[test]
    fn result_never_contains_the_key_value() {
        let text = format!("OPENROUTER_API_KEY={KEY}\nTWINLEX_REVIEW_MODEL=anthropic/x\n");
        for model in [Some("openrouter/a/b"), Some("anthropic/x"), None] {
            let json = serde_json::to_string(&check_text(&text, model)).unwrap();
            assert!(!json.contains(KEY), "{json}");
        }
    }

    #[test]
    fn commented_key_does_not_count() {
        let c = check_text(&format!("# OPENROUTER_API_KEY={KEY}\n  #OPENAI_API_KEY=x\n"), Some("openrouter/a/b"));
        assert_eq!(c.status, EnvStatus::MissingKey);
    }

    #[test]
    fn placeholder_and_empty_values_do_not_count() {
        for text in ["OPENROUTER_API_KEY=DIEN-KEY\n", "OPENROUTER_API_KEY=\"sk-or-DIEN-KEY\"\n", "OPENROUTER_API_KEY=\n", "OPENROUTER_API_KEY=\"\"\n"] {
            assert_eq!(check_text(text, None).status, EnvStatus::MissingKey, "{text}");
        }
    }

    #[test]
    fn quoted_and_exported_keys_count() {
        assert_eq!(check_text(&format!("export OPENROUTER_API_KEY=\"{KEY}\"\n"), None).status, EnvStatus::Ok);
        assert_eq!(check_text(&format!("OPENROUTER_API_KEY = '{KEY}'\n"), None).status, EnvStatus::Ok);
    }

    #[test]
    fn empty_chosen_model_falls_back_to_file_then_default() {
        let c = check_text("TWINLEX_MODEL=gemini/gemini-2.5-pro\nGEMINI_API_KEY=g-123456\n", None);
        assert_eq!((c.status, c.model.as_str(), c.file_model.as_deref()), (EnvStatus::Ok, "gemini/gemini-2.5-pro", Some("gemini/gemini-2.5-pro")));
        let c = check_text("", None);
        assert_eq!(c.model, DEFAULT_MODEL);
        assert_eq!(c.missing[0].key_var, "OPENROUTER_API_KEY");
    }

    #[test]
    fn review_and_glossary_models_from_file_are_shown_and_checked() {
        let text = format!("OPENROUTER_API_KEY={KEY}\nTWINLEX_REVIEW_MODEL=anthropic/claude-sonnet-4-5\nTWINLEX_GLOSSARY_MODEL=openrouter/cheap\n");
        let c = check_text(&text, Some("openrouter/deepseek/deepseek-chat"));
        assert_eq!(c.review_model.as_deref(), Some("anthropic/claude-sonnet-4-5"));
        assert_eq!(c.glossary_model.as_deref(), Some("openrouter/cheap"));
        assert_eq!(c.status, EnvStatus::MissingKey);
        assert_eq!(c.missing.len(), 1);
        assert_eq!(c.missing[0].key_var, "ANTHROPIC_API_KEY");
    }

    #[test]
    fn unknown_provider_is_unverified_not_missing() {
        let c = check_text("", Some("bedrock/anthropic.claude-v2"));
        assert_eq!(c.status, EnvStatus::Ok);
        assert_eq!(c.unverified, ["bedrock/anthropic.claude-v2"]);
    }

    #[test]
    fn a_provider_with_several_variables_needs_one_complete_set() {
        let model = Some("amazon-bedrock/x");
        let c = check_text("AWS_ACCESS_KEY_ID=AKIA0123\nAWS_REGION=eu-west-1\n", model);
        assert_eq!(c.status, EnvStatus::MissingKey);
        assert_eq!(c.missing[0].key_var, "AWS_BEARER_TOKEN_BEDROCK, hoặc AWS_ACCESS_KEY_ID + AWS_SECRET_ACCESS_KEY");
        assert_eq!(c.key_vars_present, ["AWS_ACCESS_KEY_ID", "AWS_REGION"]);
        assert_eq!(check_text("AWS_ACCESS_KEY_ID=AKIA0123\nAWS_SECRET_ACCESS_KEY=s3cret\n", model).status, EnvStatus::Ok);
        assert_eq!(check_text("AWS_BEARER_TOKEN_BEDROCK=token-1\n", model).status, EnvStatus::Ok);
        assert_eq!(check_text("HF_TOKEN=hf_123456\n", Some("huggingface/x")).status, EnvStatus::Ok, "tên biến không phải *_API_KEY");
    }

    #[test]
    fn an_account_model_needs_the_sign_in_and_no_key() {
        let account = |signed_in, expired| AccountState { id: "claude".into(), label: "Claude".into(), billing: "plan".into(), signed_in, expired };
        let check = || check_text("", Some("claude/claude-x"));
        assert_eq!(with_accounts(check(), Ok(vec![account(true, false)])).status, EnvStatus::Ok);
        let out = with_accounts(check(), Ok(vec![account(false, false)]));
        assert_eq!(out.status, EnvStatus::SignedOut);
        assert_eq!(out.signed_out, [SignedOut { model: "claude/claude-x".into(), account: "claude".into(), label: "Nhà claude".into(), expired: false }]);
        assert!(with_accounts(check(), Ok(vec![account(false, true)])).signed_out[0].expired);
        let unread = with_accounts(check(), Err("không chạy được cổng".into()));
        assert_eq!(unread.status, EnvStatus::Ok);
        assert_eq!(unread.unverified, ["claude/claude-x"]);
    }

    #[test]
    fn without_a_catalog_nothing_is_reported_missing() {
        let c = super::check_text("OPENAI_API_KEY=sk-0123456789\nHOME=/x\n", Some("anthropic/x"), &[]);
        assert_eq!(c.status, EnvStatus::Ok);
        assert_eq!(c.unverified, ["anthropic/x"]);
        assert_eq!(c.key_vars_present, ["OPENAI_API_KEY"]);
    }

    #[test]
    fn custom_api_base_needs_no_key() {
        let c = check_text("TWINLEX_API_BASE=http://127.0.0.1:11434/v1\n", Some("openai/llama3"));
        assert_eq!(c.status, EnvStatus::Ok);
        assert!(c.custom_api_base);
        assert!(!serde_json::to_string(&c).unwrap().contains("11434"), "không trả URL");
    }

    #[test]
    fn fallback_openrouter_key_is_accepted() {
        assert_eq!(check_text("PDF2ZH_OPENAI_COMPATIBLE_API_KEY=abc123456\n", Some("openrouter/a/b")).status, EnvStatus::Ok);
    }

    #[test]
    fn file_states() {
        assert_eq!(check(None, None).status, EnvStatus::NoFile);
        assert_eq!(check(Some("  "), None).status, EnvStatus::NoFile);
        assert_eq!(check(Some("/khong/co/file.settings"), None).status, EnvStatus::NotFound);
        assert_eq!(check(Some(std::env::temp_dir().to_str().unwrap()), None).status, EnvStatus::NotFound, "thư mục không phải file");
        let ok = write("ok", &format!("OPENROUTER_API_KEY={KEY}\n"));
        assert_eq!(check(ok.to_str(), Some(" openrouter/x/y ")).status, EnvStatus::Ok);
        assert_eq!(check(ok.to_str(), Some("openrouter/x y")).status, EnvStatus::InvalidModel);
        assert_eq!(check(ok.to_str(), Some("--api-base")).status, EnvStatus::InvalidModel);
        let bad = write("bad", "");
        std::fs::write(&bad, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(check(bad.to_str(), None).status, EnvStatus::Unreadable);
        let _ = std::fs::remove_file(ok);
        let _ = std::fs::remove_file(bad);
    }
}
