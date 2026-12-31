//! Translations that wait, work and ended: runs them one after the other, and keeps the library up to date.

pub mod errors;
pub mod jobs;
pub mod progress;
pub mod screen;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use desktop_core::recents::{RecentEntry, RecentStatus, now_iso};
use desktop_core::settings;
use desktop_core::sidecar_files::DocRun;
use desktop_core::translate::{self, EventSink, TranslateOptions, expected_out_dir};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, EventEmitter, Global, SharedString, Task};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::page_set::PageSet;
use crate::state::AppState;
use jobs::{Added, Job, Jobs, Kind, Order, Phase};

/// What the core says while it works.
type Word = (&'static str, Value);

#[derive(Clone)]
struct Sink(mpsc::UnboundedSender<Word>);

impl EventSink for Sink {
    fn send(&self, channel: &'static str, payload: Value) {
        let _ = self.0.send((channel, payload));
    }
}

#[derive(Clone, Debug)]
pub enum QueueEvent {
    /// A job is done, failed or was stopped. One that is done has left the queue.
    Ended(Box<Job>),
}

pub struct Queue {
    state: Entity<AppState>,
    jobs: Jobs,
    /// The run logs of the library: what estimates and statistics are made of.
    runs: Arc<Vec<DocRun>>,
    sink: Sink,
    words: mpsc::UnboundedReceiver<Word>,
    reading_runs: Task<()>,
}

impl EventEmitter<QueueEvent> for Queue {}

struct GlobalQueue(Entity<Queue>);

impl Global for GlobalQueue {}

/// Letters, digits and `-`, never twice the same.
fn new_id() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    format!("j{time:x}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

impl Queue {
    /// Makes the one queue of the app, after its state.
    pub fn init(cx: &mut App) {
        let state = AppState::global(cx);
        let (sink, words) = mpsc::unbounded_channel();
        let queue = cx.new(|cx| {
            let mut queue = Self { state, jobs: Jobs::default(), runs: Arc::default(), sink: Sink(sink), words, reading_runs: Task::ready(()) };
            queue.listen(cx);
            queue
        });
        cx.set_global(GlobalQueue(queue));
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalQueue>().0.clone()
    }

    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    pub fn runs(&self) -> &Arc<Vec<DocRun>> {
        &self.runs
    }

    /// Reads the run logs again.
    pub fn read_runs(&mut self, cx: &mut Context<Self>) {
        let backend = self.state.read(cx).backend().clone();
        let reading = self.state.read(cx).run(async move { backend.list_run_stats().await });
        self.reading_runs = cx.spawn(async move |this, cx| match reading.await {
            Ok(stats) => {
                let _ = this.update(cx, |this, cx| {
                    this.runs = Arc::new(stats.runs);
                    cx.notify();
                });
            }
            Err(why) => eprintln!("cannot read the run logs: {why}"),
        });
    }

    /// Tests ask for what the core said with `hear`: their scheduler does not accept being woken by another thread.
    fn listen(&mut self, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let (_, none) = mpsc::unbounded_channel();
        let mut words = std::mem::replace(&mut self.words, none);
        cx.spawn(async move |this, cx| {
            while let Some(first) = words.recv().await {
                let mut said = vec![first];
                while let Ok(word) = words.try_recv() {
                    said.push(word);
                }
                let _ = this.update(cx, |this, cx| said.into_iter().for_each(|word| this.told(word, cx)));
            }
        })
        .detach();
    }

    #[cfg(test)]
    pub fn hear(&mut self, cx: &mut Context<Self>) {
        while let Ok(word) = self.words.try_recv() {
            self.told(word, cx);
        }
    }

    fn told(&mut self, (channel, payload): Word, cx: &mut Context<Self>) {
        let Some(id) = payload["job_id"].as_str() else { return };
        match channel {
            translate::EVENT_CHANNEL => self.jobs.event(id, &payload["event"], Instant::now()),
            translate::STDERR_CHANNEL => self.jobs.log(id, payload["line"].as_str().unwrap_or_default().into()),
            _ => {
                let code = payload["code"].as_i64().and_then(|code| i32::try_from(code).ok());
                self.jobs.exited(id, code, payload["cancelled"] == true);
                self.ended(id, cx);
            }
        }
        cx.notify();
    }

    /// Starts the next job when none works.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(job) = self.jobs.next().cloned() else { return };
        self.jobs.starting(&job.id, Instant::now());
        let state = self.state.read(cx);
        let backend = state.backend().clone();
        let (settings, managed) = (state.settings().clone(), backend.model_config_path().path);
        let order = job.order;
        let model = order.options.model.clone();
        let own_folder = expected_out_dir(&order.pdf, None).is_some_and(|dir| dir.to_string_lossy() == order.out_dir);
        let options = TranslateOptions {
            env_file: state.env_file(),
            model: model.clone(),
            pages: order.pages,
            no_review: !order.options.review,
            ignore_cache: order.options.ignore_cache,
            out: (job.kind != Kind::Translate || !own_folder).then_some(order.out_dir),
            core_path: settings.core_path.clone(),
            rebuild: job.kind == Kind::Rebuild,
            append: job.kind == Kind::Append,
            retranslate: order.options.again.map(|again| again.code().to_owned()).filter(|_| job.kind == Kind::Append),
            source_lang: order.options.lang.map(|lang| lang.code().to_owned()),
        };
        let (id, sink) = (job.id.clone(), self.sink.clone());
        // The core reads the edits when it starts, so they are written first.
        let starting = state.run_after_saves(async move {
            // The settings may have moved on since the job was added, and the key may be gone.
            let settings = settings::Settings { model: model.unwrap_or(settings.model), ..settings };
            let asked = settings::model_arg(&settings.model).map(str::to_owned);
            let check = backend.check_env_file(options.env_file.clone(), asked, options.core_path.clone()).await?;
            if let Some(why) = settings::translate_blocker(&settings, Some(&check), &managed, None) {
                return Err(why);
            }
            backend.start_translate(sink, id, order.pdf, options).await
        });
        let id = job.id;
        cx.spawn(async move |this, cx| {
            let started = starting.await;
            let _ = this.update(cx, |this, cx| {
                match started {
                    Ok(()) => {
                        this.jobs.started(&id);
                        // Stopped while there was no process to stop yet.
                        if this.jobs.get(&id).is_some_and(|job| job.phase == Phase::Cancelling) {
                            this.stop_core(&id, cx);
                        }
                    }
                    Err(why) => {
                        this.jobs.start_failed(&id, why);
                        this.ended(&id, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Tells the library and the screens about a job that ended, and goes on with the next.
    fn ended(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(job) = self.jobs.get(id).filter(|job| job.phase.is_finished()).cloned() else { return };
        if matches!(job.phase, Phase::Done(_)) {
            self.jobs.remove(id);
        }
        let backend = self.state.read(cx).backend().clone();
        let (pdf, phase, kind) = (job.order.pdf.clone(), job.phase.clone(), job.kind);
        let telling = self.state.read(cx).run(async move {
            let entry = match phase {
                Phase::Done(result) => RecentEntry::translated(&pdf, &result),
                // A translation that is there stays as good as it was.
                Phase::Failed(_) if kind == Kind::Translate => {
                    let known = backend.list_recents().await?.into_iter().map(|view| view.entry).find(|entry| entry.pdf == pdf);
                    let first = known.as_ref().is_none_or(|entry| entry.status == RecentStatus::New);
                    RecentEntry::untranslated(&pdf, known).filter(|_| first).map(|entry| RecentEntry { status: RecentStatus::Error, date: now_iso(), ..entry })
                }
                _ => None,
            };
            match entry {
                Some(entry) => backend.add_recent(entry).await,
                None => Ok(()),
            }
        });
        cx.spawn(async move |this, cx| {
            if let Err(why) = telling.await {
                eprintln!("cannot write the library: {why}");
            }
            let _ = this.update(cx, |this, cx| {
                this.read_runs(cx);
                cx.emit(QueueEvent::Ended(Box::new(job)));
            });
        })
        .detach();
        self.go_on(cx);
    }

    /// Translates a document for the first time, or all of it again. Gives what to tell the user.
    pub fn translate(&mut self, order: Order, cx: &mut Context<Self>) -> SharedString {
        let busy = self.jobs.active().is_some();
        if !self.jobs.translate(new_id(), order) {
            return "File này đã có trong hàng đợi.".into();
        }
        self.go_on(cx);
        if busy { "Đã thêm vào hàng đợi. Bài này tự chạy khi bài đang dịch xong." } else { "Đang dịch. Bạn đọc được bản gốc trong lúc chờ." }.into()
    }

    /// Translates pages into the translation that is there or on its way.
    pub fn add_pages(&mut self, order: Order, cx: &mut Context<Self>) -> SharedString {
        let busy = self.jobs.active().is_some();
        let added = self.jobs.append(new_id(), order);
        self.go_on(cx);
        match (added, busy) {
            (Added::Joined, _) => "Đã thêm vào lần dịch đang chờ.",
            (Added::New, true) => "Đã thêm vào hàng đợi. Các trang này tự chạy khi lần dịch hiện tại xong.",
            (Added::New, false) => "Đang dịch các trang đã chọn.",
        }
        .into()
    }

    /// Makes the PDF again with the edits, before other documents.
    pub fn rebuild(&mut self, order: Order, cx: &mut Context<Self>) -> Option<SharedString> {
        let own = self.jobs.pending(&order.pdf).next().map(|job| job.kind);
        let busy = self.jobs.active().is_some();
        if !self.jobs.rebuild(new_id(), order) {
            return None; // the job that is there applies the edits as well
        }
        self.go_on(cx);
        let text = match own {
            Some(Kind::Rebuild) => "Đã lưu chỗ sửa. PDF được dựng lại thêm một lần ngay sau lần đang chạy.",
            Some(_) => "Đã xếp lần dựng lại sau lần dịch thêm; nó chạy khi lần dịch thêm xong.",
            None if busy => "Đã xếp lần dựng lại lên đầu hàng đợi; nó chạy ngay khi file đang dịch xong.",
            None => return None,
        };
        Some(text.into())
    }

    pub fn retry(&mut self, id: &str, model: Option<&str>, cx: &mut Context<Self>) {
        self.jobs.retry(id, new_id(), model);
        self.go_on(cx);
    }

    /// Stops the job that works. It keeps what it translated.
    pub fn stop(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.jobs.cancelling(id) {
            self.stop_core(id, cx);
            cx.notify();
        }
    }

    fn stop_core(&self, id: &str, cx: &App) {
        if let Err(why) = self.state.read(cx).backend().cancel_translate(id) {
            eprintln!("cannot stop the core: {why}");
        }
    }

    /// Takes out a job that waits or ended, with what `restore` needs.
    pub fn remove(&mut self, id: &str, cx: &mut Context<Self>) -> Option<(usize, Job)> {
        cx.notify();
        self.jobs.remove(id)
    }

    pub fn restore(&mut self, removed: (usize, Job), cx: &mut Context<Self>) -> bool {
        let restored = self.jobs.restore(removed);
        self.go_on(cx);
        restored
    }

    /// The pages of a document that wait or are being translated.
    pub fn pages_of(&self, pdf: &str, pages: usize) -> PageSet {
        let specs = self.jobs.pending(pdf).filter_map(|job| job.order.pages.as_deref());
        specs.filter_map(|spec| PageSet::parse(spec, pages)).fold(PageSet::default(), |all, set| all.union(&set))
    }
}
