//! A panic inside a task ends that task's work with an error, so that whoever waits for it hears of it.

use std::panic::AssertUnwindSafe;

use futures_util::FutureExt;

/// The panic itself was written to stderr when it happened, with its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("Lỗi bên trong chương trình")]
pub struct Panicked;

/// The state that `work` shares with others must still make sense when `work` stops anywhere.
pub async fn caught<T>(work: impl Future<Output = T>) -> Result<T, Panicked> {
    AssertUnwindSafe(work).catch_unwind().await.map_err(|_| Panicked)
}
