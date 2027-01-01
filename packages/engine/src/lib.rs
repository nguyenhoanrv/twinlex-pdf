//! The engine of Twinlex: the command `twinlex`, a program of its own next to the app, so that a PDF that brings it down leaves the app
//! alive, and stopping a translation is stopping a process.
//!
//! It takes over from the Python core (packages/core) command by command; [`engine_for`] is the one place that decides which of the two runs.

use std::ffi::OsString;

pub mod blocking;
pub mod bundled_assets;
pub mod cancel;
pub mod commands;
pub mod downloads;
pub mod edits;
pub mod env;
pub mod events;
pub mod file_errors;
pub mod files;
pub mod gateway;
pub mod glossary;
pub mod install;
pub mod json;
pub mod layout;
pub mod llm;
pub mod memory;
pub mod merge;
pub mod number_check;
pub mod onnx;
pub mod page_text;
pub mod pages;
pub mod parallel;
pub mod polish;
pub mod python_core;
pub mod redact;
pub mod resume;
pub mod review;
pub mod runs;
pub mod settings;
pub mod source;
pub mod text;
pub mod translator;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Rust,
    Python,
}

/// Which engine runs the command in `args` (without the program's name).
pub fn engine_for(args: &[OsString]) -> Engine {
    match args.first().and_then(|first| first.to_str()) {
        Some("annotate" | "catalog" | "check" | "--version") => Engine::Rust,
        _ => Engine::Python,
    }
}
