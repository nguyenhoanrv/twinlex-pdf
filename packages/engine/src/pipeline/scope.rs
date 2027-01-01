//! What this engine can translate by itself. The Python core does the rest.

use super::Options;
use crate::file_errors::check_input;
use crate::page_text::{self, count_chars};
use crate::source_lang::{Detection, ENGLISH, JAPANESE, detect_pages};
use crate::{image_pages, pages};

/// English PDFs with a text layer. Scans, pages that are only a picture and Japanese are for the Python core; a PDF that nobody can translate
/// is for this engine, which says so.
pub fn is_covered(options: &Options) -> bool {
    let source = options.source();
    if check_input(&source).is_err() {
        return true;
    }
    let Ok(text) = page_text::read(&source) else { return true };
    let Ok(selected) = pages::parse(options.pages.as_deref(), text.len()) else { return true };
    let counts = count_chars(&text);
    let is_selected = |page: &usize| selected.as_ref().is_none_or(|selected| selected.contains(page));
    let has_pictures = || image_pages::find(&source, &counts).map_or(true, |found| found.iter().any(is_selected));
    let is_english = match options.source_lang {
        Some(lang) => lang == ENGLISH,
        None => detect_pages(&text, selected.as_ref()) != Detection::Language(JAPANESE),
    };
    is_english && !image_pages::is_scan(&counts) && !has_pictures()
}
