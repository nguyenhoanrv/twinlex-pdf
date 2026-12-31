//! What every screen shares: the backend, the settings, the translation core that was found.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use desktop_core::assist::{self, StateMsg};
use desktop_core::core_locator::CoreInfo;
use desktop_core::settings::{Settings, SettingsFile};
use desktop_core::{AppDirs, Backend, translate};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, EventEmitter, Global, SharedString, Task, Window};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::saver::Saver;
use crate::theme;

/// The translation core: everything but reading needs it.
#[derive(Clone, Debug)]
pub enum CoreStatus {
    Checking,
    Ready(CoreInfo),
    Missing(SharedString),
}

/// What the assistant's process sends.
#[derive(Debug)]
pub enum AssistMessage {
    Event(serde_json::Value),
    State(StateMsg),
}

#[derive(Clone, Debug)]
pub enum AppEvent {
    /// Something went wrong that no screen is waiting for.
    Failed(SharedString),
    /// The answer to the last search for the core.
    CoreChecked,
}

pub struct AppState {
    backend: Backend,
    /// Runs the backend's work, which is made for Tokio. Taken out when the app quits.
    runtime: Option<Runtime>,
    saver: Saver,
    /// Files that could not be written.
    unsaved: mpsc::UnboundedReceiver<String>,
    settings: SettingsFile,
    core: CoreStatus,
    core_check: Task<()>,
    reading: Option<ReadingPlace>,
}

/// The page being read that is not in the library yet.
struct ReadingPlace {
    pdf: String,
    /// From 1.
    page: u32,
    _write: Task<()>,
}

/// The page being read is written this long after it last changed: scrolling through a book writes once.
const WRITE_PAGE_AFTER: Duration = Duration::from_secs(1);

/// Quitting waits this long for files that cannot be written.
const WRITE_BEFORE_QUIT: Duration = Duration::from_secs(10);

struct GlobalState(Entity<AppState>);

impl Global for GlobalState {}

impl EventEmitter<AppEvent> for AppState {}

struct AssistSink(mpsc::UnboundedSender<AssistMessage>);

impl assist::Sink for AssistSink {
    fn event(&self, payload: serde_json::Value) {
        let _ = self.0.send(AssistMessage::Event(payload));
    }

    fn state(&self, state: StateMsg) {
        let _ = self.0.send(AssistMessage::State(state));
    }
}

impl AppState {
    /// Makes the one state of the app. Its files are in `dirs`. The core is not looked for until `check_core`.
    pub fn init(dirs: AppDirs, cx: &mut App) -> Result<()> {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().context("không tạo được luồng nền")?;
        let settings = SettingsFile::load(&dirs.data);
        theme::apply(settings.get().theme, cx);
        let (assist, _assist_messages) = mpsc::unbounded_channel();
        let (failures, unsaved) = mpsc::unbounded_channel();
        let state = cx.new(|_| AppState {
            backend: Backend::new(dirs, Arc::new(AssistSink(assist))),
            runtime: Some(runtime),
            saver: Saver::new(failures),
            unsaved,
            settings,
            core: CoreStatus::Checking,
            core_check: Task::ready(()),
            reading: None,
        });
        state.update(cx, |state, cx| {
            state.report_unsaved(cx);
            cx.on_app_quit(|state, _| {
                state.backend.shutdown();
                if let Some(runtime) = state.runtime.take() {
                    if let Some(place) = state.reading.take()
                        && let Err(why) = runtime.block_on(state.backend.set_last_page(place.pdf, place.page))
                    {
                        eprintln!("cannot write the page being read: {why}");
                    }
                    if runtime.block_on(async { tokio::time::timeout(WRITE_BEFORE_QUIT, state.saver.finish()).await }).is_err() {
                        eprintln!("quit before every file was written");
                    }
                    runtime.shutdown_background();
                }
                async {}
            })
            .detach();
        });
        cx.set_global(GlobalState(state));
        Ok(())
    }

    pub fn global(cx: &App) -> Entity<AppState> {
        cx.global::<GlobalState>().0.clone()
    }

    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    pub fn settings(&self) -> &Settings {
        self.settings.get()
    }

    pub fn core(&self) -> &CoreStatus {
        &self.core
    }

    /// Runs work of the backend on its own threads. The result comes back to whoever awaits it; the work goes on when nobody does.
    pub fn run<T, F>(&self, work: F) -> impl Future<Output = Result<T, String>> + use<T, F>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, String>> + Send + 'static,
    {
        let quitting = || Err("App đang thoát.".into());
        #[cfg(not(test))]
        {
            let running = self.runtime.as_ref().map(|runtime| runtime.spawn(work));
            async move {
                match running {
                    Some(running) => running.await.map_err(|error| error.to_string())?,
                    None => quitting(),
                }
            }
        }
        // GPUI's test scheduler does not accept being woken by a thread it does not know.
        #[cfg(test)]
        {
            let runtime = self.runtime.as_ref().map(|runtime| runtime.handle().clone());
            async move { runtime.map_or_else(quitting, |runtime| runtime.block_on(work)) }
        }
    }

    /// Like `run`, for reading files `save` writes: what waits is written first.
    pub fn run_after_saves<T, F>(&self, work: F) -> impl Future<Output = Result<T, String>> + use<T, F>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, String>> + Send + 'static,
    {
        let saver = self.saver.clone();
        self.run(async move {
            saver.finish().await;
            work.await
        })
    }

    /// Writes a file soon. A newer call with the same `key` replaces one that still waits. `failure` tells the user what could not be written.
    pub fn save<F>(&mut self, key: String, failure: &'static str, cx: &mut Context<Self>, write: impl Fn() -> F + Send + Sync + 'static)
    where
        F: Future<Output = Result<(), String>> + Send + 'static,
    {
        self.write(Some(key), failure, cx, write);
    }

    /// Changes a file soon, in turn with everything else that is written: `write` reads it first, and may run again when it fails.
    pub fn save_step<F>(&mut self, failure: &'static str, cx: &mut Context<Self>, write: impl Fn() -> F + Send + Sync + 'static)
    where
        F: Future<Output = Result<(), String>> + Send + 'static,
    {
        self.write(None, failure, cx, write);
    }

    fn write<F>(&mut self, key: Option<String>, failure: &'static str, cx: &mut Context<Self>, write: impl Fn() -> F + Send + Sync + 'static)
    where
        F: Future<Output = Result<(), String>> + Send + 'static,
    {
        let Some(runtime) = &self.runtime else { return };
        self.saver.save(runtime.handle(), key, failure, write);
        if cfg!(test) {
            runtime.block_on(self.saver.finish());
            while let Ok(why) = self.unsaved.try_recv() {
                cx.emit(AppEvent::Failed(why.into()));
            }
        }
    }

    /// Tells the user about files that could not be written, for as long as the app runs. Tests hear of them in `save`.
    fn report_unsaved(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let (_, none) = mpsc::unbounded_channel();
        let mut unsaved = std::mem::replace(&mut self.unsaved, none);
        cx.spawn(async move |this, cx| {
            while let Some(why) = unsaved.recv().await {
                let _ = this.update(cx, |_, cx| cx.emit(AppEvent::Failed(why.into())));
            }
        })
        .detach();
    }

    /// Changes the settings now and writes them.
    pub fn change_settings(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Settings)) {
        let before = self.settings.get().clone();
        if let Err(why) = self.settings.update(change) {
            cx.emit(AppEvent::Failed(format!("Không lưu được cài đặt: {why}").into()));
        }
        let after = self.settings.get();
        if after.theme != before.theme {
            theme::apply(after.theme, cx);
        }
        if after.core_path != before.core_path {
            self.check_core(cx);
        }
        cx.notify();
    }

    /// Remembers the page (from 1) a document is read at.
    pub fn read_page(&mut self, pdf: &str, page: u32, cx: &mut Context<Self>) {
        match &self.reading {
            Some(place) if place.pdf == pdf && place.page == page => return,
            Some(place) if place.pdf != pdf => self.write_page(cx),
            _ => {}
        }
        let write = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WRITE_PAGE_AFTER).await;
            let _ = this.update(cx, Self::write_page);
        });
        self.reading = Some(ReadingPlace { pdf: pdf.into(), page, _write: write });
    }

    /// Writes the page being read now.
    pub fn write_page(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.reading.take() else { return };
        let backend = self.backend.clone();
        let written = self.run(async move { backend.set_last_page(place.pdf, place.page).await });
        cx.spawn(async move |_, _| {
            if let Err(why) = written.await {
                eprintln!("cannot write the page being read: {why}");
            }
        })
        .detach();
        // The write that waited is this one.
        drop(place._write);
    }

    /// Looks for the core again. Only the last search counts.
    pub fn check_core(&mut self, cx: &mut Context<Self>) {
        self.core = CoreStatus::Checking;
        let found = self.run(translate::core_info(self.settings().core_path.clone()));
        self.core_check = cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                this.core = match found {
                    Ok(info) => CoreStatus::Ready(info),
                    Err(why) => CoreStatus::Missing(why.into()),
                };
                cx.emit(AppEvent::CoreChecked);
                cx.notify();
            });
        });
        cx.notify();
    }
}

/// Keeps the "follow the system" theme in step with the system.
pub fn follow_system_theme(window: &Window) -> gpui_kit::Subscription {
    window.observe_window_appearance(|_, cx| {
        let setting = AppState::global(cx).read(cx).settings().theme;
        theme::apply(setting, cx);
    })
}
