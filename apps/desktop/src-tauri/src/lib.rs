#[cfg(target_os = "macos")]
mod app_menu;
mod commands;
mod update_package;
#[cfg(all(test, unix))]
mod update_package_tests;
mod updates;

use commands::TauriEvents;
use desktop_core::{AppDirs, Backend, core_locator};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{Emitter, Manager};

/// Quitting waits for the UI to flush its pending writes (notes, chat, edits): the first time the user quits, keep the app alive and tell the UI;
/// the UI calls `exit_after_flush` when done. If the UI does not answer within `EXIT_GRACE`, quit anyway so the app never hangs.
const EXIT_GRACE: Duration = Duration::from_secs(4);

#[derive(Default)]
pub struct ExitGate {
    asked: AtomicBool,
    confirmed: AtomicBool,
}

impl ExitGate {
    /// True if the app must be kept alive so the UI can flush (first time only); false if it may quit right away.
    fn hold(&self) -> bool {
        !self.confirmed.load(Ordering::SeqCst) && !self.asked.swap(true, Ordering::SeqCst)
    }

    /// Already waiting for the UI: a further quit request still keeps the app alive (no quitting halfway, no re-emitting).
    fn waiting(&self) -> bool {
        self.asked.load(Ordering::SeqCst) && !self.confirmed.load(Ordering::SeqCst)
    }

    fn confirm(&self) {
        self.confirmed.store(true, Ordering::SeqCst);
    }
}

/// First quit request: tell the UI to flush and arm the hard-quit timer. True if the app must be kept alive.
fn begin_exit(app: &tauri::AppHandle) -> bool {
    if !app.state::<ExitGate>().hold() {
        return false;
    }
    let _ = app.emit("app://exit-requested", ());
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(EXIT_GRACE);
        handle.state::<ExitGate>().confirm();
        handle.exit(0);
    });
    true
}

/// The UI has finished writing: let the app quit.
#[tauri::command]
fn exit_after_flush(app: tauri::AppHandle) {
    app.state::<ExitGate>().confirm();
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .manage(ExitGate::default())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app_menu::install(app.handle())?;
            if let Ok(dir) = app.path().resource_dir() {
                core_locator::set_resource_dir(dir);
            }
            app.manage(Backend::new(AppDirs::of(&app.config().identifier)?, Arc::new(TauriEvents(app.handle().clone()))));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::probe_translation,
            commands::list_recents,
            commands::add_recent,
            commands::remove_recent,
            commands::relink_recent,
            commands::set_last_page,
            commands::core_info,
            commands::start_translate,
            commands::cancel_translate,
            commands::check_env_file,
            commands::model_config_path,
            commands::save_model_config,
            commands::clear_model_key,
            commands::fetch_catalog,
            commands::list_accounts,
            commands::account_sign_in,
            commands::account_paste_address,
            commands::account_cancel_sign_in,
            commands::account_sign_out,
            commands::assist_configure,
            commands::assist_ask,
            commands::assist_cancel,
            commands::load_notes,
            commands::save_notes,
            commands::load_chat,
            commands::save_chat,
            commands::load_overrides,
            commands::save_overrides,
            commands::load_user_glossary,
            commands::save_user_glossary,
            commands::load_paragraph_map,
            commands::load_rebuild_baseline,
            commands::load_review,
            commands::list_run_stats,
            commands::check_connection,
            commands::sample_pdf,
            commands::export_notes,
            commands::list_all_notes,
            commands::search_library,
            commands::save_translation_copy,
            commands::save_glossary_csv,
            commands::open_exported,
            exit_after_flush,
            updates::update_support,
            update_package::cached_update,
            update_package::download_update,
            update_package::install_update,
            update_package::clear_update_packages,
            update_package::restart_app,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            match event {
                // Closing the main window: keep it open so the UI can flush (closing it right away loses the webview before the write).
                tauri::RunEvent::WindowEvent { label, event: tauri::WindowEvent::CloseRequested { api, .. }, .. } if label == "main" => {
                    if begin_exit(app) || app.state::<ExitGate>().waiting() {
                        api.prevent_close();
                    }
                }
                // The user is quitting (code None); a quit the app itself requested (code Some) is not intercepted.
                tauri::RunEvent::ExitRequested { api, code: None, .. } => {
                    if begin_exit(app) || app.state::<ExitGate>().waiting() {
                        api.prevent_exit();
                    }
                }
                tauri::RunEvent::Exit => {
                    if let Some(backend) = app.try_state::<Backend>() {
                        backend.shutdown();
                    }
                }
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_holds_once_then_waits_until_confirmed() {
        let gate = ExitGate::default();
        assert!(!gate.waiting());
        assert!(gate.hold(), "lần đầu: giữ app lại");
        assert!(gate.waiting());
        assert!(!gate.hold(), "yêu cầu thoát thêm lần nữa không phát lại");
        assert!(gate.waiting(), "vẫn đang chờ giao diện");
        gate.confirm();
        assert!(!gate.waiting());
        assert!(!gate.hold(), "đã xác nhận thì thoát được");
    }

    #[test]
    fn confirming_first_lets_the_app_exit_without_holding() {
        let gate = ExitGate::default();
        gate.confirm();
        assert!(!gate.hold());
        assert!(!gate.waiting());
    }

    /// The library and the keys of every installed version are in the directories Tauri gives the app: the backend must look there.
    #[test]
    fn the_backend_uses_the_directories_tauri_gives_the_app() {
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().identifier = "com.twinlex.pdf.test".into();
        let app = tauri::test::mock_builder().build(context).unwrap();
        let path = app.path();
        let of_tauri = AppDirs { data: path.app_data_dir().unwrap(), local_data: path.app_local_data_dir().unwrap(), config: path.app_config_dir().unwrap() };
        assert_eq!(AppDirs::of("com.twinlex.pdf.test").unwrap(), of_tauri);
    }

    #[test]
    fn the_webview_is_denied_the_directory_that_holds_the_key() {
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let scope = capability["permissions"].as_array().unwrap().iter().find(|p| p["identifier"] == "fs:scope").expect("fs:scope");
        let denied: Vec<&str> = scope["deny"].as_array().expect("deny").iter().filter_map(|d| d["path"].as_str()).collect();
        assert!(denied.contains(&"$APPCONFIG/secrets/**") && denied.contains(&"$APPLOCALDATA/secrets/**"), "{denied:?}");
        // The account tokens of the command line, at the gateway's default places (`accountsPath` in packages/gateway/src/accounts-store.ts):
        // `~/.config`, `$XDG_CONFIG_HOME` on Linux, `%LOCALAPPDATA%` on Windows. The `*` covers its temporary and lock files. The app's own
        // token file is in `secrets` (`AppDirs::secrets`).
        for base in ["$HOME/.config", "$CONFIG", "$LOCALDATA"] {
            let path = format!("{base}/twinlex/{}*", desktop_core::accounts::ACCOUNTS_FILE);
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
}
