//! The translation works in ordinary threads, and its model calls and downloads are async: this waits for them, and for the user who cancels.

use std::future::Future;

use tokio::runtime::Handle;

use crate::cancel::{self, CancellationToken, Cancelled};

/// Belongs to a Tokio runtime that another thread is running.
#[derive(Clone)]
pub struct Blocking {
    runtime: Handle,
    pub cancel: CancellationToken,
}

impl Blocking {
    /// Must be called inside the runtime.
    pub fn new(cancel: CancellationToken) -> Self {
        Self { runtime: Handle::current(), cancel }
    }

    pub fn check(&self) -> Result<(), Cancelled> {
        cancel::check(&self.cancel)
    }

    /// The result of `work`, which is dropped as soon as the run is cancelled.
    pub fn wait<T>(&self, work: impl Future<Output = T>) -> Result<T, Cancelled> {
        self.runtime.block_on(async {
            tokio::select! {
                biased;
                () = self.cancel.cancelled() => Err(Cancelled),
                done = work => Ok(done),
            }
        })
    }

    /// For work that looks at the cancellation itself.
    pub fn finish<T>(&self, work: impl Future<Output = T>) -> T {
        self.runtime.block_on(work)
    }
}
