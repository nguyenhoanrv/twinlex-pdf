//! The downloaded update package, kept on disk so that quitting the app does not lose hundreds of MB, and the restart that follows an install.
//!
//! The updater plugin keeps a download in memory only. These commands work on the plugin's own `Update` (from its `check` command): they save
//! the package in the app's cache directory, and a package is only offered or installed after the plugin has verified it against the signature
//! and version of the release announced now.

use std::path::{Path, PathBuf};

use tauri::{ipc::Channel, AppHandle, Manager, ResourceId, Runtime, Webview};
use tauri_plugin_updater::Update;

/// Progress in the shape of the plugin's own `DownloadEvent`.
#[derive(Clone, serde::Serialize)]
#[serde(tag = "event", content = "data")]
pub enum Progress {
    #[serde(rename_all = "camelCase")]
    Started { content_length: Option<u64> },
    #[serde(rename_all = "camelCase")]
    Progress { chunk_length: usize },
    Finished,
}

fn package_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    app.path().app_cache_dir().map(|dir| dir.join("update")).map_err(|e| e.to_string())
}

fn package_path(dir: &Path, version: &str) -> PathBuf {
    // the version comes from the unsigned manifest: nothing of it may act as a path
    let name: String = version.chars().map(|c| if c.is_ascii_alphanumeric() || ".-+".contains(c) { c } else { '_' }).collect();
    dir.join(format!("{name}.pkg"))
}

/// Writes through a temporary file (a package is either whole or absent) and drops the packages of other versions.
fn save(dir: &Path, version: &str, bytes: &[u8]) -> std::io::Result<()> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let path = package_path(dir, version);
    let partial = path.with_extension("part");
    let written = std::fs::write(&partial, bytes).and_then(|()| std::fs::rename(&partial, path));
    if written.is_err() {
        let _ = std::fs::remove_file(partial); // a full disk must not keep hundreds of MB of half a package
    }
    written
}

fn update_of<R: Runtime>(webview: &Webview<R>, rid: ResourceId) -> Result<std::sync::Arc<Update>, String> {
    webview.resources_table().get::<Update>(rid).map_err(|e| e.to_string())
}

/// Whether this release was already downloaded. A damaged or foreign file is removed.
#[tauri::command]
pub async fn cached_update<R: Runtime>(webview: Webview<R>, rid: ResourceId) -> Result<bool, String> {
    let update = update_of(&webview, rid)?;
    let path = package_path(&package_dir(webview.app_handle())?, &update.version);
    // hundreds of MB to read and hash: off the async runtime, this runs while the app is starting
    tauri::async_runtime::spawn_blocking(move || {
        let Ok(bytes) = std::fs::read(&path) else {
            return false;
        };
        let valid = update.verify(&bytes).is_ok();
        if !valid {
            let _ = std::fs::remove_file(path);
        }
        valid
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn download_update<R: Runtime>(webview: Webview<R>, rid: ResourceId, on_event: Channel<Progress>) -> Result<(), String> {
    let update = update_of(&webview, rid)?;
    let mut started = false;
    let bytes = update
        .download(
            |chunk_length, content_length| {
                if !started {
                    started = true;
                    let _ = on_event.send(Progress::Started { content_length });
                }
                let _ = on_event.send(Progress::Progress { chunk_length });
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    save(&package_dir(webview.app_handle())?, &update.version, &bytes).map_err(|e| format!("Không lưu được gói cập nhật: {e}"))?;
    let _ = on_event.send(Progress::Finished);
    Ok(())
}

/// Installs the saved package (the plugin verifies it again). A `.deb` install waits here for the administrator password. On Windows this ends the process, so the file is then removed by the next
/// check that finds nothing newer.
#[tauri::command]
pub async fn install_update<R: Runtime>(webview: Webview<R>, rid: ResourceId) -> Result<(), String> {
    let update = update_of(&webview, rid)?;
    let path = package_path(&package_dir(webview.app_handle())?, &update.version);
    let bytes = std::fs::read(&path).map_err(|e| format!("Không đọc được gói cập nhật đã tải: {e}"))?;
    // unpacking takes long, and a `.deb` waits for a person to type a password: off the async runtime
    tauri::async_runtime::spawn_blocking(move || update.install(&bytes))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(path);
    Ok(())
}

#[tauri::command]
pub fn clear_update_packages<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    match std::fs::remove_dir_all(package_dir(&app)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// The `.app` an executable runs from, if it runs from one.
#[cfg(any(target_os = "macos", test))]
fn app_bundle(exe: &Path) -> Option<&Path> {
    exe.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app"))
}

/// Restarts with the new window in front. Tauri's own restart opens the bundle with `open -g`, which leaves it behind the other windows.
#[tauri::command]
pub fn restart_app<R: Runtime>(app: AppHandle<R>) {
    #[cfg(target_os = "macos")]
    if let Ok(exe) = std::env::current_exe() {
        let opened = app_bundle(&exe)
            .and_then(|bundle| std::process::Command::new("/usr/bin/open").arg("-n").arg(bundle).status().ok())
            .is_some_and(|status| status.success());
        if opened {
            return app.exit(0);
        }
    }
    app.request_restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_package_replaces_the_older_one() {
        let dir = std::env::temp_dir().join(format!("twinlex-package-{}", std::process::id()));
        save(&dir, "0.4.4", b"cu").unwrap();
        save(&dir, "0.4.5", b"moi").unwrap();
        assert!(!package_path(&dir, "0.4.4").exists());
        assert_eq!(std::fs::read(package_path(&dir, "0.4.5")).unwrap(), b"moi");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_version_never_leaves_the_directory() {
        let dir = Path::new("/cache/update");
        assert_eq!(package_path(dir, "../../etc/x").parent(), Some(dir));
    }

    #[test]
    fn only_an_executable_inside_a_bundle_has_one() {
        let exe = Path::new("/Applications/Twinlex PDF.app/Contents/MacOS/app");
        assert_eq!(app_bundle(exe), Some(Path::new("/Applications/Twinlex PDF.app")));
        assert_eq!(app_bundle(Path::new("/repo/target/debug/app")), None);
    }
}
