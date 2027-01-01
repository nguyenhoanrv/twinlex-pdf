//! Hides keys in everything this process writes: a provider's error can hold part of the key it refused.

use std::collections::BTreeSet;
use std::sync::{LazyLock, Mutex, PoisonError};

use regex::Regex;
use serde_json::Value;

const MIN_SECRET_LEN: usize = 6;

/// Names of variables that hold a secret. Every field the provider catalog marks as secret has to match (a test checks it).
static SECRET_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?:API_KEY|API_TOKEN|ACCESS_KEY(?:_ID)?|SECRET|TOKEN(?:_BEDROCK)?)$").expect("a valid pattern"));
/// Keys (`sk-...`), a Bearer header, and JWTs (the tokens of a sign-in).
static KEY_LIKE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:sk-[A-Za-z0-9_\-]{8,}|Bearer\s+[A-Za-z0-9._\-]{12,}|eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}(?:\.[A-Za-z0-9_\-]*)?)")
        .expect("a valid pattern")
});
static SECRETS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

pub fn is_secret_name(name: &str) -> bool {
    SECRET_NAME.is_match(name)
}

/// Makes [`redact`] hide `value` from now on. A value too short to be a key is left out, or it would eat ordinary text.
pub fn register_secret(value: &str) {
    let value = value.trim();
    if value.chars().count() >= MIN_SECRET_LEN {
        SECRETS.lock().unwrap_or_else(PoisonError::into_inner).insert(value.to_owned());
    }
}

/// Hides the known secrets only, for legitimate text such as the assistant's answers: an explanation of code containing `sk-...` must
/// not turn into `***`. The JSON-escaped form goes too, because `text` can be a line of JSON.
pub fn redact_secrets(text: &str) -> String {
    let mut secrets: Vec<String> = SECRETS.lock().unwrap_or_else(PoisonError::into_inner).iter().cloned().collect();
    secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len())); // a long value before a value inside it
    let mut text = text.to_owned();
    for secret in secrets {
        let quoted = Value::from(secret.as_str()).to_string();
        for form in [secret.as_str(), &quoted[1..quoted.len() - 1]] {
            if text.contains(form) {
                text = text.replace(form, "***");
            }
        }
    }
    text
}

/// Hides the known secrets and everything that looks like a key.
pub fn redact(text: &str) -> String {
    KEY_LIKE.replace_all(&redact_secrets(text), "***").into_owned()
}

/// A line for the log: stderr, which the app shows to the user. The only way this crate writes there.
pub fn log(message: impl std::fmt::Display) {
    use std::io::Write;
    // Nobody reading the log must not stop the work.
    let _ = writeln!(std::io::stderr(), "{}", redact(&message.to_string()));
}
