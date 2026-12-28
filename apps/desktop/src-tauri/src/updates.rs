//! Whether this install can update itself in place, asked by the webview (`update_support`) before every update check.
//!
//! Windows always can. On Linux two installs can. An AppImage: the updater replaces the file named by `APPIMAGE`, so it must really be
//! running from one (a directory extracted from an AppImage has no `APPIMAGE`, where the plugin would overwrite the running executable
//! itself). A `.deb` install: the plugin runs `dpkg -i` after the system asks for an administrator password, so the running executable must be
//! the one `dpkg` owns, under `/usr`; a package unpacked elsewhere would update `/usr` and restart the old copy. On macOS an app opened from
//! the mounted `.dmg`, or moved by Gatekeeper to a random read-only place (App Translocation), cannot be replaced: say so before a download
//! of hundreds of MB, not after it.

use std::path::Path;

use tauri::utils::config::BundleType;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateSupport {
    Supported,
    /// A `.deb` install: it updates itself, but installing asks for an administrator password.
    SupportedDeb,
    /// The package is updated by downloading and installing a new one by hand.
    NotSelfUpdating,
    /// macOS: running from the disk image; the app must be moved to Applications first.
    MoveToApplications,
}

/// `bundle` is how the binary was packaged, `appimage` the value of `APPIMAGE`, `exe` the running executable.
fn linux_support(bundle: Option<BundleType>, appimage: Option<&Path>, exe: Option<&Path>) -> UpdateSupport {
    match bundle {
        Some(BundleType::AppImage)
            if appimage.is_some_and(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("AppImage"))) =>
        {
            UpdateSupport::Supported
        }
        Some(BundleType::Deb) if exe.is_some_and(|p| p.starts_with("/usr")) => UpdateSupport::SupportedDeb,
        _ => UpdateSupport::NotSelfUpdating,
    }
}

fn macos_support(exe: &Path, read_only: bool) -> UpdateSupport {
    if read_only || exe.components().any(|c| c.as_os_str() == "AppTranslocation") {
        UpdateSupport::MoveToApplications
    } else {
        UpdateSupport::Supported
    }
}

/// `path` lies on a file system mounted read-only (a mounted `.dmg` does). Unknown counts as writable: the install itself reports the failure.
#[cfg(unix)]
fn on_read_only_volume(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut info = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is a valid C string and `info` is only read after statvfs reports success, which means it was filled in.
    unsafe { libc::statvfs(path.as_ptr(), info.as_mut_ptr()) == 0 && info.assume_init().f_flag & libc::ST_RDONLY != 0 }
}

#[cfg(not(unix))]
fn on_read_only_volume(_path: &Path) -> bool {
    false
}

#[tauri::command]
pub fn update_support() -> UpdateSupport {
    if cfg!(target_os = "linux") {
        let appimage = std::env::var_os("APPIMAGE");
        let exe = std::env::current_exe().ok();
        linux_support(tauri::utils::platform::bundle_type(), appimage.as_deref().map(Path::new), exe.as_deref())
    } else if cfg!(target_os = "macos") {
        std::env::current_exe().map_or(UpdateSupport::Supported, |exe| macos_support(&exe, on_read_only_volume(&exe)))
    } else {
        UpdateSupport::Supported
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("twinlex-updates-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn macos_needs_a_writable_place() {
        let installed = Path::new("/Applications/Twinlex PDF.app/Contents/MacOS/app");
        assert_eq!(macos_support(installed, false), UpdateSupport::Supported);
        assert_eq!(macos_support(installed, true), UpdateSupport::MoveToApplications, "mở thẳng từ .dmg");
        let moved = Path::new("/private/var/folders/x/T/AppTranslocation/1A2B/d/Twinlex PDF.app/Contents/MacOS/app");
        assert_eq!(macos_support(moved, false), UpdateSupport::MoveToApplications);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_read_only_volume_is_recognized() {
        assert!(on_read_only_volume(Path::new("/System")), "ổ hệ thống luôn chỉ đọc");
        assert!(!on_read_only_volume(&std::env::temp_dir()));
        assert!(!on_read_only_volume(Path::new("/khong/co")), "không rõ thì coi như ghi được");
    }

    #[test]
    fn the_webview_gets_the_names_it_expects() {
        let name = |s: UpdateSupport| serde_json::to_value(s).unwrap();
        assert_eq!(name(UpdateSupport::Supported), "supported");
        assert_eq!(name(UpdateSupport::SupportedDeb), "supportedDeb");
        assert_eq!(name(UpdateSupport::NotSelfUpdating), "notSelfUpdating");
        assert_eq!(name(UpdateSupport::MoveToApplications), "moveToApplications");
    }

    #[test]
    fn linux_needs_an_appimage_file_and_the_appimage_build() {
        let dir = scratch("appimage");
        let image = dir.join("Twinlex.PDF_0.1.2_amd64.AppImage");
        std::fs::write(&image, b"x").unwrap();
        let of = |bundle, appimage| linux_support(bundle, appimage, None);
        assert_eq!(of(Some(BundleType::AppImage), Some(image.as_path())), UpdateSupport::Supported);
        assert_eq!(of(Some(BundleType::AppImage), None), UpdateSupport::NotSelfUpdating, "APPIMAGE chưa đặt: bản đã giải nén hoặc chạy thẳng binary");
        assert_eq!(of(None, Some(image.as_path())), UpdateSupport::NotSelfUpdating, "binary dựng thường");
        assert_eq!(of(Some(BundleType::Rpm), Some(image.as_path())), UpdateSupport::NotSelfUpdating, "bản .rpm không phát hành");
        let missing = dir.join("không-có.AppImage");
        assert_eq!(of(Some(BundleType::AppImage), Some(missing.as_path())), UpdateSupport::NotSelfUpdating, "tệp không tồn tại");
        let other = dir.join("tep.bin");
        std::fs::write(&other, b"x").unwrap();
        assert_eq!(of(Some(BundleType::AppImage), Some(other.as_path())), UpdateSupport::NotSelfUpdating, "không đuôi .AppImage");
        assert_eq!(of(Some(BundleType::AppImage), Some(dir.as_path())), UpdateSupport::NotSelfUpdating, "thư mục");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_deb_updates_itself_only_where_dpkg_installed_it() {
        let of = |exe| linux_support(Some(BundleType::Deb), None, exe);
        assert_eq!(of(Some(Path::new("/usr/bin/app"))), UpdateSupport::SupportedDeb);
        assert_eq!(of(Some(Path::new("/home/an/giai-nen/usr/bin/app"))), UpdateSupport::NotSelfUpdating, "gói giải nén chỗ khác");
        assert_eq!(of(None), UpdateSupport::NotSelfUpdating, "không rõ đang chạy tệp nào");
    }

    /// The release is built from `tauri.conf.json` as it is: it must keep the release key, the HTTPS endpoint and signed versions, and never
    /// carry the test-build overrides (plain HTTP, another key) the updater checks pass through `--config`.
    #[test]
    fn the_release_config_has_no_test_override() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &config["plugins"]["updater"];
        assert!(updater.get("dangerousInsecureTransportProtocol").is_none(), "cờ chỉ dành cho bản thử");
        assert_eq!(updater["requireSignedVersion"], true);
        let endpoints = updater["endpoints"].as_array().expect("endpoints");
        assert!(!endpoints.is_empty() && endpoints.iter().all(|e| e.as_str().is_some_and(|e| e.starts_with("https://"))), "endpoint phải là HTTPS");
        assert_eq!(
            updater["pubkey"],
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDY3Q0E4RjQzMDAzNENGRkQKUldUOXp6UUFRNC9LWjlmNmhSY2E2S2NCdk03b1hOQlhUamFrbTllMU85OTFhVmFjVjljQmo5ckIK",
            "khóa công khai phát hành"
        );
    }
}
