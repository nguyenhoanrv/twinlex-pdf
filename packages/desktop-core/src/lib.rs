//! The part of the desktop app that has no user interface: finds and runs the translation core, talks to the reading assistant and the
//! model accounts, and reads and writes the library and the files next to each translation. It knows no UI toolkit: a shell makes one
//! [`Backend`], calls its methods, and receives events through the sinks it passes in.
//!
//! The async methods must run inside a Tokio runtime.

pub mod accounts;
pub mod assist;
#[cfg(all(test, unix))] // the fake core is a shell script, stopped with Unix signals
mod assist_integration_tests;
mod backend;
#[cfg(test)]
mod contract_corpus;
/// Types generated from `packages/contracts/schema/` (do not edit; `npm run gen --workspace @twinlex/contracts`).
/// The generated files cannot carry the allowance themselves: the `done` event holds a whole `result.json` next to small variants.
#[allow(clippy::large_enum_variant)]
pub mod contracts;
pub mod core_locator;
pub mod env_check;
pub mod export_notes;
pub mod library_notes;
pub mod library_search;
pub mod model_config;
pub mod onboarding;
pub mod proc_tree;
pub mod provider_table;
pub mod recents;
pub mod save_copy;
pub mod settings;
pub mod sidecar_files;
pub mod translate;
#[cfg(all(test, unix))]
mod translate_integration_tests;

pub use backend::{AppDirs, Backend};
