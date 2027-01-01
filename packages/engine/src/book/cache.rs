//! The indexes of the books open in one process.
//!
//! Questions about the same book share one build. It stops before its next batch when nobody waits for it any more; its entry stays until it
//! has really stopped, so that a new question waits for that instead of starting a second build beside it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use tokio::sync::{OnceCell, watch};
use tokio::time::Instant;

use super::index::BookIndex;
use super::store::{self, Work};
use super::{BookError, Progress, Stage};
use crate::cancel::CancellationToken;
use crate::embed_model::{self, EmbedError, Embedder};
use crate::out_dir::RESULT_FILE;
use crate::panics::caught;
use crate::paragraphs;

/// Someone who waits hears of the progress at least this often: the app takes a long silence for a process that hangs.
const HEARTBEAT: Duration = if cfg!(test) { Duration::from_millis(50) } else { Duration::from_secs(10) };
const MAX_BOOKS: usize = 8;

type Report = Box<dyn FnMut(u64, u64) + Send>;
type Loading = Pin<Box<dyn Future<Output = Result<Arc<dyn Embedder>, EmbedError>> + Send>>;
/// Gets the embedding model, and reports the bytes that are downloaded.
pub type Loader = Box<dyn Fn(Report, CancellationToken) -> Loading + Send + Sync>;

/// When a file was changed, and its size.
type FileStamp = Option<(SystemTime, u64)>;

fn file_stamp(path: &Path) -> FileStamp {
    let found = std::fs::metadata(path).ok()?;
    Some((found.modified().ok()?, found.len()))
}

/// Tells whether an index in memory is still the current one: of the translation, and of the index's own files.
type Stamp = ([FileStamp; 2], FileStamp);

fn book_stamp(out_dir: &Path) -> [FileStamp; 2] {
    [RESULT_FILE, paragraphs::FILE_NAME].map(|file| file_stamp(&out_dir.join(file)))
}

fn index_stamp(out_dir: &Path) -> FileStamp {
    file_stamp(&out_dir.join(store::FOLDER).join(store::POINTER))
}

type Outcome = Result<Arc<BookIndex>, BookError>;

struct Job {
    cancel: CancellationToken,
    waiting: AtomicUsize,
    progress: watch::Sender<Progress>,
    outcome: watch::Sender<Option<Outcome>>,
}

/// Counts someone who waits for a job, for as long as it lives.
struct Waiting(Arc<Job>);

impl Waiting {
    fn new(job: &Arc<Job>) -> Self {
        job.waiting.fetch_add(1, Ordering::SeqCst);
        Self(job.clone())
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if self.0.waiting.fetch_sub(1, Ordering::SeqCst) == 1 && self.0.outcome.borrow().is_none() {
            self.0.cancel.cancel();
        }
    }
}

#[derive(Default)]
struct State {
    /// The one used last is at the end.
    books: Vec<(PathBuf, Stamp, Arc<BookIndex>)>,
    jobs: HashMap<PathBuf, Arc<Job>>,
}

struct Shared {
    loader: Loader,
    embedder: OnceCell<Arc<dyn Embedder>>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct BookIndexes(Arc<Shared>);

/// What a question finds.
enum Entry {
    Ready(Arc<BookIndex>),
    /// A build that was cancelled and has not stopped yet.
    Stopping(Arc<Job>),
    Building(Waiting),
}

impl BookIndexes {
    /// The embedding model is kept below `home`.
    pub fn new(home: PathBuf) -> Self {
        let home = Arc::new(home);
        Self::with_loader(Box::new(move |mut report, cancel| {
            let home = home.clone();
            Box::pin(async move { Ok(Arc::new(embed_model::load(&home, &mut *report, &cancel).await?) as Arc<dyn Embedder>) })
        }))
    }

    pub fn with_loader(loader: Loader) -> Self {
        Self(Arc::new(Shared { loader, embedder: OnceCell::new(), state: Mutex::default() }))
    }

    /// The index of the book `pdf` whose translation is in `out_dir`. `progress` gets every step of a build, and the last one again in
    /// between. Dropping the future takes this question out of the ones that wait.
    pub async fn get(&self, pdf: &Path, out_dir: &Path, progress: &watch::Sender<Progress>) -> Outcome {
        let key = dunce::canonicalize(out_dir).unwrap_or_else(|_| out_dir.to_owned());
        loop {
            match self.entry(&key, pdf, out_dir) {
                Entry::Ready(index) => return Ok(index),
                Entry::Building(waiting) => return wait(&waiting.0, progress).await,
                Entry::Stopping(job) => drop(job.outcome.subscribe().wait_for(Option::is_some).await),
            }
        }
    }

    fn entry(&self, key: &Path, pdf: &Path, out_dir: &Path) -> Entry {
        let mut state = self.0.state();
        if let Some(job) = state.jobs.get(key) {
            return if job.cancel.is_cancelled() { Entry::Stopping(job.clone()) } else { Entry::Building(Waiting::new(job)) };
        }
        let current = (book_stamp(out_dir), index_stamp(out_dir));
        if let Some(at) = state.books.iter().position(|(book, stamp, _)| book == key && *stamp == current) {
            let book = state.books.remove(at);
            let index = book.2.clone();
            state.books.push(book);
            return Entry::Ready(index);
        }
        let job = Arc::new(Job {
            cancel: CancellationToken::new(),
            waiting: AtomicUsize::new(0),
            progress: watch::channel(Progress::START).0,
            outcome: watch::channel(None).0,
        });
        state.jobs.insert(key.to_owned(), job.clone());
        let waiting = Waiting::new(&job);
        let (shared, key, pdf, out_dir) = (self.0.clone(), key.to_owned(), pdf.to_owned(), out_dir.to_owned());
        tokio::spawn(async move {
            let outcome = caught(shared.run(pdf, out_dir, &job)).await.unwrap_or_else(|e| Err(BookError::Internal(e.to_string())));
            shared.finish(key, &job, outcome);
        });
        Entry::Building(waiting)
    }

    /// Cancels every build, and waits until they have stopped.
    pub async fn stop(&self) {
        let jobs: Vec<_> = self.0.state().jobs.values().cloned().collect();
        jobs.iter().for_each(|job| job.cancel.cancel());
        for job in jobs {
            let _ = job.outcome.subscribe().wait_for(Option::is_some).await;
        }
    }

    #[cfg(test)]
    pub fn is_building(&self) -> bool {
        !self.0.state().jobs.is_empty()
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn run(&self, pdf: PathBuf, out_dir: PathBuf, job: &Arc<Job>) -> Result<(Stamp, BookIndex), BookError> {
        // Taken before anything is read, so that a translation that changes meanwhile is seen by the next question.
        let before = book_stamp(&out_dir);
        let load = || {
            let job = job.clone();
            let cancel = job.cancel.clone();
            let report = move |done, total| {
                job.progress.send_replace(Progress { stage: Stage::Download, done, total });
            };
            (self.loader)(Box::new(report), cancel)
        };
        let embedder = self.embedder.get_or_try_init(load).await?.clone();
        let job = job.clone();
        let build = move || {
            let report = |progress| {
                job.progress.send_replace(progress);
            };
            let work = Work { out_dir: &out_dir, embedder: &embedder, report: &report, cancel: &job.cancel };
            let index = store::ensure(&pdf, &work)?;
            Ok(((before, index_stamp(&out_dir)), index))
        };
        tokio::task::spawn_blocking(build).await.unwrap_or_else(|e| Err(BookError::Internal(e.to_string())))
    }

    fn finish(&self, key: PathBuf, job: &Job, outcome: Result<(Stamp, BookIndex), BookError>) {
        let mut state = self.state();
        state.jobs.remove(&key);
        let outcome = outcome.map(|(stamp, index)| {
            let index = Arc::new(index);
            state.books.retain(|(book, ..)| *book != key);
            state.books.push((key, stamp, index.clone()));
            if state.books.len() > MAX_BOOKS {
                state.books.remove(0);
            }
            index
        });
        drop(state);
        job.outcome.send_replace(Some(outcome));
    }
}

async fn wait(job: &Job, progress: &watch::Sender<Progress>) -> Outcome {
    let (mut outcome, mut steps) = (job.outcome.subscribe(), job.progress.subscribe());
    let mut beat = Instant::now() + HEARTBEAT;
    loop {
        tokio::select! {
            biased;
            done = outcome.wait_for(Option::is_some) => {
                if steps.has_changed().unwrap_or(false) {
                    progress.send_replace(*steps.borrow());
                }
                return done.ok().and_then(|outcome| outcome.clone()).expect("the job is alive, and has an outcome");
            }
            _ = steps.changed() => {}
            () = tokio::time::sleep_until(beat) => beat += HEARTBEAT,
        }
        progress.send_replace(*steps.borrow_and_update());
    }
}
