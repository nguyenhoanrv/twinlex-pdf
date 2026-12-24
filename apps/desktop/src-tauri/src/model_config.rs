//! The model configuration the app manages itself, instead of a `.env` file the user writes by hand.
//!
//! Two places, two roles:
//!   - `settings.json` (the web UI's plugin store) holds what is not secret: `model`, `provider`, `apiBase`.
//!   - the managed file `secrets/model.env` holds only keys, plus the variables the core needs to treat a self-chosen endpoint
//!     strictly: `TWINLEX_API_BASE` and `TWINLEX_CUSTOM_API_KEY` (present, even empty, whenever the base URL is).
//!
//! The managed file is an ordinary env file that every core spawn gets through `--env-file` (the key reaches the core only that way;
//! argv carries just the path). It is derived state: each save rebuilds the whole file from the keys it already holds plus the
//! request, sorted by name. The web UI never receives a key or a base URL back: commands return only the path, and `check_env_file`
//! reports variable names. The file is `0600` in a `0700` directory (Unix; Windows relies on the inherited ACL of the local data
//! directory), and the capability file denies the webview any read of that directory.
//!
//! The same text format is read by `packages/core/tests/test_redact.py` (`MANAGED_ENV_FILE`).

use crate::assist::AssistHost;
use crate::contracts::model_catalog::ProviderInfo;
use crate::core_locator::{self, CoreInfo};
use crate::env_check::parse_env;
use crate::provider_table::{is_provider_var, ProviderTable};
use crate::sidecar_files::write_atomic;
use crate::translate::{prepare_core_child, NO_ENV_FILE};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager, State};
use tokio::process::Command;
use url::Url;

/// Directory inside the app's config (local data on Windows) directory that holds the managed file.
pub const SECRETS_DIR: &str = "secrets";
/// The managed file.
pub const MODEL_FILE: &str = "model.env";
/// Key variable of the self-chosen endpoint ("Khác"); `config.CUSTOM_KEY_VAR` in the core.
pub const CUSTOM_KEY_VAR: &str = "TWINLEX_CUSTOM_API_KEY";
pub const API_BASE_VAR: &str = "TWINLEX_API_BASE";
const MAX_KEY_LEN: usize = 4096;
const MAX_API_BASE_LEN: usize = 2048;
const MAX_MANAGED_BYTES: u64 = 1 << 20;
/// `uv run` may have to sync the environment on the first call; listing live models adds a 10 s timeout inside the core.
const CATALOG_TIMEOUT: Duration = Duration::from_secs(120);
const FILE_MODE: u32 = 0o600;
#[cfg(unix)]
const DIR_MODE: u32 = 0o700;

/// Every write goes through this lock: two saves at once never lose each other's change.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveRequest {
    /// Base URL of a self-chosen OpenAI-compatible endpoint ("Khác"); absent means the file carries no endpoint at all.
    #[serde(default)]
    pub api_base: Option<String>,
    /// Variables of a provider and their new values; the ones not named here keep what they have.
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct SavedConfig {
    pub path: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ConfigPath {
    pub path: String,
    pub exists: bool,
}

// ---------- Validation ----------

fn validate_value(value: &str) -> Result<(), String> {
    if value.is_empty() || value.chars().count() > MAX_KEY_LEN {
        return Err(format!("Giá trị phải dài từ 1 đến {MAX_KEY_LEN} ký tự."));
    }
    if value.chars().any(char::is_control) {
        return Err("Giá trị có ký tự điều khiển (xuống dòng, tab...): hãy dán lại.".into());
    }
    if value.trim() != value {
        return Err("Giá trị có khoảng trắng ở đầu hoặc cuối: hãy dán lại.".into());
    }
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0] == bytes[bytes.len() - 1] && (bytes[0] == b'"' || bytes[0] == b'\'') {
        return Err("Giá trị đang nằm trong dấu nháy: hãy bỏ dấu nháy hai đầu.".into());
    }
    Ok(())
}

/// A base URL the core can use: http or https with a host, no whitespace or control characters, no user and password, no query or
/// fragment (users paste tokens there). Returns the parsed form, which is what is written.
pub fn validate_api_base(raw: &str) -> Result<String, String> {
    if raw.is_empty() || raw.len() > MAX_API_BASE_LEN {
        return Err("Base URL không được để trống và không quá 2048 ký tự.".into());
    }
    if raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Base URL có khoảng trắng hoặc ký tự điều khiển.".into());
    }
    let url = Url::parse(raw).map_err(|e| format!("Base URL không hợp lệ ({e}). Ví dụ: http://localhost:11434/v1"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("Base URL phải bắt đầu bằng http:// hoặc https:// và có tên máy chủ.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Base URL không được chứa tên người dùng hay mật khẩu (user:pass@): hãy nhập key ở ô key.".into());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("Base URL không được có phần ?query hay #fragment.".into());
    }
    Ok(url.as_str().to_string())
}

// ---------- The file ----------

type Vars = BTreeMap<String, String>;

/// The variables worth keeping from what the file holds now: those of the providers and nothing else (the file is derived state). A saved
/// `*_API_KEY` stays even when the catalog does not list it, so that changing to another core never deletes a key.
fn kept(text: &str, providers: &[ProviderInfo]) -> Vars {
    let known = |name: &str| is_provider_var(providers, name) || name.ends_with("_API_KEY");
    parse_env(text).into_iter().filter(|(name, value)| known(name) && !value.is_empty() || name == CUSTOM_KEY_VAR || name == API_BASE_VAR).collect()
}

/// The file's text from its variables: sorted by name, `NAME=value` per line, a value may contain `=`.
pub fn render(vars: &Vars) -> String {
    vars.iter().map(|(name, value)| format!("{name}={value}\n")).collect()
}

/// The variables after applying `request` to the current ones (all validation happens here).
pub fn apply(mut vars: Vars, request: &SaveRequest, providers: &[ProviderInfo]) -> Result<Vars, String> {
    match request.api_base.as_deref() {
        Some(raw) => {
            vars.insert(API_BASE_VAR.into(), validate_api_base(raw)?);
            vars.entry(CUSTOM_KEY_VAR.into()).or_default(); // present (even empty) turns on the core's strict key rule
        }
        None => {
            vars.remove(API_BASE_VAR);
            vars.remove(CUSTOM_KEY_VAR);
        }
    }
    for (var, value) in &request.values {
        if !is_provider_var(providers, var) {
            return Err(format!("Biến \"{var}\" không thuộc nhà cung cấp nào trong danh mục của lõi."));
        }
        if var == CUSTOM_KEY_VAR && request.api_base.is_none() {
            return Err("Key của endpoint tự chọn cần kèm base URL.".into());
        }
        validate_value(value)?;
        vars.insert(var.clone(), value.clone());
    }
    Ok(vars)
}

/// The variables after removing one. The custom key stays present but empty while a base URL is set.
pub fn without_key(mut vars: Vars, var: &str) -> Result<Vars, String> {
    if var == API_BASE_VAR || !vars.contains_key(var) {
        return Err(format!("Chưa lưu giá trị nào cho \"{var}\"."));
    }
    if var == CUSTOM_KEY_VAR && vars.contains_key(API_BASE_VAR) {
        vars.insert(CUSTOM_KEY_VAR.into(), String::new());
    } else {
        vars.remove(var);
    }
    Ok(vars)
}

/// Where the managed file lives: the config directory on macOS and Linux, the local (not roaming) data directory on Windows.
pub(crate) fn secrets_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let base = if cfg!(windows) { app.path().app_local_data_dir() } else { app.path().app_config_dir() };
    base.map(|dir| dir.join(SECRETS_DIR)).map_err(|e| format!("Không tìm thấy thư mục cấu hình của app: {e}"))
}

/// Creates the directory if needed and sets it to `0700` explicitly: on macOS its parent already exists with the default permission, and
/// creating with a mode only affects the directories it creates.
pub(crate) fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("Không tạo được thư mục {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(DIR_MODE)).map_err(|e| format!("Không đặt được quyền của {}: {e}", dir.display()))?;
    }
    Ok(())
}

fn read_current(dir: &Path, providers: &[ProviderInfo]) -> Result<Vars, String> {
    match crate::sidecar_files::read_limited(&dir.join(MODEL_FILE), MAX_MANAGED_BYTES)? {
        Some(bytes) => Ok(kept(&String::from_utf8_lossy(&bytes), providers)),
        None => Ok(Vars::new()),
    }
}

/// Removes temp files a crashed save left behind (saves are serialized, so none of them is in use).
fn sweep_temp_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&format!(".{MODEL_FILE}.")) && name.ends_with(".tmp") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Rewrites the file in `dir` from `change(current variables)`. Returns the path.
fn rewrite(dir: &Path, providers: &[ProviderInfo], change: impl FnOnce(Vars) -> Result<Vars, String>) -> Result<PathBuf, String> {
    let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    ensure_private_dir(dir)?;
    sweep_temp_files(dir);
    let vars = change(read_current(dir, providers)?)?;
    write_atomic(dir, MODEL_FILE, render(&vars).as_bytes(), FILE_MODE, |_| false)?;
    Ok(dir.join(MODEL_FILE))
}

pub fn save_in(dir: &Path, request: &SaveRequest, providers: &[ProviderInfo]) -> Result<SavedConfig, String> {
    let path = rewrite(dir, providers, |vars| apply(vars, request, providers))?;
    Ok(SavedConfig { path: path.to_string_lossy().into_owned() })
}

pub fn clear_in(dir: &Path, var: &str, providers: &[ProviderInfo]) -> Result<SavedConfig, String> {
    let path = rewrite(dir, providers, |vars| without_key(vars, var))?;
    Ok(SavedConfig { path: path.to_string_lossy().into_owned() })
}

// ---------- Commands ----------

/// Path of the managed file and whether it exists yet. Never reads or returns its content.
#[tauri::command]
pub fn model_config_path(app: AppHandle) -> Result<ConfigPath, String> {
    let path = secrets_dir(&app)?.join(MODEL_FILE);
    Ok(ConfigPath { exists: path.is_file(), path: path.to_string_lossy().into_owned() })
}

/// The save changes what the assistant must read, and the core loads its env file once at startup: stop it so the next question
/// starts it again with the new file.
#[tauri::command]
pub async fn save_model_config(app: AppHandle, host: State<'_, AssistHost>, table: State<'_, ProviderTable>, request: SaveRequest) -> Result<SavedConfig, String> {
    let dir = secrets_dir(&app)?;
    let providers = table.get(None).await?; // the settings screen has fetched it by now, from the core the user chose
    let saved = tauri::async_runtime::spawn_blocking(move || save_in(&dir, &request, &providers)).await.map_err(|e| e.to_string())??;
    host.reload_keys().await;
    Ok(saved)
}

#[tauri::command]
pub async fn clear_model_key(app: AppHandle, host: State<'_, AssistHost>, table: State<'_, ProviderTable>, key_var: String) -> Result<SavedConfig, String> {
    let dir = secrets_dir(&app)?;
    let providers = table.get(None).await?;
    let saved = tauri::async_runtime::spawn_blocking(move || clear_in(&dir, &key_var, &providers)).await.map_err(|e| e.to_string())??;
    host.reload_keys().await;
    Ok(saved)
}

// ---------- Catalog ----------

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogRequest {
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub live: bool,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub core_path: Option<String>,
}

pub(crate) fn valid_provider_id(id: &str) -> bool {
    !id.starts_with('-') && !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The `catalog` command as an argument array; `env_file` (the managed file) is only passed for a live list, which needs the keys.
pub fn build_catalog_command(core: &CoreInfo, request: &CatalogRequest, env_file: Option<&Path>) -> Result<Command, String> {
    let c = &core.command;
    let mut cmd = Command::new(&c.program);
    cmd.args(&c.prefix).arg("catalog");
    if let Some(provider) = request.provider.as_deref() {
        if !valid_provider_id(provider) {
            return Err(format!("Provider \"{provider}\" không hợp lệ."));
        }
        cmd.arg("--provider").arg(provider);
        if request.live {
            cmd.arg("--live").arg("--env-file").arg(env_file.map(Path::as_os_str).unwrap_or(NO_ENV_FILE.as_ref()));
            if let Some(base) = request.base_url.as_deref().filter(|b| !b.is_empty()) {
                cmd.arg("--base-url").arg(validate_api_base(base)?);
            }
        }
    } else if request.live {
        return Err("Lấy danh sách trực tiếp cần chọn provider.".into());
    }
    if let Some(cwd) = &c.cwd {
        cmd.current_dir(cwd);
    }
    prepare_core_child(&mut cmd);
    cmd.stdin(Stdio::null());
    Ok(cmd)
}

/// Last JSON line of stdout: an object with a `providers` array (the shape of `model-catalog.schema.json`); forwarded unchanged.
pub fn parse_catalog(stdout: &str) -> Result<serde_json::Value, String> {
    let line = stdout.lines().rev().find(|l| !l.trim().is_empty()).ok_or("Lõi không trả danh mục model.")?;
    let value: serde_json::Value = serde_json::from_str(line).map_err(|e| format!("Danh mục model của lõi sai dạng ({e})."))?;
    if !value.get("providers").is_some_and(|v| v.is_array()) {
        return Err("Danh mục model của lõi thiếu trường providers.".into());
    }
    Ok(value)
}

pub async fn run_catalog(core: &CoreInfo, request: &CatalogRequest, env_file: Option<&Path>) -> Result<serde_json::Value, String> {
    let child = build_catalog_command(core, request, env_file)?
        .spawn()
        .map_err(|e| format!("Không chạy được lõi ({}): {e}", core.command.display))?;
    let output = match tokio::time::timeout(CATALOG_TIMEOUT, child.wait_with_output()).await {
        Ok(out) => out.map_err(|e| e.to_string())?,
        // `kill_on_drop`: the process is killed when the future is dropped.
        Err(_) => return Err("Lấy danh mục model quá lâu, đã dừng. Kiểm tra lõi và mạng rồi thử lại.".into()),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let line = stderr.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("lõi thoát với lỗi");
        return Err(line.trim_start_matches("lỗi: ").to_string());
    }
    parse_catalog(&String::from_utf8_lossy(&output.stdout))
}

/// Providers, or one provider's models, from the core (`twinlex catalog`), JSON forwarded as is. `live` asks the provider itself
/// with the keys of the managed file or the account's sign-in; the core says which of them is missing.
#[tauri::command]
pub async fn fetch_catalog(app: AppHandle, table: State<'_, ProviderTable>, request: CatalogRequest) -> Result<serde_json::Value, String> {
    let env_file = secrets_dir(&app)?.join(MODEL_FILE);
    let env_file = env_file.is_file().then_some(env_file);
    let core_path = request.core_path.clone();
    let core = tauri::async_runtime::spawn_blocking(move || core_locator::locate(core_path.as_deref().map(Path::new))).await.map_err(|e| e.to_string())??;
    let catalog = run_catalog(&core, &request, env_file.as_deref()).await?;
    table.remember(&catalog).await;
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core_locator::{CoreCommand, CoreSource};
    use crate::provider_table::{sample_table, test_provider};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    const CANARY: &str = "sk-canary-0123456789abcdef";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("twinlex-modelconfig-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dunce::canonicalize(dir).unwrap()
    }

    fn key(var: &str, key: &str) -> SaveRequest {
        SaveRequest { values: [(var.to_string(), key.to_string())].into(), ..Default::default() }
    }

    fn save_in(dir: &Path, request: &SaveRequest) -> Result<SavedConfig, String> {
        super::save_in(dir, request, &sample_table())
    }

    fn clear_in(dir: &Path, var: &str) -> Result<SavedConfig, String> {
        super::clear_in(dir, var, &sample_table())
    }

    fn text(dir: &Path) -> String {
        fs::read_to_string(dir.join(MODEL_FILE)).unwrap()
    }

    #[test]
    fn the_file_text_is_locked_to_the_literal_the_core_tests_read() {
        let dir = scratch("literal").join(SECRETS_DIR);
        save_in(&dir, &key("ANTHROPIC_API_KEY", "sk-ant-test=abc==def")).unwrap();
        save_in(&dir, &key("OPENAI_API_KEY", "sk-openai-0123456789")).unwrap();
        save_in(&dir, &SaveRequest { api_base: Some("http://localhost:11434/v1".into()), ..Default::default() }).unwrap();
        // Same bytes as `MANAGED_ENV_FILE` in packages/core/tests/test_redact.py: sorted names, a key may contain `=`, the custom key is present but empty.
        assert_eq!(
            text(&dir),
            "ANTHROPIC_API_KEY=sk-ant-test=abc==def\nOPENAI_API_KEY=sk-openai-0123456789\nTWINLEX_API_BASE=http://localhost:11434/v1\nTWINLEX_CUSTOM_API_KEY=\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn file_is_0600_in_a_0700_directory_even_when_the_parent_was_0755() {
        let parent = scratch("perm");
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
        let dir = parent.join(SECRETS_DIR);
        fs::create_dir(&dir).unwrap(); // exists already with the default permission, like the config directory on macOS
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        save_in(&dir, &key("OPENROUTER_API_KEY", CANARY)).unwrap();
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(dir.join(MODEL_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        // A second save replaces the file through a new temp file: still 0600.
        save_in(&dir, &key("OPENROUTER_API_KEY", "sk-canary-second-0123456789")).unwrap();
        assert_eq!(fs::metadata(dir.join(MODEL_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn the_mode_is_set_when_the_file_is_created_not_afterwards() {
        // With umask 0 a file created without an explicit mode would be 0666: 0600 proves the mode was given at creation, so the key is
        // never readable by others, not even between the write and a later chmod.
        let dir = scratch("umask").join(SECRETS_DIR);
        ensure_private_dir(&dir).unwrap();
        let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = unsafe { libc::umask(0) };
        let written = write_atomic(&dir, MODEL_FILE, b"A_API_KEY=x\n", FILE_MODE, |_| false);
        unsafe { libc::umask(old) };
        written.unwrap();
        assert_eq!(fs::metadata(dir.join(MODEL_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_temp_file_left_by_a_crash_is_removed_by_the_next_save() {
        let dir = scratch("sweep").join(SECRETS_DIR);
        ensure_private_dir(&dir).unwrap();
        let leftover = dir.join(format!(".{MODEL_FILE}.1-1.tmp"));
        fs::write(&leftover, "OPENROUTER_API_KEY=old\n").unwrap();
        save_in(&dir, &key("OPENROUTER_API_KEY", CANARY)).unwrap();
        assert!(!leftover.exists());
    }

    #[test]
    fn a_failure_halfway_leaves_the_old_file_intact_and_no_temp_file() {
        let dir = scratch("atomic").join(SECRETS_DIR);
        save_in(&dir, &key("OPENROUTER_API_KEY", CANARY)).unwrap();
        let before = text(&dir);
        // The request is refused after the directory is open: nothing changes.
        assert!(save_in(&dir, &key("OPENROUTER_API_KEY", "có\nxuống dòng")).is_err());
        assert_eq!(text(&dir), before);
        // The target is a directory: the rename fails, the temp file is removed.
        let blocked = scratch("atomic-blocked").join(SECRETS_DIR);
        fs::create_dir_all(blocked.join(MODEL_FILE)).unwrap();
        assert!(save_in(&blocked, &key("OPENROUTER_API_KEY", CANARY)).is_err());
        let names: Vec<_> = fs::read_dir(&blocked).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, [MODEL_FILE], "{names:?}");
    }

    #[test]
    fn two_saves_at_once_do_not_lose_each_other() {
        let dir = scratch("race").join(SECRETS_DIR);
        let vars: Vec<String> = (0..8).map(|i| format!("PROVIDER{i}_API_KEY")).collect();
        let vars: Vec<&str> = vars.iter().map(String::as_str).collect();
        let table = [test_provider("p", "api_key", &vars, &[], &[])];
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let (dir, table) = (dir.clone(), table.clone());
                std::thread::spawn(move || super::save_in(&dir, &key(&format!("PROVIDER{i}_API_KEY"), &format!("key-value-{i}-0123456789")), &table).unwrap())
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let vars = read_current(&dir, &sample_table()).unwrap();
        assert_eq!(vars.len(), 8, "{vars:?}");
        assert!((0..8).all(|i| vars[&format!("PROVIDER{i}_API_KEY")] == format!("key-value-{i}-0123456789")));
    }

    #[test]
    fn what_commands_return_never_holds_a_key_or_a_base_url() {
        let dir = scratch("returned").join(SECRETS_DIR);
        let saved = save_in(&dir, &SaveRequest { api_base: Some("http://localhost:11434/v1".into()), values: [(CUSTOM_KEY_VAR.to_string(), CANARY.to_string())].into() }).unwrap();
        let json = serde_json::to_string(&saved).unwrap();
        assert!(!json.contains(CANARY) && !json.contains("11434"), "{json}");
        let cleared = serde_json::to_string(&clear_in(&dir, CUSTOM_KEY_VAR).unwrap()).unwrap();
        assert!(!cleared.contains(CANARY));
        let listed = serde_json::to_string(&ConfigPath { path: saved.path.clone(), exists: true }).unwrap();
        assert!(!listed.contains(CANARY));
    }

    #[test]
    fn bad_input_is_refused_before_anything_is_written() {
        let dir = scratch("bad").join(SECRETS_DIR);
        let base = |b: &str| SaveRequest { api_base: Some(b.into()), ..Default::default() };
        for bad in [
            "http://host/v1\nTWINLEX_X=1",
            "http://host/v1\r",
            "http://host/v1\t",
            "http://host /v1",
            "http://user:pass@host/v1",
            "http://user@host/v1",
            "http://host/v1?token=abc",
            "http://host/v1#frag",
            "ftp://host/v1",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "localhost:11434",
            "",
        ] {
            assert!(save_in(&dir, &base(bad)).is_err(), "đáng ra phải từ chối {bad:?}");
        }
        for bad in ["openrouter_api_key", "OPENROUTER_KEY", "1_API_KEY", "OPEN-ROUTER_API_KEY", "PATH", "_API_KEY", "TWINLEX_MODEL", "TWINLEX_API_BASE", "UNKNOWN_API_KEY"] {
            assert!(save_in(&dir, &key(bad, CANARY)).is_err(), "đáng ra phải từ chối biến {bad:?}");
        }
        for bad in ["", "a\nb", "a\rb", "a\tb", " a", "a ", "\"quoted\"", "'quoted'", &"x".repeat(MAX_KEY_LEN + 1)] {
            assert!(save_in(&dir, &key("OPENROUTER_API_KEY", bad)).is_err(), "đáng ra phải từ chối key {bad:?}");
        }
        assert!(save_in(&dir, &key(CUSTOM_KEY_VAR, CANARY)).is_err(), "key của endpoint tự chọn cần base URL");
        assert!(!dir.join(MODEL_FILE).exists(), "không file nào được ghi");
        // A legitimate key may contain `=`, `#`, `$`, spaces inside.
        save_in(&dir, &key("OPENROUTER_API_KEY", "a=b#c$d e")).unwrap();
        assert_eq!(read_current(&dir, &sample_table()).unwrap()["OPENROUTER_API_KEY"], "a=b#c$d e");
    }

    #[test]
    fn base_url_is_written_in_its_parsed_form() {
        let dir = scratch("parsed").join(SECRETS_DIR);
        save_in(&dir, &SaveRequest { api_base: Some("HTTP://LocalHost:11434/v1".into()), ..Default::default() }).unwrap();
        assert!(text(&dir).contains("TWINLEX_API_BASE=http://localhost:11434/v1\n"), "{}", text(&dir));
    }

    #[test]
    fn leaving_the_custom_endpoint_removes_the_base_url_and_the_custom_key_but_keeps_provider_keys() {
        let dir = scratch("switch").join(SECRETS_DIR);
        save_in(&dir, &key("OPENROUTER_API_KEY", CANARY)).unwrap();
        save_in(&dir, &SaveRequest { api_base: Some("http://localhost:11434/v1".into()), values: [(CUSTOM_KEY_VAR.to_string(), "custom-key-0123456789".to_string())].into() }).unwrap();
        assert!(text(&dir).contains("TWINLEX_CUSTOM_API_KEY=custom-key-0123456789"));
        // Back to a normal provider: no base URL in the request.
        save_in(&dir, &SaveRequest::default()).unwrap();
        let t = text(&dir);
        assert!(!t.contains(API_BASE_VAR) && !t.contains(CUSTOM_KEY_VAR), "{t}");
        assert!(t.contains(&format!("OPENROUTER_API_KEY={CANARY}")), "key của provider thường được giữ để đổi qua lại");
    }

    #[test]
    fn an_empty_key_request_keeps_the_stored_key_and_clearing_removes_only_that_line() {
        let dir = scratch("keep").join(SECRETS_DIR);
        save_in(&dir, &key("OPENROUTER_API_KEY", CANARY)).unwrap();
        save_in(&dir, &key("OPENAI_API_KEY", "sk-openai-0123456789")).unwrap();
        save_in(&dir, &SaveRequest::default()).unwrap();
        assert!(text(&dir).contains(CANARY), "không gửi key mới nghĩa là giữ key cũ");
        clear_in(&dir, "OPENROUTER_API_KEY").unwrap();
        let t = text(&dir);
        assert!(!t.contains(CANARY) && t.contains("OPENAI_API_KEY=sk-openai-0123456789"), "{t}");
        assert!(clear_in(&dir, "path").is_err());
    }

    #[test]
    fn clearing_the_custom_key_keeps_the_variable_present_while_a_base_url_is_set() {
        let dir = scratch("clear-custom").join(SECRETS_DIR);
        save_in(&dir, &SaveRequest { api_base: Some("http://localhost:11434/v1".into()), values: [(CUSTOM_KEY_VAR.to_string(), "custom-key-0123456789".to_string())].into() }).unwrap();
        clear_in(&dir, CUSTOM_KEY_VAR).unwrap();
        assert!(text(&dir).contains("TWINLEX_CUSTOM_API_KEY=\n"), "{}", text(&dir));
    }

    #[test]
    fn a_hand_edited_file_keeps_only_keys_and_the_endpoint() {
        let text = "# ghi chú\nOPENROUTER_API_KEY=abc-0123456789\nTWINLEX_MODEL=openai/x\nHOME=/x\nANTHROPIC_API_KEY=\nAWS_REGION=eu-west-1\nGONE_API_KEY=old-0123\n";
        let kept = kept(text, &sample_table());
        assert_eq!(kept.keys().collect::<Vec<_>>(), ["AWS_REGION", "GONE_API_KEY", "OPENROUTER_API_KEY"], "{kept:?}");
    }

    #[test]
    fn a_provider_with_several_variables_is_saved_together_and_one_can_be_cleared() {
        let dir = scratch("several").join(SECRETS_DIR);
        let request = |values: &[(&str, &str)]| SaveRequest { values: values.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(), ..Default::default() };
        save_in(&dir, &request(&[("AWS_ACCESS_KEY_ID", "AKIA0123"), ("AWS_SECRET_ACCESS_KEY", "s3cret/=="), ("AWS_REGION", "eu-west-1")])).unwrap();
        assert_eq!(text(&dir), "AWS_ACCESS_KEY_ID=AKIA0123\nAWS_REGION=eu-west-1\nAWS_SECRET_ACCESS_KEY=s3cret/==\n");
        clear_in(&dir, "AWS_REGION").unwrap();
        assert_eq!(text(&dir), "AWS_ACCESS_KEY_ID=AKIA0123\nAWS_SECRET_ACCESS_KEY=s3cret/==\n");
        assert!(save_in(&dir, &request(&[("HF_TOKEN", "hf_123456"), ("PATH", "/x")])).is_err());
        assert!(!text(&dir).contains("HF_TOKEN"), "một biến sai thì không ghi biến nào");
    }

    #[test]
    fn the_base_url_cannot_be_cleared_as_if_it_were_a_key() {
        let dir = scratch("clear-base").join(SECRETS_DIR);
        save_in(&dir, &SaveRequest { api_base: Some("http://localhost:11434/v1".into()), ..Default::default() }).unwrap();
        assert!(clear_in(&dir, API_BASE_VAR).is_err());
    }

    fn fake_core() -> CoreInfo {
        CoreInfo {
            command: CoreCommand { source: CoreSource::Custom, program: "/lõi/giả".into(), prefix: vec!["run".into()], cwd: None, display: "lõi giả".into() },
            version: "gia".into(),
            skipped: vec![],
        }
    }

    fn args(cmd: &Command) -> Vec<String> {
        cmd.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn catalog_command_passes_paths_and_ids_never_keys() {
        let core = fake_core();
        let file = PathBuf::from("/cấu hình/secrets/model.env");
        let cmd = build_catalog_command(&core, &CatalogRequest::default(), None).unwrap();
        assert_eq!(args(&cmd), ["run", "catalog"]);
        let request = CatalogRequest { provider: Some("other".into()), live: true, base_url: Some("http://localhost:11434/v1".into()), core_path: None };
        let cmd = build_catalog_command(&core, &request, Some(&file)).unwrap();
        let a = args(&cmd);
        assert_eq!(a, ["run", "catalog", "--provider", "other", "--live", "--env-file", "/cấu hình/secrets/model.env", "--base-url", "http://localhost:11434/v1"]);
        assert!(!a.join(" ").contains(CANARY));
        let plain = build_catalog_command(&core, &CatalogRequest { provider: Some("anthropic".into()), ..Default::default() }, Some(&file)).unwrap();
        assert_eq!(args(&plain), ["run", "catalog", "--provider", "anthropic"], "danh sách tĩnh không cần file key");
        assert!(build_catalog_command(&core, &CatalogRequest { provider: Some("--live".into()), ..Default::default() }, None).is_err());
        assert!(build_catalog_command(&core, &CatalogRequest { live: true, ..Default::default() }, None).is_err());
        let bad_base = CatalogRequest { provider: Some("other".into()), live: true, base_url: Some("http://u:p@h/v1".into()), core_path: None };
        assert!(build_catalog_command(&core, &bad_base, Some(&file)).is_err());
    }

    /// Fake core: prints `stdout` to stdout and `stderr` to stderr, then exits with `code`.
    #[cfg(unix)]
    fn script_core(name: &str, stdout: &str, stderr: &str, code: i32) -> CoreInfo {
        let dir = scratch(name);
        let path = dir.join("core.sh");
        fs::write(&path, format!("#!/bin/sh\nprintf '%s\\n' '{stderr}' >&2\nprintf '%s\\n' '{stdout}'\nexit {code}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        CoreInfo { command: CoreCommand { source: CoreSource::Custom, program: path, prefix: vec![], cwd: None, display: "lõi giả".into() }, version: "gia".into(), skipped: vec![] }
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn run_catalog_forwards_the_core_json_and_reports_the_core_error_line() {
        let ok = script_core("catalog-ok", r#"{"providers":[],"provider":null,"models":null,"source":null}"#, "log của lõi", 0);
        let value = run_catalog(&ok, &CatalogRequest::default(), None).await.unwrap();
        assert!(value["providers"].is_array());
        let failed = script_core("catalog-fail", "", "lỗi: thiếu key ANTHROPIC_API_KEY để lấy danh sách model", 1);
        let request = CatalogRequest { provider: Some("anthropic".into()), live: true, ..Default::default() };
        let err = run_catalog(&failed, &request, None).await.unwrap_err();
        assert_eq!(err, "thiếu key ANTHROPIC_API_KEY để lấy danh sách model");
        let missing = CoreInfo { command: CoreCommand { program: "/không/có/lõi".into(), ..ok.command.clone() }, ..ok };
        assert!(run_catalog(&missing, &CatalogRequest::default(), None).await.unwrap_err().contains("Không chạy được lõi"));
    }

    #[test]
    fn catalog_output_must_be_the_expected_json_line() {
        assert!(parse_catalog("").is_err());
        assert!(parse_catalog("không phải json").is_err());
        assert!(parse_catalog("{\"ok\":true}").is_err());
        let v = parse_catalog("log dòng đầu\n{\"providers\":[],\"provider\":null,\"models\":null,\"source\":null}\n").unwrap();
        assert!(v["providers"].is_array());
    }

    #[test]
    fn the_webview_is_denied_the_directory_that_holds_the_key() {
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let scope = capability["permissions"].as_array().unwrap().iter().find(|p| p["identifier"] == "fs:scope").expect("fs:scope");
        let denied: Vec<&str> = scope["deny"].as_array().expect("deny").iter().filter_map(|d| d["path"].as_str()).collect();
        assert!(denied.contains(&"$APPCONFIG/secrets/**") && denied.contains(&"$APPLOCALDATA/secrets/**"), "{denied:?}");
        // The account tokens of the command line, at the gateway's default places (`accountsPath` in packages/gateway/src/accounts-store.ts):
        // `~/.config`, `$XDG_CONFIG_HOME` on Linux, `%LOCALAPPDATA%` on Windows. The `*` covers its temporary and lock files. The app's own
        // token file is in `secrets` (lib.rs).
        for base in ["$HOME/.config", "$CONFIG", "$LOCALDATA"] {
            let path = format!("{base}/twinlex/{}*", crate::accounts::ACCOUNTS_FILE);
            assert!(denied.contains(&path.as_str()), "thiếu {path}: {denied:?}");
        }
        let allowed: Vec<&str> = scope["allow"].as_array().unwrap().iter().filter_map(|d| d["path"].as_str()).collect();
        assert!(allowed.contains(&"$HOME/**"), "deny phải thắng allow này");
        // External disks: macOS /Volumes, Linux /media/<user>, /run/media/<user>, /mnt. Narrow patterns only, never a bare /media/** or /**.
        for path in ["/Volumes/**", "/media/*/**", "/run/media/*/**", "/mnt/**"] {
            assert!(allowed.contains(&path), "thiếu {path}");
        }
        assert!(allowed.iter().all(|p| !["/**", "/media/**", "/run/**", "/etc/**", "/usr/**", "/var/**", "/proc/**"].contains(p)), "{allowed:?}");
    }

    /// A file as the versions before the model gateway wrote it: the seven providers they offered, plus "Khác" with its base URL and key.
    #[test]
    fn a_file_saved_by_an_older_version_works_without_entering_anything_again() {
        use crate::env_check::{check_text, EnvStatus};
        let old = [
            ("openrouter", "OPENROUTER_API_KEY", "openrouter/deepseek/deepseek-chat"),
            ("openai", "OPENAI_API_KEY", "openai/gpt-4o-mini"),
            ("anthropic", "ANTHROPIC_API_KEY", "anthropic/claude-haiku-4-5"),
            ("gemini", "GEMINI_API_KEY", "gemini/gemini-2.5-flash"),
            ("deepseek", "DEEPSEEK_API_KEY", "deepseek/deepseek-chat"),
            ("groq", "GROQ_API_KEY", "groq/openai/gpt-oss-20b"),
            ("mistral", "MISTRAL_API_KEY", "mistral/mistral-small-latest"),
        ];
        let mut table: Vec<_> = old.iter().map(|(prefix, var, _)| test_provider(prefix, "api_key", &[var], &[], &[&[var]])).collect();
        table.push(test_provider("other", "none", &[CUSTOM_KEY_VAR], &[], &[]));
        let keys: Vars = old.iter().map(|(prefix, var, _)| (var.to_string(), format!("key-{prefix}-0123456789"))).collect();
        let base = "http://localhost:11434/v1";
        let endpoint: Vars = [(API_BASE_VAR.to_string(), base.to_string()), (CUSTOM_KEY_VAR.to_string(), "custom-key-0123456789".to_string())].into();
        let everything: Vars = keys.clone().into_iter().chain(endpoint).collect();

        for (_, _, model) in old {
            let check = check_text(&render(&keys), Some(model), &table);
            assert_eq!((check.status, check.unverified.len()), (EnvStatus::Ok, 0), "{model}");
        }
        for model in ["openai/llama3.2", "other/llama3.2"] {
            assert_eq!(check_text(&render(&everything), Some(model), &table).status, EnvStatus::Ok, "{model}");
        }
        // The first save of the new version keeps everything the old one wrote.
        let dir = scratch("upgrade").join(SECRETS_DIR);
        ensure_private_dir(&dir).unwrap();
        fs::write(dir.join(MODEL_FILE), render(&everything)).unwrap();
        super::save_in(&dir, &SaveRequest { api_base: Some(base.into()), ..Default::default() }, &table).unwrap();
        assert_eq!(text(&dir), render(&everything));
        super::save_in(&dir, &SaveRequest::default(), &table).unwrap();
        assert_eq!(text(&dir), render(&keys), "đổi sang nhà cung cấp thường: chỉ bỏ endpoint và key riêng của nó");
    }

    #[test]
    fn a_managed_file_passes_the_env_file_checks() {
        let dir = scratch("validate").join(SECRETS_DIR);
        let saved = save_in(&dir, &key("OPENROUTER_API_KEY", CANARY)).unwrap();
        assert!(crate::translate::validate_env_file(Some(&saved.path)).is_ok());
        let check = crate::env_check::check_text(&text(&dir), Some("openrouter/deepseek/deepseek-chat"), &sample_table());
        assert_eq!(check.status, crate::env_check::EnvStatus::Ok);
        assert_eq!(check.key_vars_present, ["OPENROUTER_API_KEY"]);
        assert!(!serde_json::to_string(&check).unwrap().contains(CANARY));
    }
}
