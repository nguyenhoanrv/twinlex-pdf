//! A panic inside a task ends that task's work with an error, so that whoever waits for it hears of it.

use std::panic::{AssertUnwindSafe, catch_unwind};

use futures_util::FutureExt;

/// The panic itself was written to stderr when it happened, with its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("Lỗi bên trong chương trình")]
pub struct Panicked;

/// The state that `work` shares with others must still make sense when `work` stops anywhere.
pub async fn caught<T>(work: impl Future<Output = T>) -> Result<T, Panicked> {
    AssertUnwindSafe(work).catch_unwind().await.map_err(|_| Panicked)
}

/// What `work` returns. A panic in it is an error like any other, so that the money spent is counted and the finished part is kept.
pub fn without_panic<T>(work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let text = panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied());
        Err(anyhow::anyhow!("lỗi bên trong chương trình: {}", text.unwrap_or("không rõ")))
    })
}
