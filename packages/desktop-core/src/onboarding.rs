//! Welcome screen: checks the connection through the core, and puts the sample paper of the trial translation on disk.
//!
//! `check_connection` runs the core's `twinlex check` and returns the JSON line the core prints verbatim (the core already masks
//! the key). Rust makes no network calls of its own.

use crate::backend::{Backend, blocking};
use crate::contracts::own_files::start_child;
use crate::core_locator::{self, CoreInfo};
use crate::translate::{normalize_model, prepare_core_child, validate_env_file, NO_ENV_FILE};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// The core sends one cheapest request with no retries; the first `uv run` may have to sync the environment.
const CHECK_TIMEOUT: Duration = Duration::from_secs(120);

/// The sample paper shipped inside the app (CC BY 4.0, see `sample/CREDITS.md`).
const SAMPLE: &[u8] = include_bytes!("../sample/screen-time.pdf");
const SAMPLE_NAME: &str = "screen-time.pdf";

/// Writes the sample paper to `<dir>/sample/` unless it is already there, and returns its path. The translation is written next to it,
/// which the app bundle does not allow.
pub fn write_sample(dir: &Path) -> Result<PathBuf, String> {
    let dir = dir.join("sample");
    let file = dir.join(SAMPLE_NAME);
    if file.metadata().is_ok_and(|m| m.len() == SAMPLE.len() as u64) {
        return Ok(file);
    }
    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, SAMPLE)).map_err(|e| format!("Không chép được bài mẫu: {e}"))?;
    Ok(file)
}

/// The `check` command as an argument array; the environment is cleaned as for every core spawn (the key only comes from `--env-file`).
pub fn build_check_command(core: &CoreInfo, env_file: Option<&str>, model: Option<&str>) -> Command {
    let c = &core.command;
    let mut cmd = Command::new(&c.program);
    cmd.args(&c.prefix).arg("check").arg("--env-file").arg(env_file.filter(|s| !s.is_empty()).unwrap_or(NO_ENV_FILE));
    if let Ok(Some(model)) = normalize_model(model) {
        cmd.arg("--model").arg(model);
    }
    if let Some(cwd) = &c.cwd {
        cmd.current_dir(cwd);
    }
    prepare_core_child(&mut cmd);
    cmd.stdin(Stdio::null());
    cmd
}

/// Last JSON line of stdout: an object with a bool `ok`.
pub fn parse_check(stdout: &str) -> Result<serde_json::Value, String> {
    let line = stdout.lines().rev().find(|l| !l.trim().is_empty()).ok_or("Lõi không trả kết quả kiểm tra.")?;
    let value: serde_json::Value = serde_json::from_str(line).map_err(|e| format!("Kết quả kiểm tra của lõi sai dạng ({e})."))?;
    if !value.get("ok").is_some_and(|v| v.is_boolean()) {
        return Err("Kết quả kiểm tra của lõi thiếu trường ok.".into());
    }
    Ok(value)
}

/// Last non-empty line of stderr, reported when the core could not print JSON (for example a core too old to have the `check` command).
fn last_line(stderr: &str) -> Option<&str> {
    stderr.lines().map(str::trim).rfind(|l| !l.is_empty())
}

pub async fn run_check(core: &CoreInfo, env_file: Option<&str>, model: Option<&str>) -> Result<serde_json::Value, String> {
    let child = start_child(|| build_check_command(core, env_file, model).spawn()).map_err(|e| format!("Không chạy được lõi ({}): {e}", core.command.display))?;
    let output = match tokio::time::timeout(CHECK_TIMEOUT, child.wait_with_output()).await {
        Ok(out) => out.map_err(|e| e.to_string())?,
        // `kill_on_drop`: the process is killed when the future is dropped.
        Err(_) => return Err("Kiểm tra kết nối quá lâu, đã dừng.".into()),
    };
    // Code 1 means `ok: false` with a reason: still read the JSON.
    parse_check(&String::from_utf8_lossy(&output.stdout)).map_err(|why| match last_line(&String::from_utf8_lossy(&output.stderr)) {
        Some(line) => format!("{why} Lõi báo: {line}"),
        None => why,
    })
}

impl Backend {
    /// The sample paper of the trial translation, put in the app's local data directory if it is not there yet.
    pub fn sample_pdf(&self) -> Result<String, String> {
        Ok(write_sample(&self.dirs.local_data)?.to_string_lossy().into_owned())
    }
}

/// Checks the config file and the connection to the model with `twinlex check`. `core_path` is the core the user picked in Settings.
pub async fn check_connection(env_file: Option<String>, model: Option<String>, core_path: Option<String>) -> Result<serde_json::Value, String> {
    validate_env_file(env_file.as_deref())?;
    normalize_model(model.as_deref())?;
    let core = blocking(move || core_locator::locate(core_path.as_deref().map(Path::new))).await?;
    run_check(&core, env_file.as_deref(), model.as_deref()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    #[cfg(unix)]
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("twinlex-onboarding-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dunce::canonicalize(dir).unwrap()
    }

    fn core_at(program: PathBuf, prefix: Vec<String>) -> CoreInfo {
        CoreInfo { command: core_locator::CoreCommand { source: core_locator::CoreSource::Custom, display: program.display().to_string(), program, prefix, cwd: None }, version: "t".into(), skipped: vec![] }
    }

    fn core() -> CoreInfo {
        core_at("/bin/twinlex".into(), vec!["--x".into()])
    }

    /// Fake core: prints `stdout`, then exits with code `code`.
    #[cfg(unix)]
    fn script(dir: &Path, stdout: &str, code: i32) -> CoreInfo {
        let path = dir.join(format!("check-{code}.sh"));
        fs::write(&path, format!("#!/bin/sh\necho 'log của lõi' >&2\nprintf '%s\\n' '{stdout}'\nexit {code}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        core_at(path, vec![])
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn run_check_returns_the_core_json_even_when_it_exits_1() {
        let dir = scratch("run");
        let failed = run_check(&script(&dir, r#"{"ok": false, "model": "m", "latency_s": null, "price_known": false, "error": "thiếu key"}"#, 1), None, None).await.unwrap();
        assert_eq!(failed["ok"], false);
        let ok = run_check(&script(&dir, r#"{"ok": true, "model": "m", "latency_s": 0.8, "price_known": true, "error": null}"#, 0), None, None).await.unwrap();
        assert_eq!(ok["latency_s"], 0.8);
        let err = run_check(&script(&dir, "", 2), None, None).await.unwrap_err();
        assert!(err.contains("log của lõi"), "{err}");
    }

    #[test]
    fn check_command_passes_env_file_and_model_as_arguments() {
        let args = |env: Option<&str>, model: Option<&str>| -> Vec<String> {
            build_check_command(&core(), env, model).as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect()
        };
        assert_eq!(args(Some("/a b/.env"), Some(" openai/gpt-4o ")), ["--x", "check", "--env-file", "/a b/.env", "--model", "openai/gpt-4o"]);
        assert_eq!(args(None, None), ["--x", "check", "--env-file", NO_ENV_FILE]);
        assert_eq!(args(Some(""), Some("--bad")), ["--x", "check", "--env-file", NO_ENV_FILE], "model sai cú pháp không đi tiếp");
    }

    #[test]
    fn check_output_is_the_core_json_line() {
        let ok = parse_check("log lạ\n{\"ok\": false, \"model\": \"m\", \"latency_s\": null, \"price_known\": false, \"error\": \"thiếu key ***\"}\n\n").unwrap();
        assert_eq!((ok["ok"].as_bool(), ok["error"].as_str()), (Some(false), Some("thiếu key ***")));
        assert!(parse_check("").is_err());
        assert!(parse_check("không phải json").is_err());
        assert!(parse_check("{\"ok\": \"yes\"}").unwrap_err().contains("ok"));
        assert_eq!(last_line("a\n  lỗi: không có lệnh check \n\n"), Some("lỗi: không có lệnh check"));
    }
}

#[cfg(test)]
mod sample_tests {
    use super::*;

    #[test]
    fn writes_the_sample_once_and_repairs_a_cut_copy() {
        let dir = std::env::temp_dir().join(format!("twinlex-sample-{}", std::process::id()));
        let file = write_sample(&dir).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), SAMPLE);
        std::fs::write(&file, b"cut").unwrap();
        assert_eq!(std::fs::read(write_sample(&dir).unwrap()).unwrap(), SAMPLE);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
