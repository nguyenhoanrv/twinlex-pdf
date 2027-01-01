//! New versions of the app. Nothing is downloaded, and the app is never started again, before the user presses a button for it. What was
//! downloaded stays when the app quits. The app does not go away while something is being translated.

pub mod dialog;
pub mod install;
mod memory;
pub mod package;
pub mod words;

pub use memory::{Memory, Pending};

use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, EventEmitter, Global, SharedString, Subscription, Task};
use semver::Version;

use crate::inbox::Inbox;
use crate::queue::Queue;
use crate::state::AppState;
use install::Kind;
use package::{NO_PACKAGE, Release, Source};
use words::percent;

const FIRST_LOOK: Duration = Duration::from_secs(5);
const NEXT_LOOK: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Look,
    Download,
    Install,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Idle,
    Looking,
    UpToDate,
    /// Why this install gets no updates by itself.
    Unsupported(&'static str),
    Available(Release),
    Downloading { release: Release, done: u64, total: Option<u64> },
    Ready(Release),
    Installing(Release),
    /// `release` is there when the failed step was about one.
    Failed { step: Step, why: SharedString, release: Option<Release> },
}

/// What the user should hear while the dialog is closed.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Available(Version),
    Ready(Version),
    Failed(&'static str),
    /// The first start after an update.
    Updated { version: String, notes: Option<String>, doc: Option<String> },
    /// The app started again and is still the old one.
    Incomplete { version: String, doc: Option<String> },
    /// Someone asked, and the answer is in the dialog.
    Show,
}

pub struct Updates {
    state: Entity<AppState>,
    source: Source,
    kind: Kind,
    current: Version,
    memory: Memory,
    stage: Stage,
    /// The dialog is open: it says what there is to say.
    pub(super) watched: bool,
    /// The document that is open: it opens again after an update.
    doc: Option<String>,
    told_ready: bool,
    /// The new version is in place; only starting it again is left.
    installed: bool,
    progress: Inbox<(u64, Option<u64>)>,
    look: Task<()>,
    work: Task<()>,
    _watch: Task<()>,
    _queue: Subscription,
}

struct GlobalUpdates(Entity<Updates>);

impl Global for GlobalUpdates {}

impl EventEmitter<News> for Updates {}

impl Updates {
    pub fn init(source: Source, kind: Kind, memory: Memory, cx: &mut App) {
        let updates = cx.new(|cx| {
            let mut progress = Inbox::default();
            progress.deliver(cx, Self::came);
            Self {
                state: AppState::global(cx),
                source,
                kind,
                current: Version::parse(env!("CARGO_PKG_VERSION")).expect("the version of the crate"),
                memory,
                stage: Stage::Idle,
                watched: false,
                doc: None,
                told_ready: false,
                installed: false,
                progress,
                look: Task::ready(()),
                work: Task::ready(()),
                _watch: Task::ready(()),
                // Ready was not told while something was being translated.
                _queue: cx.observe(&Queue::global(cx), |this, _, cx| this.tell_ready(cx)),
            }
        });
        cx.set_global(GlobalUpdates(updates));
    }

    /// For the app as it was installed.
    pub fn init_here(cx: &mut App) {
        let kind = Kind::of_this_app();
        let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join(crate::APP_ID).join("update");
        #[allow(unused_mut)]
        let mut source = Source { list: package::LIST.into(), key: package::KEY.into(), target: kind.target().unwrap_or_default(), dir, allow_http: false };
        // A development build can be tried with a server of its own.
        #[cfg(debug_assertions)]
        if let (Ok(list), Ok(key)) = (std::env::var("TWINLEX_UPDATE_LIST"), std::env::var("TWINLEX_UPDATE_KEY")) {
            (source.list, source.key, source.allow_http) = (list, key, true);
        }
        let memory = Memory(AppState::global(cx).read(cx).data_dir().join("update.json"));
        Self::init(source, kind, memory, cx);
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalUpdates>().0.clone()
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn current(&self) -> &Version {
        &self.current
    }

    pub fn set_document(&mut self, doc: Option<String>) {
        self.doc = doc;
    }

    pub fn needs_password(&self) -> bool {
        self.kind == Kind::Deb
    }

    /// Looks for new versions by itself from now on, and says how the last update went.
    pub fn watch(&mut self, cx: &mut Context<Self>) {
        if let Some(Pending { from, version, notes, doc }) = self.memory.take() {
            let current = self.current.to_string();
            if version == current {
                cx.emit(News::Updated { version, notes, doc });
            } else if from == current {
                cx.emit(News::Incomplete { version, doc });
            }
        }
        self._watch = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_LOOK).await;
            while this.update(cx, |this, cx| this.look(true, cx)).is_ok() {
                cx.background_executor().timer(NEXT_LOOK).await;
            }
        });
    }

    fn set(&mut self, stage: Stage, cx: &mut Context<Self>) {
        self.stage = stage;
        cx.notify();
    }

    /// The package must not be exchanged for that of another version now.
    fn holds_package(&self) -> bool {
        matches!(self.stage, Stage::Downloading { .. } | Stage::Ready(_) | Stage::Installing(_) | Stage::Failed { step: Step::Install, .. })
    }

    /// `quiet`: nobody asked for it, so only good news are told.
    pub fn look(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if self.holds_package() {
            if !quiet {
                cx.emit(News::Show);
            }
            return;
        }
        // What the user looks at, or has to deal with, stays.
        if quiet && (self.watched || matches!(self.stage, Stage::Looking | Stage::Failed { step: Step::Download, .. })) {
            return;
        }
        let why = match self.kind {
            Kind::ByHand => Some(words::BY_HAND),
            Kind::Misplaced => Some(words::MISPLACED),
            _ => None,
        };
        if let Some(why) = why {
            if !quiet {
                self.set(Stage::Unsupported(why), cx);
            }
            return;
        }
        let before = self.stage.clone();
        if !quiet {
            self.set(Stage::Looking, cx);
        }
        let (source, current) = (self.source.clone(), self.current.clone());
        let looking = self.state.read(cx).run(async move {
            let Some(release) = source.look(&current).await? else {
                let _ = source.forget();
                return Ok(None);
            };
            let asked = release.clone();
            let kept = tokio::task::spawn_blocking(move || source.kept(&asked).is_some()).await.unwrap_or_default();
            Ok(Some((release, kept)))
        });
        self.look = cx.spawn(async move |this, cx| {
            let found = looking.await;
            let _ = this.update(cx, |this, cx| {
                // The download of a version known before was started meanwhile.
                if !this.holds_package() {
                    this.found(found, before, quiet, cx);
                }
            });
        });
    }

    fn found(&mut self, found: Result<Option<(Release, bool)>, String>, before: Stage, quiet: bool, cx: &mut Context<Self>) {
        match found {
            Ok(None) => self.set(Stage::UpToDate, cx),
            Ok(Some((release, true))) => {
                self.told_ready = false;
                self.set(Stage::Ready(release), cx);
                if quiet { self.tell_ready(cx) } else { cx.emit(News::Show) }
            }
            Ok(Some((release, false))) => {
                let version = release.version.clone();
                self.set(Stage::Available(release), cx);
                if !quiet {
                    cx.emit(News::Show);
                } else if self.memory.announced().as_deref() != Some(version.to_string().as_str()) {
                    // Once for a version; the button stays.
                    self.memory.announce(&version.to_string());
                    cx.emit(News::Available(version));
                }
            }
            Err(why) if quiet => {
                eprintln!("cannot look for a new version: {why}");
                self.set(before, cx);
            }
            Err(why) if why.starts_with(NO_PACKAGE) => self.set(Stage::Unsupported(words::BY_HAND), cx),
            Err(why) => self.set(Stage::Failed { step: Step::Look, why: why.into(), release: None }, cx),
        }
    }

    /// The version that is there to get, or whose download failed.
    fn release(&self) -> Option<Release> {
        match &self.stage {
            Stage::Available(release) | Stage::Ready(release) | Stage::Failed { release: Some(release), .. } => Some(release.clone()),
            _ => None,
        }
    }

    pub fn download(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.release().filter(|_| !self.holds_package()) else { return };
        self.told_ready = false;
        self.set(Stage::Downloading { release: release.clone(), done: 0, total: release.size }, cx);
        let (source, sender, asked) = (self.source.clone(), self.progress.sender(), release.clone());
        let downloading = self.state.read(cx).run(async move {
            let mut shown = None;
            let told = move |done, total| {
                // Thousands of pieces come: only what changes what is shown is passed on.
                let step = Some(percent(done, total).unwrap_or(done >> 20));
                if shown != step {
                    shown = step;
                    let _ = sender.send((done, total));
                }
            };
            source.download(&asked, told).await
        });
        self.work = cx.spawn(async move |this, cx| {
            let downloaded = downloading.await;
            let _ = this.update(cx, |this, cx| match downloaded {
                Ok(()) => {
                    this.set(Stage::Ready(release), cx);
                    this.tell_ready(cx);
                }
                Err(why) => {
                    if !this.watched {
                        cx.emit(News::Failed(words::plain(&why)));
                    }
                    this.set(Stage::Failed { step: Step::Download, why: why.into(), release: Some(release) }, cx);
                }
            });
        });
    }

    fn came(&mut self, (now, whole): (u64, Option<u64>), cx: &mut Context<Self>) {
        if let Stage::Downloading { done, total, .. } = &mut self.stage {
            (*done, *total) = (now, whole);
            cx.notify();
        }
    }

    pub fn is_busy(&self, cx: &App) -> bool {
        let jobs = Queue::global(cx).read(cx).jobs();
        jobs.active().is_some() || jobs.waiting().next().is_some()
    }

    /// Once, and not in the middle of a translation.
    fn tell_ready(&mut self, cx: &mut Context<Self>) {
        let Stage::Ready(release) = &self.stage else { return };
        if self.told_ready || self.is_busy(cx) {
            return;
        }
        self.told_ready = true;
        if !self.watched {
            cx.emit(News::Ready(release.version.clone()));
        }
    }

    /// Installs what was downloaded and starts the app again, with the same document open.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        let release = match &self.stage {
            Stage::Ready(release) | Stage::Failed { step: Step::Install, release: Some(release), .. } => release.clone(),
            _ => return,
        };
        cx.emit(News::Show);
        if self.is_busy(cx) {
            return;
        }
        if self.installed {
            self.start_again(cx);
            return;
        }
        self.set(Stage::Installing(release.clone()), cx);
        let pending = Pending { from: self.current.to_string(), version: release.version.to_string(), notes: release.notes.clone(), doc: self.doc.clone() };
        let (source, kind, memory, asked) = (self.source.clone(), self.kind.clone(), self.memory.clone(), release.clone());
        // On the same threads as everything that is written, after all of it.
        let installing = self.state.read(cx).run_after_saves(async move {
            let install = move || {
                let Some(package) = source.kept(&asked) else { return Ok(Err("the package is gone".to_owned())) };
                memory.begin(&pending);
                if let Err(why) = kind.install(&package, &source.dir) {
                    memory.take();
                    return Err(why);
                }
                // The setup program runs from there; the next look for a version clears it.
                if kind != Kind::Setup {
                    let _ = source.forget();
                }
                Ok(Ok(()))
            };
            tokio::task::spawn_blocking(install).await.map_err(|error| error.to_string())?
        });
        self.work = cx.spawn(async move |this, cx| {
            let installed = installing.await;
            let _ = this.update(cx, |this, cx| {
                let (step, why) = match installed {
                    Ok(Ok(())) => {
                        this.installed = true;
                        this.start_again(cx);
                        return;
                    }
                    // Trying to install again cannot work: it has to be downloaded.
                    Ok(Err(why)) => (Step::Download, why),
                    Err(why) => (Step::Install, why),
                };
                this.set(Stage::Failed { step, why: why.into(), release: Some(release) }, cx);
            });
        });
    }

    fn start_again(&self, cx: &mut Context<Self>) {
        if self.kind == Kind::Setup {
            cx.defer(|cx| cx.quit());
            return;
        }
        if let Some(path) = self.kind.starts() {
            cx.set_restart_path(path);
        }
        cx.defer(|cx| cx.restart());
    }

    /// Does again what failed.
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Failed { step: Step::Look, .. } => self.look(false, cx),
            Stage::Failed { step: Step::Download, .. } => self.download(cx),
            Stage::Failed { step: Step::Install, .. } => self.restart(cx),
            _ => {}
        }
    }

    /// Looks elsewhere, and installs something else: for trying it out.
    pub fn use_source(&mut self, source: Source, kind: Kind) {
        (self.source, self.kind, self.stage) = (source, kind, Stage::Idle);
    }

    #[cfg(test)]
    pub fn hear(&mut self, cx: &mut Context<Self>) {
        for word in self.progress.hear() {
            self.came(word, cx);
        }
    }
}
