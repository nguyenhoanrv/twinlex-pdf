//! The app's settings (`settings.json` in the app's data directory) and what they still lack before a translation can start.
//!
//! The file is a flat JSON object, the shape Tauri's store plugin writes: both apps read and write the same file, so a key this app does
//! not know is kept as it is.

use crate::contracts::model_catalog::{ProviderInfo, ProviderInfoAuth};
use crate::env_check::{EnvCheck, EnvStatus};
use crate::sidecar_files::{MAX_FILE_BYTES, read_limited, strip_bom, write_atomic};
use crate::translate::normalize_model;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub const SETTINGS_FILE: &str = "settings.json";
const FILE_MODE: u32 = 0o644;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeSetting {
    #[default]
    System,
    Light,
    Dark,
}

/// The order of the shelf in the library.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibrarySort {
    /// The last opened first.
    #[default]
    Read,
    Added,
    Name,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// The managed model file once the model is configured in the app; an older user's own env file may still be here and is ignored.
    pub env_file: Option<String>,
    /// Model for both translation and review.
    pub model: String,
    pub core_path: Option<String>,
    pub pages: String,
    pub no_review: bool,
    /// Notification of the operating system when a job ends while the app is not in front.
    pub notify: bool,
    pub ignore_cache: bool,
    pub theme: ThemeSetting,
    /// Provider id from the core's catalog.
    pub provider: Option<String>,
    /// Base URL of the self-chosen OpenAI-compatible endpoint; the managed file holds the copy the core reads.
    pub api_base: Option<String>,
    /// Hints that show only once and have been shown.
    pub hints_seen: Vec<String>,
    pub library_sort: LibrarySort,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            env_file: None,
            model: String::new(),
            core_path: None,
            pages: String::new(),
            no_review: true,
            notify: true,
            ignore_cache: false,
            theme: ThemeSetting::System,
            provider: None,
            api_base: None,
            hints_seen: Vec::new(),
            library_sort: LibrarySort::default(),
        }
    }
}

impl Settings {
    /// Takes the known keys that have the right type (the file may be edited by hand); the rest keep their default.
    fn from_raw(raw: &Map<String, Value>) -> Settings {
        fn take<T: DeserializeOwned>(raw: &Map<String, Value>, key: &str, into: &mut T) {
            if let Some(value) = raw.get(key).filter(|v| !v.is_null())
                && let Ok(value) = T::deserialize(value)
            {
                *into = value;
            }
        }
        let mut s = Settings::default();
        take(raw, "envFile", &mut s.env_file);
        take(raw, "model", &mut s.model);
        take(raw, "corePath", &mut s.core_path);
        take(raw, "pages", &mut s.pages);
        take(raw, "noReview", &mut s.no_review);
        take(raw, "notify", &mut s.notify);
        take(raw, "ignoreCache", &mut s.ignore_cache);
        take(raw, "theme", &mut s.theme);
        take(raw, "provider", &mut s.provider);
        take(raw, "apiBase", &mut s.api_base);
        take(raw, "hintsSeen", &mut s.hints_seen);
        take(raw, "librarySort", &mut s.library_sort);
        // Models of the self-chosen server were saved as `openai/<name>` before the catalog gave that server its own prefix.
        if s.provider.as_deref() == Some("other")
            && let Some(name) = s.model.strip_prefix("openai/")
        {
            s.model = format!("other/{name}");
        }
        s
    }
}

/// `settings.json` with everything that is in it.
#[derive(Debug)]
pub struct SettingsFile {
    dir: PathBuf,
    raw: Map<String, Value>,
    current: Settings,
}

impl SettingsFile {
    /// Reads the file in `dir`. A missing or broken file gives the defaults; a broken one is kept aside by the first save.
    pub fn load(dir: &Path) -> SettingsFile {
        let raw = match read_limited(&dir.join(SETTINGS_FILE), MAX_FILE_BYTES) {
            Ok(bytes) => bytes.and_then(|b| parse(&b)).unwrap_or_default(),
            Err(why) => {
                eprintln!("cảnh báo: không đọc được cài đặt: {why}");
                Map::new()
            }
        };
        SettingsFile { dir: dir.to_path_buf(), current: Settings::from_raw(&raw), raw }
    }

    pub fn get(&self) -> &Settings {
        &self.current
    }

    /// Applies `change` and writes the file. The change holds in this session even when the file cannot be written.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut next = self.current.clone();
        change(&mut next);
        if next == self.current {
            return Ok(());
        }
        self.current = next;
        if let Ok(Value::Object(known)) = serde_json::to_value(&self.current) {
            self.raw.extend(known);
        }
        let text = serde_json::to_vec_pretty(&self.raw).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("Không tạo được thư mục {}: {e}", self.dir.display()))?;
        write_atomic(&self.dir, SETTINGS_FILE, &text, FILE_MODE, |old| parse(old).is_none())
    }
}

fn parse(bytes: &[u8]) -> Option<Map<String, Value>> {
    serde_json::from_slice(strip_bom(bytes)).ok()
}

// ---------- What is missing before translating ----------

/// Model sent to the core: whitespace trimmed, or `None` when left empty.
pub fn model_arg(model: &str) -> Option<&str> {
    Some(model.trim()).filter(|m| !m.is_empty())
}

/// A path compared as the operating system would: `\` and `/` alike, no repeated or trailing separator, Windows drive paths case-insensitive.
fn normalize_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.trim().chars().map(|c| if c == '\\' { '/' } else { c }) {
        if c != '/' || !out.ends_with('/') {
            out.push(c);
        }
    }
    if out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    let drive = out.as_bytes();
    let is_drive = drive.len() >= 2 && drive[0].is_ascii_alphabetic() && drive[1] == b':' && drive.get(2).is_none_or(|c| *c == b'/');
    if is_drive { out.to_lowercase() } else { out }
}

/// The saved env file is the managed file (the model is configured in the app).
pub fn is_app_mode(env_file: Option<&str>, managed: &str) -> bool {
    env_file.is_some_and(|f| !f.is_empty() && normalize_path(f) == normalize_path(managed))
}

/// The env file handed to the core: the managed file, or `None`. A path from before the app kept keys itself (a user's own file) is never
/// passed on, read or migrated.
pub fn managed_env_file<'a>(env_file: Option<&'a str>, managed: &str) -> Option<&'a str> {
    env_file.filter(|_| is_app_mode(env_file, managed))
}

/// The settings still name a user's own env file chosen in an older version of the app.
pub fn is_legacy_env_file(env_file: Option<&str>, managed: &str) -> bool {
    env_file.is_some_and(|f| !f.is_empty()) && !is_app_mode(env_file, managed)
}

pub const LEGACY_ENV_NOTICE: &str =
    "Ứng dụng giờ tự giữ key và không dùng file .env bạn chọn trước đây nữa (file đó không bị đọc hay thay đổi). Hãy nhập key một lần.";

/// What the provider still needs, in the words of its input boxes, or `None` when one of its sets of variables is among `present`
/// (`config.missing_key` in the core).
pub fn missing_vars(provider: &ProviderInfo, present: &[String]) -> Option<String> {
    let sets = &provider.required_sets;
    if sets.is_empty() || sets.iter().any(|set| set.iter().all(|name| present.contains(name))) {
        return None;
    }
    let label = |name: &String| provider.fields.iter().find(|f| f.name == *name).map_or(name.as_str(), |f| f.label.as_str()).to_string();
    Some(sets.iter().map(|set| set.iter().map(label).collect::<Vec<_>>().join(" và ")).collect::<Vec<_>>().join("; hoặc "))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// Blocks translating.
    Error(String),
    Warning(String),
}

/// What Settings says about the AI configuration. `managed` is the managed model file, the only env file the app uses; `providers` is the
/// core's table when it has been loaded; `check` is `None` until the check of the file is back.
pub fn notices(settings: &Settings, check: Option<&EnvCheck>, managed: &str, providers: Option<&[ProviderInfo]>) -> Vec<Notice> {
    let error = |text: String| vec![Notice::Error(text)];
    if !is_app_mode(settings.env_file.as_deref(), managed) {
        return error(match settings.env_file.as_deref() {
            Some(file) if !file.is_empty() => LEGACY_ENV_NOTICE.into(),
            _ => "Chưa chọn AI để dịch: hãy chọn nhà cung cấp và model, rồi đăng nhập hoặc nhập API key.".into(),
        });
    }
    if let Err(why) = normalize_model(Some(&settings.model)) {
        return error(why);
    }
    let Some(id) = settings.provider.as_deref() else {
        return error("Chưa chọn nhà cung cấp AI.".into());
    };
    if model_arg(&settings.model).is_none() {
        return error("Chưa chọn model dịch.".into());
    }
    let provider = providers.and_then(|list| list.iter().find(|p| p.id == id));
    if let Some(p) = provider.filter(|p| p.needs_base_url)
        && settings.api_base.as_deref().is_none_or(|base| base.trim().is_empty())
    {
        return error(format!("Chưa nhập địa chỉ máy chủ cho {}.", p.label));
    }
    let Some(check) = check else { return Vec::new() };
    match check.status {
        EnvStatus::NoFile | EnvStatus::NotFound => {
            let account = provider.is_some_and(|p| p.auth == ProviderInfoAuth::Account);
            return error(if account {
                "Cài đặt AI chưa được lưu. Bấm Lưu để lưu lại.".into()
            } else {
                "Cài đặt AI chưa được lưu hoặc đã bị xóa. Nhập lại API key rồi bấm Lưu.".into()
            });
        }
        EnvStatus::Unreadable | EnvStatus::InvalidModel => {
            return error(check.message.clone().unwrap_or_else(|| "Cài đặt AI chưa dùng được.".into()));
        }
        EnvStatus::Ok | EnvStatus::MissingKey | EnvStatus::SignedOut => {}
    }
    if let Some(p) = provider
        && let Some(needed) = missing_vars(p, &check.key_vars_present)
    {
        return error(if p.fields.len() == 1 {
            format!("Chưa nhập API key cho {}.", p.label)
        } else {
            format!("Chưa nhập đủ thông tin cho {}: cần {needed}.", p.label)
        });
    }
    match check.status {
        EnvStatus::MissingKey => {
            let mut models: Vec<&str> = Vec::new();
            for m in &check.missing {
                if !models.contains(&m.model.as_str()) {
                    models.push(&m.model);
                }
            }
            error(format!("Chưa nhập API key cho model {}.", models.join(", ")))
        }
        EnvStatus::SignedOut => check
            .signed_out
            .iter()
            .map(|account| {
                Notice::Error(if account.expired {
                    format!("Phiên đăng nhập {} đã hết hạn, hãy đăng nhập lại.", account.label)
                } else {
                    format!("Chưa đăng nhập {}.", account.label)
                })
            })
            .collect(),
        _ => check
            .unverified
            .iter()
            .map(|model| Notice::Warning(format!("Chưa kiểm tra được API key hay tài khoản cho model {model}. Ứng dụng sẽ kiểm tra khi dịch.")))
            .collect(),
    }
}

/// Why a translation cannot start, or `None` when it can.
pub fn translate_blocker(settings: &Settings, check: Option<&EnvCheck>, managed: &str, providers: Option<&[ProviderInfo]>) -> Option<String> {
    notices(settings, check, managed, providers).into_iter().find_map(|notice| match notice {
        Notice::Error(text) => Some(text),
        Notice::Warning(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env_check::{MissingKey, SignedOut};
    use crate::provider_table::test_provider;
    use serde_json::json;

    const MANAGED: &str = "/Users/a/Library/Application Support/vn.twinlex/secrets/model.env";

    fn raw(value: Value) -> Settings {
        Settings::from_raw(value.as_object().unwrap())
    }

    fn check(status: EnvStatus) -> EnvCheck {
        EnvCheck {
            status,
            message: None,
            model: "anthropic/x".into(),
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

    fn providers() -> Vec<ProviderInfo> {
        let mut other = test_provider("other", "none", &["TWINLEX_CUSTOM_KEY"], &[], &[]);
        other.needs_base_url = true;
        other.label = "Khác".into();
        let mut anthropic = test_provider("anthropic", "api_key", &["ANTHROPIC_API_KEY"], &[], &[&["ANTHROPIC_API_KEY"]]);
        anthropic.label = "Anthropic".into();
        vec![anthropic, other, test_provider("claude", "account", &[], &[], &[])]
    }

    fn configured() -> Settings {
        Settings { env_file: Some(MANAGED.into()), model: "anthropic/claude-haiku-4-5".into(), provider: Some("anthropic".into()), ..Settings::default() }
    }

    fn with_key() -> EnvCheck {
        EnvCheck { key_vars_present: vec!["ANTHROPIC_API_KEY".into()], ..check(EnvStatus::Ok) }
    }

    fn blocker(settings: &Settings, check: Option<&EnvCheck>) -> Option<String> {
        translate_blocker(settings, check, MANAGED, Some(&providers()))
    }

    #[test]
    fn keeps_known_keys_of_the_right_type_and_defaults_for_the_rest() {
        let s = raw(json!({"envFile": "/e", "model": "openai/x", "noReview": false, "pages": "1-2", "corePath": null, "ignoreCache": "yes", "other": 1}));
        assert_eq!(s, Settings { env_file: Some("/e".into()), model: "openai/x".into(), no_review: false, pages: "1-2".into(), ..Settings::default() });
        assert_eq!(raw(json!({"model": 42, "envFile": false, "provider": 3, "apiBase": true})), Settings::default());
        assert_eq!(raw(json!({"theme": "dark"})).theme, ThemeSetting::Dark);
        for theme in [json!("blue"), json!("Dark"), json!(1), json!("")] {
            assert_eq!(raw(json!({ "theme": theme })).theme, ThemeSetting::System);
        }
    }

    #[test]
    fn models_of_the_self_chosen_server_move_to_its_own_prefix() {
        assert_eq!(raw(json!({"provider": "other", "model": "openai/openai/gpt-oss-20b"})).model, "other/openai/gpt-oss-20b");
        assert_eq!(raw(json!({"provider": "other", "model": "other/openai/x"})).model, "other/openai/x");
        assert_eq!(raw(json!({"provider": "openai", "model": "openai/gpt-x"})).model, "openai/gpt-x");
    }

    #[test]
    fn a_save_keeps_unknown_keys_and_a_broken_file_aside() {
        let dir = std::env::temp_dir().join(format!("twinlex-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut file = SettingsFile::load(&dir);
        assert_eq!(file.get(), &Settings::default());
        file.update(|s| s.notify = false).unwrap();
        let path = dir.join(SETTINGS_FILE);
        let mut saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((&saved["notify"], &saved["theme"], &saved["envFile"]), (&json!(false), &json!("system"), &Value::Null));
        saved["future"] = json!([1]);
        std::fs::write(&path, saved.to_string()).unwrap();
        let mut file = SettingsFile::load(&dir);
        file.update(|s| s.theme = ThemeSetting::Dark).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((&saved["future"], &saved["theme"], &saved["notify"]), (&json!([1]), &json!("dark"), &json!(false)));

        std::fs::write(&path, "{hỏng").unwrap();
        let mut file = SettingsFile::load(&dir);
        assert_eq!(file.get(), &Settings::default());
        file.update(|s| s.notify = false).unwrap();
        let kept = std::fs::read_dir(&dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().ends_with(".bak")).expect("giữ lại file hỏng");
        assert_eq!(std::fs::read_to_string(kept.path()).unwrap(), "{hỏng");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_env_file_is_compared_as_a_path() {
        assert!(is_app_mode(Some(MANAGED), MANAGED));
        assert!(is_app_mode(Some(&format!("{MANAGED}/")), &MANAGED.replace("/secrets/", "//secrets/")));
        assert!(is_app_mode(Some("C:\\Users\\A\\AppData\\secrets\\model"), "c:/users/a/appdata/secrets/model"));
        assert!(!is_app_mode(Some("/Users/a/keys"), MANAGED) && !is_app_mode(None, MANAGED));
        assert_eq!(normalize_path("/"), "/");
        assert_eq!(managed_env_file(Some("/Users/a/keys"), MANAGED), None);
        assert_eq!(managed_env_file(Some(MANAGED), MANAGED), Some(MANAGED));
        assert!(is_legacy_env_file(Some("/Users/a/keys"), MANAGED) && !is_legacy_env_file(None, MANAGED) && !is_legacy_env_file(Some(MANAGED), MANAGED));
    }

    #[test]
    fn blocks_until_the_model_is_configured_in_the_app() {
        assert!(blocker(&Settings::default(), None).unwrap().contains("Chưa chọn AI để dịch"));
        let legacy = Settings { env_file: Some("/Users/a/keys".into()), ..configured() };
        assert_eq!(blocker(&legacy, Some(&with_key())).as_deref(), Some(LEGACY_ENV_NOTICE));
        assert!(blocker(&Settings { provider: None, ..configured() }, Some(&with_key())).unwrap().contains("Chưa chọn nhà cung cấp"));
        assert!(blocker(&Settings { model: "  ".into(), ..configured() }, Some(&with_key())).unwrap().contains("Chưa chọn model dịch"));
        assert!(blocker(&Settings { model: "a b".into(), ..configured() }, Some(&with_key())).unwrap().contains("không hợp lệ"));
        assert_eq!(blocker(&configured(), None), None, "chờ kết quả kiểm tra");
        assert_eq!(blocker(&configured(), Some(&with_key())), None);
    }

    #[test]
    fn names_what_the_provider_lacks() {
        assert_eq!(blocker(&configured(), Some(&check(EnvStatus::Ok))).as_deref(), Some("Chưa nhập API key cho Anthropic."));
        let missing = EnvCheck { missing: vec![MissingKey { model: "anthropic/x".into(), key_var: "ANTHROPIC_API_KEY".into() }], ..check(EnvStatus::MissingKey) };
        assert_eq!(translate_blocker(&configured(), Some(&missing), MANAGED, None).as_deref(), Some("Chưa nhập API key cho model anthropic/x."));
        let custom = Settings { provider: Some("other".into()), model: "other/llama3.2".into(), ..configured() };
        assert_eq!(blocker(&custom, Some(&check(EnvStatus::Ok))).as_deref(), Some("Chưa nhập địa chỉ máy chủ cho Khác."));
        assert_eq!(blocker(&Settings { api_base: Some("http://localhost:11434/v1".into()), ..custom }, Some(&check(EnvStatus::Ok))), None);
        let either = test_provider("x", "api_key", &[], &[], &[&["A"], &["B", "C"]]);
        assert_eq!(missing_vars(&either, &["B".into()]).as_deref(), Some("A; hoặc B và C"));
        assert_eq!(missing_vars(&either, &["C".into(), "B".into()]), None);
    }

    #[test]
    fn an_account_is_signed_in_to_and_never_asked_for_a_key() {
        let claude = Settings { provider: Some("claude".into()), model: "claude/claude-x".into(), ..configured() };
        let signed_out = |expired| EnvCheck {
            signed_out: vec![SignedOut { model: claude.model.clone(), account: "claude".into(), label: "Claude".into(), expired }],
            ..check(EnvStatus::SignedOut)
        };
        assert_eq!(blocker(&claude, Some(&signed_out(false))).as_deref(), Some("Chưa đăng nhập Claude."));
        assert!(blocker(&claude, Some(&signed_out(true))).unwrap().contains("Phiên đăng nhập Claude đã hết hạn"));
        assert!(!blocker(&claude, Some(&check(EnvStatus::NoFile))).unwrap().to_lowercase().contains("key"));
    }

    #[test]
    fn a_model_that_could_not_be_checked_only_warns() {
        let unknown = EnvCheck { unverified: vec!["bedrock/x".into()], ..with_key() };
        assert!(matches!(&notices(&configured(), Some(&unknown), MANAGED, Some(&providers()))[..], [Notice::Warning(text)] if text.contains("bedrock/x")));
        assert_eq!(blocker(&configured(), Some(&unknown)), None);
        assert!(blocker(&configured(), Some(&check(EnvStatus::NotFound))).unwrap().contains("chưa được lưu"));
    }
}
