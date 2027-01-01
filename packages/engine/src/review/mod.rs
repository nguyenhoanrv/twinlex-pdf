//! The second look at a translation: what the model is asked, and what of its answer is accepted.

pub mod guards;
pub mod references;
pub mod requests;

use crate::text::fill;

/// What the reviewer is asked about one paragraph (`is_batch` false) or a JSON list of them.
pub fn prompt(source_lang: &str, is_batch: bool, request: &str, draft: &str) -> String {
    let template = match (source_lang, is_batch) {
        ("ja", false) => include_str!("prompts/paragraph.ja.txt"),
        ("ja", true) => include_str!("prompts/batch.ja.txt"),
        (_, false) => include_str!("prompts/paragraph.en.txt"),
        (_, true) => include_str!("prompts/batch.en.txt"),
    };
    fill(template, &[("request", request), ("draft", draft)])
}
