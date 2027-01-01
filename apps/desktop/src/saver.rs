//! Writes the user's files one after another, away from the UI thread. A file that changes again before it was written is written once, as it is
//! by then. What still waits when the app quits is written first.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};

/// Pauses before trying again: a drive may just be waking up.
const TRY_AGAIN_AFTER: [Duration; 3] = [Duration::from_millis(500), Duration::from_secs(2), Duration::from_secs(5)];

type Writing = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

struct Job {
    /// Names what is written as a whole: a newer job of the same name replaces one that waits. `None` for a change of what is there.
    key: Option<String>,
    /// What to tell the user when it fails.
    failure: &'static str,
    write: Box<dyn Fn() -> Writing + Send + Sync>,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Job>,
    working: bool,
}

#[derive(Clone)]
pub struct Saver {
    queue: Arc<Mutex<Queue>>,
    failures: mpsc::UnboundedSender<String>,
    /// Whether something is still to be written.
    busy: watch::Sender<bool>,
    pauses: &'static [Duration],
}

impl Saver {
    /// `failures` gets a sentence for the user for each file that could not be written.
    pub fn new(failures: mpsc::UnboundedSender<String>) -> Self {
        let pauses: &[Duration] = if cfg!(test) { &[] } else { &TRY_AGAIN_AFTER };
        Self { queue: Arc::default(), failures, busy: watch::Sender::new(false), pauses }
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn save<F>(&self, runtime: &Handle, key: Option<String>, failure: &'static str, write: impl Fn() -> F + Send + Sync + 'static)
    where
        F: Future<Output = Result<(), String>> + Send + 'static,
    {
        let mut queue = self.queue();
        queue.waiting.retain(|job| key.is_none() || job.key != key);
        queue.waiting.push_back(Job { key, failure, write: Box::new(move || Box::pin(write())) });
        if !queue.working {
            queue.working = true;
            self.busy.send_replace(true);
            runtime.spawn(self.clone().work());
        }
    }

    async fn work(self) {
        while let Some(job) = self.next() {
            if let Err(why) = self.write(&job).await {
                // Nobody listens once the window is gone.
                let _ = self.failures.send(format!("{}: {why}", job.failure));
            }
        }
    }

    fn next(&self) -> Option<Job> {
        let mut queue = self.queue();
        let job = queue.waiting.pop_front();
        if job.is_none() {
            queue.working = false;
            self.busy.send_replace(false);
        }
        job
    }

    async fn write(&self, job: &Job) -> Result<(), String> {
        for pause in self.pauses {
            if (job.write)().await.is_ok() {
                return Ok(());
            }
            tokio::time::sleep(*pause).await;
            if job.key.is_some() && self.queue().waiting.iter().any(|newer| newer.key == job.key) {
                return Ok(());
            }
        }
        (job.write)().await
    }

    /// Waits until everything is written.
    pub async fn finish(&self) {
        // Fails only without a sender, and this holds one.
        let _ = self.busy.subscribe().wait_for(|busy| !busy).await;
    }
}
