//! The commands the web UI calls: each hands its arguments to `desktop_core::Backend` and does nothing else. Events go out through
//! [`TauriEvents`].

use desktop_core::accounts::{self, AccountState, SignInEvent, SignInFailure};
use desktop_core::assist::{self, AskRequest, AssistConfig, StateMsg};
use desktop_core::contracts::{chat::ChatFile, notes::{NotesFile, Side}, overrides::OverridesFile};
use desktop_core::core_locator::CoreInfo;
use desktop_core::env_check::EnvCheck;
use desktop_core::export_notes::ExportReport;
use desktop_core::library_notes::DocNotes;
use desktop_core::library_search::SearchHit;
use desktop_core::model_config::{CatalogRequest, ConfigPath, SaveRequest, SavedConfig};
use desktop_core::recents::{Probe, RecentEntry, RecentView, Relink};
use desktop_core::sidecar_files::{InFileOrder, RebuildBaseline, ReviewEntry, RunStats, UserTerm};
use desktop_core::translate::{self, EventSink, TranslateOptions};
use desktop_core::{Backend, onboarding};
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, State};

type App<'a> = State<'a, Backend>;

/// Sends the backend's events to the web UI.
#[derive(Clone)]
pub struct TauriEvents(pub AppHandle);

impl EventSink for TauriEvents {
    fn send(&self, channel: &'static str, payload: Value) {
        let _ = self.0.emit(channel, payload);
    }
}

impl assist::Sink for TauriEvents {
    fn event(&self, payload: Value) {
        let _ = self.0.emit(assist::EVENT_CHANNEL, payload);
    }

    fn state(&self, state: StateMsg) {
        let _ = self.0.emit(assist::STATE_CHANNEL, state);
    }
}

// ---------- Library ----------

#[tauri::command]
pub async fn probe_translation(app: App<'_>, pdf_path: String) -> Result<Option<Probe>, String> {
    app.probe_translation(pdf_path).await
}

#[tauri::command]
pub async fn list_recents(app: App<'_>) -> Result<Vec<RecentView>, String> {
    app.list_recents().await
}

#[tauri::command]
pub async fn add_recent(app: App<'_>, entry: RecentEntry) -> Result<(), String> {
    app.add_recent(entry).await
}

#[tauri::command]
pub async fn relink_recent(app: App<'_>, old_pdf: String, new_pdf: String, untranslated: bool) -> Result<Relink, String> {
    app.relink_recent(old_pdf, new_pdf, untranslated).await
}

#[tauri::command]
pub async fn set_last_page(app: App<'_>, pdf: String, page: u32) -> Result<bool, String> {
    app.set_last_page(pdf, page).await
}

#[tauri::command]
pub async fn remove_recent(app: App<'_>, pdf: String) -> Result<(), String> {
    app.remove_recent(pdf).await
}

#[tauri::command]
pub async fn list_all_notes(app: App<'_>) -> Result<Vec<DocNotes>, String> {
    app.list_all_notes().await
}

#[tauri::command]
pub async fn search_library(app: App<'_>, query: String, limit: usize) -> Result<Vec<SearchHit>, String> {
    app.search_library(query, limit).await
}

#[tauri::command]
pub async fn list_run_stats(app: App<'_>) -> Result<RunStats, String> {
    app.list_run_stats().await
}

// ---------- Translating ----------

#[tauri::command]
pub async fn core_info(core_path: Option<String>) -> Result<CoreInfo, String> {
    translate::core_info(core_path).await
}

#[tauri::command]
pub async fn start_translate(handle: AppHandle, app: App<'_>, job_id: String, input: String, options: TranslateOptions) -> Result<(), String> {
    app.start_translate(TauriEvents(handle), job_id, input, options).await
}

#[tauri::command]
pub fn cancel_translate(app: App<'_>, job_id: String) -> Result<(), String> {
    app.cancel_translate(&job_id)
}

// ---------- Models, keys and accounts ----------

#[tauri::command]
pub async fn check_env_file(app: App<'_>, env_file: Option<String>, model: Option<String>, core_path: Option<String>) -> Result<EnvCheck, String> {
    app.check_env_file(env_file, model, core_path).await
}

#[tauri::command]
pub fn model_config_path(app: App<'_>) -> ConfigPath {
    app.model_config_path()
}

#[tauri::command]
pub async fn save_model_config(app: App<'_>, request: SaveRequest) -> Result<SavedConfig, String> {
    app.save_model_config(request).await
}

#[tauri::command]
pub async fn clear_model_key(app: App<'_>, key_var: String) -> Result<SavedConfig, String> {
    app.clear_model_key(key_var).await
}

#[tauri::command]
pub async fn fetch_catalog(app: App<'_>, request: CatalogRequest) -> Result<Value, String> {
    app.fetch_catalog(request).await
}

#[tauri::command]
pub async fn list_accounts() -> Result<Vec<AccountState>, String> {
    accounts::list_accounts().await
}

/// Returns when the sign-in is over; meanwhile its steps go to `on_event`.
#[tauri::command]
pub async fn account_sign_in(app: App<'_>, account: String, on_event: Channel<SignInEvent>) -> Result<(), SignInFailure> {
    app.account_sign_in(account, |event| {
        let _ = on_event.send(event); // fails only when the webview is gone
    })
    .await
}

#[tauri::command]
pub fn account_paste_address(app: App<'_>, address: String) -> Result<(), String> {
    app.account_paste_address(&address)
}

#[tauri::command]
pub async fn account_cancel_sign_in(app: App<'_>) -> Result<(), String> {
    app.account_cancel_sign_in().await;
    Ok(())
}

#[tauri::command]
pub async fn account_sign_out(app: App<'_>, account: String) -> Result<(), String> {
    app.account_sign_out(account).await
}

#[tauri::command]
pub async fn check_connection(env_file: Option<String>, model: Option<String>, core_path: Option<String>) -> Result<Value, String> {
    onboarding::check_connection(env_file, model, core_path).await
}

#[tauri::command]
pub fn sample_pdf(app: App<'_>) -> Result<String, String> {
    app.sample_pdf()
}

// ---------- Assistant ----------

#[tauri::command]
pub async fn assist_configure(app: App<'_>, config: AssistConfig) -> Result<(), String> {
    app.assist_configure(config).await
}

#[tauri::command]
pub async fn assist_ask(app: App<'_>, id: String, request: AskRequest) -> Result<(), String> {
    app.assist_ask(id, request).await
}

#[tauri::command]
pub async fn assist_cancel(app: App<'_>, id: String) -> Result<(), String> {
    app.assist_cancel(&id).await
}

// ---------- Files next to a translation ----------

#[tauri::command]
pub async fn load_notes(app: App<'_>, out_dir: String) -> Result<InFileOrder<NotesFile>, String> {
    app.load_notes(out_dir).await
}

#[tauri::command]
pub async fn save_notes(app: App<'_>, out_dir: String, notes: NotesFile) -> Result<(), String> {
    app.save_notes(out_dir, notes).await
}

#[tauri::command]
pub async fn load_chat(app: App<'_>, out_dir: String) -> Result<InFileOrder<ChatFile>, String> {
    app.load_chat(out_dir).await
}

#[tauri::command]
pub async fn save_chat(app: App<'_>, out_dir: String, chat: ChatFile) -> Result<(), String> {
    app.save_chat(out_dir, chat).await
}

#[tauri::command]
pub async fn load_overrides(app: App<'_>, out_dir: String) -> Result<InFileOrder<OverridesFile>, String> {
    app.load_overrides(out_dir).await
}

#[tauri::command]
pub async fn save_overrides(app: App<'_>, out_dir: String, overrides: OverridesFile) -> Result<(), String> {
    app.save_overrides(out_dir, overrides).await
}

#[tauri::command]
pub async fn load_user_glossary(app: App<'_>, out_dir: String) -> Result<Vec<UserTerm>, String> {
    app.load_user_glossary(out_dir).await
}

#[tauri::command]
pub async fn save_user_glossary(app: App<'_>, out_dir: String, terms: Vec<UserTerm>) -> Result<(), String> {
    app.save_user_glossary(out_dir, terms).await
}

#[tauri::command]
pub async fn load_paragraph_map(app: App<'_>, out_dir: String) -> Result<Option<Value>, String> {
    app.load_paragraph_map(out_dir).await
}

#[tauri::command]
pub async fn load_rebuild_baseline(app: App<'_>, out_dir: String) -> Result<RebuildBaseline, String> {
    app.load_rebuild_baseline(out_dir).await
}

#[tauri::command]
pub async fn load_review(app: App<'_>, out_dir: String) -> Result<Vec<ReviewEntry>, String> {
    app.load_review(out_dir).await
}

#[tauri::command]
pub async fn save_translation_copy(app: App<'_>, out_dir: String, dest: String) -> Result<String, String> {
    app.save_translation_copy(out_dir, dest).await
}

#[tauri::command]
pub async fn save_glossary_csv(app: App<'_>, out_dir: String, dest: String, csv: String) -> Result<String, String> {
    app.save_glossary_csv(out_dir, dest, csv).await
}

#[tauri::command]
pub async fn export_notes(app: App<'_>, pdf: String, out_dir: String, side: Side, out_path: String, core_path: Option<String>) -> Result<ExportReport, String> {
    app.export_notes(pdf, out_dir, side, out_path, core_path).await
}

/// Opens the file just exported: on macOS with Preview, on Windows with the default PDF viewer.
#[tauri::command]
pub fn open_exported(app: App<'_>, path: String) -> Result<(), String> {
    let file = app.exported_file(&path)?;
    let viewer = cfg!(target_os = "macos").then_some("Preview");
    tauri_plugin_opener::open_path(&file, viewer).map_err(|e| format!("Không mở được file PDF đã xuất: {e}"))
}
