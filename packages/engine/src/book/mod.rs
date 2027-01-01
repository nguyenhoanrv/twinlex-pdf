//! The search in a whole book: the passages of every page of the book being read, their embeddings, and a search over both the meaning and
//! the words.
//!
//! [`chunks`] cuts the book into passages, [`index`] searches them, [`store`] builds an index and keeps it in the folder of the translation
//! (docs/file-formats.md, section `book-index/`), [`cache`] keeps the indexes of the open books and shares a build between questions.

pub mod bm25;
pub mod cache;
pub mod chunks;
pub mod index;
pub mod state;
pub mod store;

use crate::cancel::Cancelled;
use crate::embed_model::EmbedError;

/// Shared by every question that waits for the same index.
#[derive(Clone, Debug, thiserror::Error)]
pub enum BookError {
    /// The index cannot be built or used; the message is meant for the user.
    #[error("{0}")]
    Unusable(String),
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    /// Something that should not happen, or a problem of the disk.
    #[error("{0}")]
    Internal(String),
}

impl From<EmbedError> for BookError {
    fn from(error: EmbedError) -> Self {
        match error {
            EmbedError::Unavailable(message) => Self::Unusable(message),
            EmbedError::Cancelled(cancelled) => Self::Cancelled(cancelled),
            EmbedError::Failed(error) => Self::Internal(error.to_string()),
        }
    }
}

impl From<std::io::Error> for BookError {
    fn from(error: std::io::Error) -> Self {
        Self::Internal(error.to_string())
    }
}

/// How far a build is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
}

impl Progress {
    pub const START: Self = Self { stage: Stage::Start, done: 0, total: 0 };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Start,
    /// Bytes of the embedding model.
    Download,
    /// Passages of the book.
    Index,
    Done,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Download => "download",
            Self::Index => "index",
            Self::Done => "done",
        }
    }
}
