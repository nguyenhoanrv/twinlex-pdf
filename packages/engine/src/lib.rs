//! The engine of Twinlex: the command `twinlex`, a program of its own next to the app, so that a PDF that brings it down leaves the app
//! alive, and stopping a translation is stopping a process.
//!
//! It takes over from the Python core (packages/core) command by command; [`engine_for`] is the one place that decides which of the two runs.

use std::ffi::OsString;

use crate::env::Env;

pub mod ai_mark;
pub mod assist;
pub mod blocking;
pub mod book;
pub mod bundled_assets;
pub mod cancel;
pub mod commands;
pub mod contents_pages;
pub mod downloads;
pub mod drawing;
pub mod edits;
pub mod embed_model;
pub mod env;
pub mod events;
pub mod file_errors;
#[cfg(windows)]
pub mod file_holders;
pub mod files;
pub mod former_paragraphs;
pub mod gateway;
pub mod glossary;
pub mod image_page;
pub mod image_pages;
#[cfg(windows)]
pub mod inherited_files;
pub mod install;
pub mod json;
pub mod layout;
pub mod llm;
pub mod memory;
pub mod merge;
pub mod number_check;
pub mod ocr;
pub mod onnx;
pub mod onnx_temp;
pub mod out_dir;
pub mod page_text;
pub mod pages;
pub mod panics;
pub mod paragraphs;
pub mod parallel;
pub mod pdf_store;
pub mod picture;
pub mod pipeline;
pub mod polish;
pub mod python_core;
pub mod redact;
pub mod replace;
pub mod resume;
pub mod retouch;
pub mod review;
pub mod runs;
pub mod scan;
pub mod settings;
pub mod source;
pub mod source_lang;
pub mod splice;
pub mod text;
pub mod text_blocks;
pub mod translator;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Rust,
    Python,
}

/// For development: `python` leaves every translation to the Python core, and `rust` gives this engine every document, also scans, pages that
/// are pictures, figures and Japanese.
pub const CHOICE: &str = "TWINLEX_ENGINE";

/// Which engine runs the command in `args` (without the program's name), in the given environment.
pub fn engine_for(args: &[OsString], variables: &Env) -> Engine {
    let is_ours = match args.first().and_then(|first| first.to_str()) {
        Some("annotate" | "assist" | "catalog" | "check" | "glossary" | "ocr" | "--version" | "--help" | "-h") => true,
        Some("translate") => match variables.get(CHOICE) {
            Some("python") => false,
            choice => commands::can_translate(args, choice == Some("rust")),
        },
        _ => false,
    };
    if is_ours { Engine::Rust } else { Engine::Python }
}
