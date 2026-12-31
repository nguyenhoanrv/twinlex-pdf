//! What one running app holds: where its files are, the job slot, the assistant and what it has seen in this session.

use crate::accounts::{self, SignIns};
use crate::assist::{self, AssistHost};
use crate::export_notes::ExportedFiles;
use crate::library_search::SearchCache;
use crate::provider_table::ProviderTable;
use crate::recents::SourcePdfs;
use crate::sidecar_files::{KnownDirs, RunStatsCache};
use crate::translate::{self, JobState};
use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) const SECRETS_DIR: &str = "secrets";

/// The app's own directories, each ending in the app's identifier: the places Tauri gives an app with that identifier, which hold the
/// data of every installed version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    /// The library (`recents.json`) and the settings.
    pub data: PathBuf,
    /// Data that stays on this machine (Windows: not roaming).
    pub local_data: PathBuf,
    pub config: PathBuf,
}

impl AppDirs {
    pub fn of(identifier: &str) -> Result<AppDirs, String> {
        let own = |base: Option<PathBuf>| base.map(|dir| dir.join(identifier)).ok_or("Không tìm thấy thư mục dữ liệu của người dùng.");
        Ok(AppDirs { data: own(dirs::data_dir())?, local_data: own(dirs::data_local_dir())?, config: own(dirs::config_dir())? })
    }

    pub fn recents_file(&self) -> PathBuf {
        self.data.join("recents.json")
    }

    /// Where the managed key file and the account tokens live: the config directory on macOS and Linux, the local (not roaming) data
    /// directory on Windows.
    pub fn secrets(&self) -> PathBuf {
        if cfg!(windows) { &self.local_data } else { &self.config }.join(SECRETS_DIR)
    }
}

/// Cheap to clone; every clone is the same app.
#[derive(Clone)]
pub struct Backend(Arc<State>);

pub struct State {
    pub dirs: AppDirs,
    pub(crate) jobs: JobState,
    pub(crate) known: KnownDirs,
    pub(crate) sources: SourcePdfs,
    pub(crate) run_stats: RunStatsCache,
    pub(crate) exported: ExportedFiles,
    pub(crate) search: SearchCache,
    pub(crate) sign_ins: SignIns,
    pub(crate) providers: ProviderTable,
    pub(crate) assist: AssistHost,
}

impl Deref for Backend {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

impl Backend {
    /// `assist` receives the assistant's events. The token file becomes the one of `dirs` for every core this process starts.
    pub fn new(dirs: AppDirs, assist: Arc<dyn assist::Sink>) -> Backend {
        accounts::set_accounts_file(dirs.secrets().join(accounts::ACCOUNTS_FILE));
        Backend(Arc::new(State {
            dirs,
            jobs: JobState::default(),
            known: KnownDirs::default(),
            sources: SourcePdfs::default(),
            run_stats: RunStatsCache::default(),
            exported: ExportedFiles::default(),
            search: SearchCache::default(),
            sign_ins: SignIns::default(),
            providers: ProviderTable::default(),
            assist: AssistHost::new(assist),
        }))
    }

    /// Called when the app quits: leaves no translation and no assistant process behind.
    pub fn shutdown(&self) {
        translate::shutdown(&self.jobs);
        self.assist.shutdown();
    }
}

/// Disk work runs on a background thread: a network drive or a sleeping external drive does not freeze the window.
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|e| e.to_string())?
}
