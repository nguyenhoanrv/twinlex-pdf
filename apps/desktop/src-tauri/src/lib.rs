mod accounts;
#[cfg(target_os = "macos")]
mod app_menu;
mod assist;
#[cfg(all(test, unix))] // the fake core is a shell script, stopped with Unix signals
mod assist_integration_tests;
#[cfg(test)]
mod contract_corpus;
/// Types generated from `packages/contracts/schema/` (do not edit; `npm run gen --workspace @twinlex/contracts`).
/// The app uses only some of them, and the generated files cannot carry the allowances themselves: unused types, and
/// the `done` event that holds a whole `result.json` next to small variants.
#[allow(dead_code, clippy::large_enum_variant)]
mod contracts;
mod core_locator;
mod env_check;
mod export_notes;
mod library_notes;
mod library_search;
mod save_copy;
mod model_config;
mod onboarding;
mod proc_tree;
mod provider_table;
mod recents;
mod sidecar_files;
mod translate;
#[cfg(all(test, unix))]
mod translate_integration_tests;
mod update_package;
#[cfg(all(test, unix))]
mod update_package_tests;
mod updates;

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
        .manage(translate::JobState::default())
        .manage(sidecar_files::KnownDirs::default())
        .manage(recents::SourcePdfs::default())
        .manage(sidecar_files::RunStatsCache::default())
        .manage(export_notes::ExportedFiles::default())
        .manage(library_search::SearchCache::default())
        .manage(ExitGate::default())
        .manage(accounts::SignIns::default())
        .manage(provider_table::ProviderTable::default())
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app_menu::install(app.handle())?;
            if let Ok(dir) = app.path().resource_dir() {
                core_locator::set_resource_dir(dir);
            }
            if let Ok(dir) = model_config::secrets_dir(app.handle()) {
                accounts::set_accounts_file(dir.join(accounts::ACCOUNTS_FILE));
            }
            app.manage(assist::host_for(app.handle()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            recents::probe_translation,
            recents::list_recents,
            recents::add_recent,
            recents::remove_recent,
            recents::relink_recent,
            recents::set_last_page,
            translate::core_info,
            translate::start_translate,
            translate::cancel_translate,
            env_check::check_env_file,
            model_config::model_config_path,
            model_config::save_model_config,
            model_config::clear_model_key,
            model_config::fetch_catalog,
            accounts::list_accounts,
            accounts::account_sign_in,
            accounts::account_paste_address,
            accounts::account_cancel_sign_in,
            accounts::account_sign_out,
            assist::assist_configure,
            assist::assist_ask,
            assist::assist_cancel,
            sidecar_files::load_notes,
            sidecar_files::save_notes,
            sidecar_files::load_chat,
            sidecar_files::save_chat,
            sidecar_files::load_overrides,
            sidecar_files::save_overrides,
            sidecar_files::load_user_glossary,
            sidecar_files::save_user_glossary,
            sidecar_files::load_paragraph_map,
            sidecar_files::load_rebuild_baseline,
            sidecar_files::load_review,
            sidecar_files::list_run_stats,
            onboarding::check_connection,
            onboarding::sample_pdf,
            export_notes::export_notes,
            library_notes::list_all_notes,
            library_search::search_library,
            save_copy::save_translation_copy,
            save_copy::save_glossary_csv,
            export_notes::open_exported,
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
                    translate::shutdown(&app.state::<translate::JobState>());
                    assist::shutdown(app);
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
}
