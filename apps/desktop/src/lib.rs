//! Twinlex PDF: the original PDF beside its Vietnamese translation. Everything without a window is in `packages/desktop-core`.

pub mod actions;
pub mod assistant;
pub mod edits;
pub mod inbox;
pub mod library;
pub mod models;
pub mod notebook;
pub mod notes;
pub mod onboarding;
pub mod page_pictures;
pub mod page_set;
pub mod palette;
pub mod queue;
pub mod reader;
pub mod safe_markdown;
pub mod saver;
pub mod shell;
pub mod startup;
pub mod stats;
pub mod state;
pub mod theme;
pub mod toasts;
pub mod translate;
pub mod ui;
pub mod update;

#[cfg(test)]
mod tests;

pub const APP_NAME: &str = "Twinlex PDF";

/// Names the directories of the settings, the library and the keys. A development build keeps its own.
pub const APP_ID: &str = if cfg!(debug_assertions) { "com.twinlex.pdf.dev" } else { "com.twinlex.pdf" };
