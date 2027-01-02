//! Finds the `twinlex` translation core to spawn.
//!
//! An app opened from Finder does not get the shell's PATH, so it cannot see `~/.local/bin` or `/opt/homebrew/bin`; this module builds an
//! extended PATH itself and passes it to child processes too. (The `fix-path-env` crate is only on GitHub, not on crates.io, so no git
//! dependency is pulled in for this.)
//!
//! Search order: the path the user set; then the core bundled in the app (`Resources/core`: the engine `bin/twinlex` of `packages/engine` with
//! the model gateway; built by `tools/build-core`); then, debug builds only, the engine built in the repo, with the repo root as working
//! directory (recognized by `packages/engine/Cargo.toml` having `name = "twinlex-engine"`, two levels above `packages/desktop-core`, a path
//! baked in at compile time; release builds do not use it, see `repo_root`); finally an installed copy in `~/.local/bin`, `/opt/homebrew/bin`,
//! `/usr/local/bin`, PATH. The bundled core comes before the repo because it is what this app ships with; developers who want to run the repo code
//! set the core path in Settings. The repo comes before installed copies because those are usually older than the sources. Every candidate must pass the check
//! that `translate --help` mentions `--progress-json` and that `assist --help` `annotate --help` and `catalog --help` exit 0, so a core missing a command is never
//! chosen. Nor is the Python core of the versions up to 0.4, which a user may have chosen in one of them.

use crate::contracts::own_files::start_child;
use serde::Serialize;
use std::ffi::OsString;
use std::sync::OnceLock;
use std::path::{Path, PathBuf};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where the core comes from, so the UI can say clearly which core was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CoreSource {
    /// Path the user set in Settings.
    Custom,
    /// The engine and all it needs, inside the app bundle (`Resources/core`).
    Bundled,
    /// The engine built in the source repo.
    Repo,
    /// An installed copy on PATH.
    Installed,
}

#[derive(Clone, Debug, Serialize)]
pub struct CoreCommand {
    pub source: CoreSource,
    pub program: PathBuf,
    /// Working directory; the repo root for the repo's engine.
    pub cwd: Option<PathBuf>,
    /// Human-readable string, shown on the error screen and in the core info.
    pub display: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct CoreInfo {
    pub command: CoreCommand,
    pub version: String,
    /// Candidates ahead of the chosen core that were rejected, with the reasons.
    pub skipped: Vec<String>,
    /// The path the user set leads to a Python core, which is not among `skipped`: the interface says so in words of its own.
    pub chosen_is_outdated: bool,
}

static RESOURCE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The app's Resources directory, set once at startup so `locate` can find the bundled core. When running from source (dev) this directory has no `core`
/// and the bundled core is skipped.
pub fn set_resource_dir(dir: PathBuf) {
    let _ = RESOURCE_DIR.set(dir);
}

pub fn resource_dir() -> Option<PathBuf> {
    RESOURCE_DIR.get().cloned()
}

/// File name of the engine (`packages/engine`): `bin/` of the bundled core has it, and the repo's build output.
const ENGINE_FILE: &str = if cfg!(windows) { "twinlex.exe" } else { "twinlex" };

/// Bundled core: `<core>/bin/twinlex`, which finds the model gateway beside it.
fn bundled_core(resource_dir: Option<&Path>) -> Option<CoreCommand> {
    let core = resource_dir?.join("core");
    let engine = core.join("bin").join(ENGINE_FILE);
    engine.is_file().then(|| CoreCommand {
        display: format!("{} (lõi đóng gói trong app)", core.display()),
        source: CoreSource::Bundled,
        program: engine,
        cwd: None,
    })
}

/// The engine of the repo at `root`, when it is built there (`cargo build` in `packages/engine`).
fn repo_core(root: PathBuf) -> Option<CoreCommand> {
    let program = root.join("packages/engine/target/debug").join(ENGINE_FILE);
    program.is_file().then(|| CoreCommand { display: format!("{} (repo)", program.display()), source: CoreSource::Repo, program, cwd: Some(root) })
}

const GATEWAY_FILE: &str = if cfg!(windows) { "twinlex-gateway.exe" } else { "twinlex-gateway" };

/// The model gateway built in the source repo (`npm run build --workspace @twinlex/gateway`).
pub fn repo_gateway(root: &Path) -> PathBuf {
    root.join("packages/gateway/dist").join(GATEWAY_FILE)
}

/// The model gateway's executable, looked for like the engine does (`packages/engine/src/gateway.rs`): the one `TWINLEX_GATEWAY` names,
/// the one bundled with the core (`Resources/core/gateway`), then, debug builds only, the repo's build.
pub fn locate_gateway() -> Result<PathBuf, String> {
    let chosen = std::env::var_os("TWINLEX_GATEWAY").filter(|v| !v.is_empty()).map(PathBuf::from);
    gateway_from(chosen, resource_dir().as_deref(), repo_root().as_deref())
}

fn gateway_from(chosen: Option<PathBuf>, resource_dir: Option<&Path>, repo: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(chosen) = chosen {
        return if chosen.is_file() { Ok(chosen) } else { Err(format!("Không có file {} (biến TWINLEX_GATEWAY).", chosen.display())) };
    }
    let bundled = resource_dir.map(|dir| dir.join("core/gateway").join(GATEWAY_FILE));
    [bundled, repo.map(repo_gateway)].into_iter().flatten().find(|p| p.is_file()).ok_or_else(|| {
        "Không tìm thấy cổng model twinlex-gateway: hãy cài lại ứng dụng (bản chạy từ mã nguồn: npm run build --workspace @twinlex/gateway).".into()
    })
}

/// Directories that usually hold command-line tools a GUI app does not inherit from the shell: `~/.local/bin` (also
/// on Windows), `~/.cargo/bin`, and Homebrew on macOS.
pub fn extra_path_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(h) = std::env::home_dir() {
        dirs.push(h.join(".local").join("bin"));
        dirs.push(h.join(".cargo").join("bin"));
    }
    if cfg!(unix) {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
    }
    dirs
}

/// PATH to pass to child processes: extra directories first, the existing PATH after, duplicates removed.
pub fn extended_path() -> OsString {
    let mut seen: Vec<PathBuf> = Vec::new();
    let existing = std::env::var_os("PATH").unwrap_or_default();
    for dir in extra_path_dirs().into_iter().chain(std::env::split_paths(&existing)) {
        if !dir.as_os_str().is_empty() && !seen.contains(&dir) {
            seen.push(dir);
        }
    }
    std::env::join_paths(seen).unwrap_or(existing)
}

/// Program `name` (Windows appends `.exe`) in the first directory that has it.
fn find_in_dirs(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    dirs.iter().map(|d| d.join(&file)).find(|p| p.is_file())
}

fn path_dirs() -> Vec<PathBuf> {
    std::env::split_paths(&extended_path()).collect()
}

/// The repo root if the app is a debug build running from this repo's own sources. Release builds always return `None`: `CARGO_MANIFEST_DIR` is
/// a compile-time path, so a release built on a CI machine carries that machine's path (for example `D:\a\twinlex\...` on
/// Windows), and a user who creates that exact directory with a fake `Cargo.toml` would make the app run a fake core. Release builds
/// have a core of their own, so they need no repo.
pub fn repo_root() -> Option<PathBuf> {
    if cfg!(debug_assertions) {
        repo_root_at(Path::new(env!("CARGO_MANIFEST_DIR")))
    } else {
        None
    }
}

/// Root of the repo containing the crate at `manifest_dir` (`packages/desktop-core` is two levels below the root), recognized by
/// `packages/engine/Cargo.toml` having `name = "twinlex-engine"`.
fn repo_root_at(manifest_dir: &Path) -> Option<PathBuf> {
    let root = manifest_dir.parent()?.parent()?.to_path_buf();
    let manifest = std::fs::read_to_string(root.join("packages/engine/Cargo.toml")).ok()?;
    manifest.lines().any(|l| l.replace(' ', "") == "name=\"twinlex-engine\"").then_some(root)
}

fn command_of(c: &CoreCommand) -> Command {
    let mut cmd = Command::new(&c.program);
    for name in crate::translate::core_env_removals() {
        cmd.env_remove(name); // an AppImage sets variables for the app itself, see `core_env_removals`
    }
    cmd.env("PATH", extended_path());
    crate::proc_tree::no_window(&mut cmd); // the core probe does not pop up a console window on Windows
    if let Some(cwd) = &c.cwd {
        cmd.current_dir(cwd);
    }
    cmd
}

/// A first start can be slow (a virus scanner reads the whole core), so be generous, but never hang forever while holding a translation's slot.
const PROBE_TIMEOUT: Duration = Duration::from_secs(120);

/// Runs the command and captures stdout; after `PROBE_TIMEOUT` it is killed and counted as a failure.
fn output_within_timeout(mut cmd: Command) -> Option<(bool, String)> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = start_child(|| cmd.spawn()).ok()?;
    let mut stdout = child.stdout.take()?;
    // Read on a separate thread so the pipe does not fill up while waiting.
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let start = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(status) => return Some((status.success(), reader.join().ok()?)),
            None if start.elapsed() > PROBE_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// The reason to reject a core of the versions up to 0.4, all of which were written in Python.
const OUTDATED: &str = "thuộc bản cũ";
/// An option of `translate` that every one of them had and the engine does not.
const OUTDATED_OPTION: &str = "--port";

/// A core is usable when `translate --help` exits 0 and mentions `--progress-json`, and `assist --help`, `annotate --help` and `catalog --help` exit 0.
/// The error is the human-readable rejection reason.
fn check_core(c: &CoreCommand) -> Result<(), &'static str> {
    let mut cmd = command_of(c);
    cmd.args(["translate", "--help"]);
    match output_within_timeout(cmd) {
        None => return Err("không chạy được"),
        Some((ok, out)) if !(ok && out.contains("--progress-json")) => return Err("quá cũ, thiếu --progress-json"),
        Some((_, out)) if out.contains(OUTDATED_OPTION) => return Err(OUTDATED),
        Some(_) => {}
    }
    for (sub, reason) in [("assist", "quá cũ, thiếu lệnh assist"), ("annotate", "quá cũ, thiếu lệnh annotate"), ("catalog", "quá cũ, thiếu lệnh catalog")] {
        let mut cmd = command_of(c);
        cmd.args([sub, "--help"]);
        if !matches!(output_within_timeout(cmd), Some((true, _))) {
            return Err(reason);
        }
    }
    Ok(())
}

fn version_of(c: &CoreCommand) -> String {
    let mut cmd = command_of(c);
    cmd.arg("--version");
    output_within_timeout(cmd)
        .map(|(_, out)| out)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "không rõ phiên bản".into())
}

fn direct(source: CoreSource, program: PathBuf) -> CoreCommand {
    let label = if source == CoreSource::Custom { "đường dẫn đã đặt" } else { "bản cài" };
    CoreCommand { display: format!("{} ({label})", program.display()), source, program, cwd: None }
}

/// Candidates in priority order: the path the user set, the core bundled in the app, the repo's core, installed copies on PATH.
fn candidates_from(custom: Option<&Path>, dirs: &[PathBuf], repo: Option<PathBuf>, resource_dir: Option<&Path>) -> Vec<CoreCommand> {
    let mut list = Vec::new();
    if let Some(p) = custom.filter(|p| p.is_file()) {
        list.push(direct(CoreSource::Custom, p.to_path_buf()));
    }
    list.extend(bundled_core(resource_dir));
    list.extend(repo.and_then(repo_core));
    if let Some(p) = find_in_dirs("twinlex", dirs) {
        list.push(direct(CoreSource::Installed, p));
    }
    list
}

/// How to build the core, for those who run the app from its sources. Users never read it: a release build has none.
pub const BUILD_COMMAND: Option<&str> = if cfg!(debug_assertions) { Some("cargo build --manifest-path packages/engine/Cargo.toml") } else { None };

/// What to do when there is no core.
pub fn install_hint() -> String {
    let advice = BUILD_COMMAND.map_or_else(|| "Hãy cài lại ứng dụng".to_owned(), |command| format!("Hãy biên dịch lõi bằng lệnh `{command}`"));
    format!("Không tìm thấy lõi dịch twinlex. {advice}, hoặc chọn lõi trong Cài đặt.")
}

/// Picks the first usable candidate. The error lists every candidate tried and why it was rejected.
fn pick(list: Vec<CoreCommand>) -> Result<CoreInfo, String> {
    let (mut rejected, mut chosen_is_outdated) = (Vec::new(), false);
    for command in list {
        match check_core(&command) {
            Ok(()) => {
                let version = version_of(&command);
                return Ok(CoreInfo { command, version, skipped: rejected, chosen_is_outdated });
            }
            Err(OUTDATED) if command.source == CoreSource::Custom => chosen_is_outdated = true,
            Err(reason) => rejected.push(format!("{} ({reason})", command.display)),
        }
    }
    if chosen_is_outdated {
        rejected.insert(0, format!("lõi đã chọn ({OUTDATED})"));
    }
    if rejected.is_empty() {
        Err(install_hint())
    } else {
        Err(format!("{}\nĐã thử: {}", install_hint(), rejected.join("; ")))
    }
}

/// Finds the core in the priority order of `candidates_from`.
pub fn locate(custom: Option<&Path>) -> Result<CoreInfo, String> {
    pick(candidates_from(custom, &path_dirs(), repo_root(), resource_dir().as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[cfg(unix)]
    /// Fake core: a script that answers `translate --help`, `--version` and (if `with_assist`) `assist --help`.
    fn fake_core(dir: &Path, name: &str, with_assist: bool) -> PathBuf {
        fake_core_with(dir, name, with_assist, true)
    }

    #[cfg(unix)]
    /// Like `fake_core`, also choosing whether the `annotate` command exists.
    fn fake_core_with(dir: &Path, name: &str, with_assist: bool, with_annotate: bool) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        let assist_exit = if with_assist { 0 } else { 2 };
        let annotate_exit = if with_annotate { 0 } else { 2 };
        let script = format!(
            "#!/bin/sh\ncase \"$1 $2\" in\n  \"translate --help\") echo 'usage: --progress-json'; exit 0;;\n  \"assist --help\") echo 'usage: --stdio'; exit {assist_exit};;\n  \"annotate --help\") echo 'usage: --notes'; exit {annotate_exit};;\n  \"catalog --help\") echo 'usage: --provider'; exit 0;;\n  \"--version \") echo 'twinlex 0.0-{name}'; exit 0;;\nesac\nexit 2\n"
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    /// Fake bundled core in `resources/core`.
    fn fake_bundled(resources: &Path) -> PathBuf {
        fake_core(&resources.join("core/bin"), "twinlex", true)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("twinlex-core-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[cfg(unix)] // the fake core is a shell script
    #[test]
    fn core_without_assist_is_skipped_with_reason() {
        let dir = scratch("assist");
        let old = direct(CoreSource::Installed, fake_core(&dir, "old", false));
        let new = direct(CoreSource::Custom, fake_core(&dir, "new", true));
        let info = pick(vec![old, new]).expect("lõi có assist phải được chọn");
        assert_eq!(info.version, "twinlex 0.0-new");
        assert_eq!(info.command.source, CoreSource::Custom);
        assert_eq!(info.skipped.len(), 1);
        assert!(info.skipped[0].contains("thiếu lệnh assist"), "{:?}", info.skipped);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)] // the fake core is a shell script
    #[test]
    fn core_without_annotate_is_skipped_with_reason() {
        let dir = scratch("annotate");
        let old = direct(CoreSource::Installed, fake_core_with(&dir, "old", true, false));
        let new = direct(CoreSource::Custom, fake_core_with(&dir, "new", true, true));
        let info = pick(vec![old.clone(), new]).expect("lõi có annotate phải được chọn");
        assert_eq!(info.version, "twinlex 0.0-new");
        assert!(info.skipped[0].contains("thiếu lệnh annotate"), "{:?}", info.skipped);
        assert!(pick(vec![old]).unwrap_err().contains("thiếu lệnh annotate"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)] // the fake core is a shell script
    #[test]
    fn the_python_core_of_an_older_version_is_not_used_any_more() {
        let dir = scratch("python");
        let old = fake_core(&dir, "old", true);
        let script = std::fs::read_to_string(&old).unwrap().replace("usage: --progress-json", "usage: [--port PORT] --progress-json");
        std::fs::write(&old, &script).unwrap();
        let resources = dir.join("Resources");
        let bundled = fake_bundled(&resources);
        let locate = |custom: Option<&Path>, dirs: &[PathBuf]| pick(candidates_from(custom, dirs, None, Some(&resources)));

        let info = locate(Some(&old), &[]).unwrap();
        assert_eq!((&info.command.program, info.command.source, info.chosen_is_outdated), (&bundled, CoreSource::Bundled, true));
        assert!(info.skipped.is_empty(), "{:?}", info.skipped);
        assert_eq!(std::fs::read_to_string(&old).unwrap(), script, "the user's file stays");
        assert!(!locate(None, &[]).unwrap().chosen_is_outdated);
        let own = locate(Some(&fake_core(&dir, "own", true)), &[]).unwrap();
        assert_eq!((own.command.source, own.chosen_is_outdated), (CoreSource::Custom, false), "another core of the user's is still used");
        // Nor is one that was only found on this computer.
        std::fs::remove_file(bundled).unwrap();
        std::fs::rename(&old, dir.join("twinlex")).unwrap();
        assert!(locate(None, std::slice::from_ref(&dir)).unwrap_err().contains(OUTDATED));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)] // the fake core is a shell script
    #[test]
    fn only_core_without_assist_is_rejected() {
        let dir = scratch("only-old");
        let old = direct(CoreSource::Installed, fake_core(&dir, "old", false));
        let err = pick(vec![old]).unwrap_err();
        assert!(err.contains("thiếu lệnh assist"), "{err}");
        assert!(err.starts_with(&install_hint()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Who runs the app from its sources can build the core; who installed it can only install it again.
    #[test]
    fn users_are_not_told_to_compile() {
        assert_eq!(install_hint().contains("cargo"), cfg!(debug_assertions));
        assert_eq!(install_hint().contains("cài lại ứng dụng"), !cfg!(debug_assertions));
    }

    #[test]
    fn missing_program_is_rejected_not_panicking() {
        let ghost = direct(CoreSource::Custom, PathBuf::from("/khong/co/twinlex"));
        assert!(pick(vec![ghost]).unwrap_err().contains("không chạy được"));
        assert_eq!(pick(vec![]).unwrap_err(), install_hint());
    }

    #[cfg(unix)] // the fake core is a shell script
    #[test]
    fn repo_core_comes_before_installed_core() {
        let dir = scratch("order");
        let bin = dir.join("bin");
        let installed = fake_core(&bin, "twinlex", true);
        let custom = fake_core(&dir, "custom", true);
        let repo = dir.join("repo");
        assert!(candidates_from(None, &[], Some(repo.clone()), None).is_empty(), "nothing is built there yet");
        let engine = fake_core(&repo.join("packages/engine/target/debug"), "twinlex", true);
        let list = candidates_from(Some(&custom), std::slice::from_ref(&bin), Some(repo.clone()), None);
        let sources: Vec<CoreSource> = list.iter().map(|c| c.source).collect();
        assert_eq!(sources, [CoreSource::Custom, CoreSource::Repo, CoreSource::Installed]);
        assert_eq!((&list[1].program, list[1].cwd.as_deref()), (&engine, Some(repo.as_path())));
        assert_eq!(list[2].program, installed);
        // No repo (the repo has been moved away): only the installed copy is left.
        let list = candidates_from(None, &[bin], None, None);
        assert_eq!(list.iter().map(|c| c.source).collect::<Vec<_>>(), [CoreSource::Installed]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)] // the fake core is a shell script
    #[test]
    fn bundled_core_comes_after_custom_and_before_repo_and_installed() {
        let dir = scratch("bundled-order");
        let bin = dir.join("bin");
        fake_core(&bin, "twinlex", true);
        let custom = fake_core(&dir, "custom", true);
        let resources = dir.join("Resources");
        let bundled = fake_bundled(&resources);
        let repo = dir.join("repo");
        fake_core(&repo.join("packages/engine/target/debug"), "twinlex", true);
        let list = candidates_from(Some(&custom), std::slice::from_ref(&bin), Some(repo), Some(&resources));
        assert_eq!(list.iter().map(|c| c.source).collect::<Vec<_>>(), [CoreSource::Custom, CoreSource::Bundled, CoreSource::Repo, CoreSource::Installed]);
        assert_eq!(list[1].program, bundled);
        // No path set by the user: the bundled core comes first.
        let list = candidates_from(None, std::slice::from_ref(&bin), None, Some(&resources));
        assert_eq!(list.iter().map(|c| c.source).collect::<Vec<_>>(), [CoreSource::Bundled, CoreSource::Installed]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_bundled_core_is_not_a_candidate() {
        let dir = scratch("bundled-missing");
        let resources = dir.join("Resources");
        std::fs::create_dir_all(&resources).unwrap();
        assert!(candidates_from(None, &[], None, Some(&resources)).is_empty(), "thư mục Resources không có core thì không có ứng viên");
        assert!(candidates_from(None, &[], None, None).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)] // the fake core is a shell script
    #[test]
    fn broken_bundled_core_falls_through_to_next_candidate() {
        let dir = scratch("bundled-broken");
        let resources = dir.join("Resources");
        // Broken bundled core: exits with code 1 for every command, so `check_core` rejects it and the next core is chosen.
        let path = fake_bundled(&resources);
        std::fs::write(&path, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let installed = fake_core(&dir.join("bin"), "twinlex", true);
        let list = candidates_from(None, &[dir.join("bin")], None, Some(&resources));
        let info = pick(list).expect("lõi kế tiếp phải được chọn");
        assert_eq!(info.command.source, CoreSource::Installed);
        assert_eq!(info.command.program, installed);
        assert_eq!(info.skipped.len(), 1);
        assert!(info.skipped[0].contains("lõi đóng gói trong app"), "{:?}", info.skipped);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real core built by `tools/build-core` (skipped when not built): chosen as `Bundled`, it passes `check_core` and runs with a nearly
    /// empty environment, as on a machine that has only the app.
    #[test]
    fn built_bundled_core_is_chosen_and_passes_the_core_check() {
        let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/dist");
        if bundled_core(Some(&resources)).is_none() {
            eprintln!("bỏ qua: chưa dựng lõi (tools/build-core)");
            return;
        }
        let list = candidates_from(None, &[], None, Some(&resources));
        let info = pick(list).expect("lõi đóng gói phải qua check_core");
        assert_eq!(info.command.source, CoreSource::Bundled);
        assert!(info.version.contains("twinlex"), "{}", info.version);
        let mut cmd = Command::new(&info.command.program);
        cmd.args(["translate", "--help"]).env_clear();
        match std::env::var_os("SystemRoot") {
            Some(root) => cmd.env("SystemRoot", root), // Windows programs may not start without this variable
            None => cmd.env("PATH", "/usr/bin:/bin"),
        };
        let out = cmd.output().unwrap();
        assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("--progress-json"));
    }

    #[test]
    fn gateway_is_the_chosen_one_then_the_bundled_one_then_the_repo_build() {
        let dir = scratch("gateway");
        let touch = |path: PathBuf| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        let (resources, repo) = (dir.join("Resources"), dir.join("repo"));
        assert!(gateway_from(None, Some(&resources), Some(&repo)).unwrap_err().contains("Không tìm thấy"));
        let built = touch(repo_gateway(&repo));
        assert_eq!(gateway_from(None, Some(&resources), Some(&repo)).unwrap(), built);
        let bundled = touch(resources.join("core/gateway").join(GATEWAY_FILE));
        assert_eq!(gateway_from(None, Some(&resources), Some(&repo)).unwrap(), bundled);
        let chosen = touch(dir.join("cổng riêng"));
        assert_eq!(gateway_from(Some(chosen.clone()), Some(&resources), Some(&repo)).unwrap(), chosen);
        // A wrong path is an error: it must not quietly run another gateway.
        assert!(gateway_from(Some(dir.join("không-có")), Some(&resources), Some(&repo)).unwrap_err().contains("TWINLEX_GATEWAY"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extended_path_has_homebrew_and_no_duplicates() {
        let path = extended_path();
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(dirs.contains(&PathBuf::from("/opt/homebrew/bin")), cfg!(unix), "Homebrew chỉ có nghĩa trên macOS");
        let mut unique = dirs.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), dirs.len());
    }

    #[test]
    fn repo_root_at_recognizes_only_the_twinlex_repo() {
        let root = repo_root_at(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("crate nằm trong repo twinlex");
        assert!(root.join("packages/engine/Cargo.toml").is_file());
        let dir = scratch("repo-root");
        let manifest = dir.join("packages/desktop-core");
        std::fs::create_dir_all(dir.join("packages/engine")).unwrap();
        std::fs::create_dir_all(&manifest).unwrap();
        assert!(repo_root_at(&manifest).is_none(), "không có Cargo.toml của lõi thì không phải repo");
        std::fs::write(dir.join("packages/engine/Cargo.toml"), "[package]\nname = \"khac\"\n").unwrap();
        assert!(repo_root_at(&manifest).is_none(), "Cargo.toml của dự án khác thì không phải repo");
        std::fs::write(dir.join("packages/engine/Cargo.toml"), "[package]\nname = \"twinlex-engine\"\n").unwrap();
        assert_eq!(repo_root_at(&manifest).as_deref(), Some(dir.as_path()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Release builds never use the repo, even when the baked-in compile-time path points at a valid repo (as it does here).
    #[cfg(not(debug_assertions))]
    #[test]
    fn release_build_never_uses_the_repo() {
        assert!(repo_root_at(Path::new(env!("CARGO_MANIFEST_DIR"))).is_some(), "đường dẫn biên dịch vẫn trỏ vào repo");
        assert_eq!(repo_root(), None);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn repo_root_found_when_built_from_this_repo() {
        let root = repo_root().expect("app nằm trong repo twinlex");
        assert!(root.join("package.json").is_file(), "gốc repo là gốc workspace npm");
    }

    #[cfg(debug_assertions)] // release builds do not use the repo's core
    #[test]
    fn locate_finds_the_repo_core() {
        let info = locate(None).expect("lõi trong repo phải dùng được");
        assert!(info.version.contains("twinlex"));
        assert_eq!(info.command.source, CoreSource::Repo, "repo phải được ưu tiên hơn bản cài trên PATH");
    }
}
