//! The text of a document as the glossary step reads it: without its list of references, cut into chunks.

use std::sync::LazyLock;

use regex::Regex;
use twinlex_contracts::cjk::strip_cjk_spaces;

use crate::text::{one_line, strip};

/// Larger chunks lose terms, and translate the same term in two ways.
pub const CHUNK_TOKENS: usize = 600;
/// A chunk this short says nothing.
const MIN_CHUNK_CHARS: usize = 80;
/// Between two pages: the line breaks let a heading at the top of a page start a line.
const PAGE_BREAK: &str = "\n\x0c\n";

static REFERENCES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^[ \t]*(?:[\d０-９]+[.．]?[ \t\x{3000}]+)?(?:references|bibliography|参考文献|引用文献|文献)[ \t]*$").expect("a valid pattern")
});
static APPENDIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*(?:[Aa]ppendix\b[^\n]*|APPENDIX\b[^\n]*|付録[^\n]*|[A-Z][ \t]+[A-Z][a-z]+(?:[ \t]+[A-Za-z]+){1,8})[ \t]*$")
        .expect("a valid pattern")
});
static LINE_HYPHEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"-\n([a-z])").expect("a valid pattern"));

/// The text of a page with the words joined that a line break had cut.
pub fn clean_page(text: &str) -> String {
    let text = LINE_HYPHEN.replace_all(text, "$1").replace(['\u{fffe}', '\u{ad}'], "");
    strip_cjk_spaces(&text) // Japanese PDFs put a space at a line break, and the heading "文 献" would not be found
}

/// The text on one line.
pub fn flatten(page: &str) -> String {
    strip_cjk_spaces(&one_line(page))
}

/// How much of a document its references may be. Above that, the heading was none. Short Japanese papers have lists of 33 to 56 %.
fn largest_share(source_lang: &str) -> f64 {
    if source_lang == "ja" { 0.7 } else { 0.3 }
}

/// The pages without the list of references, and that list: from the last heading of its kind that stands on a line of its own to the end, or
/// to an appendix after it.
pub fn split_references(pages: &[String], source_lang: &str) -> (Vec<String>, String) {
    let whole = pages.join(PAGE_BREAK);
    let unchanged = || (pages.to_vec(), String::new());
    let Some(heading) = REFERENCES.find_iter(&whole).last() else { return unchanged() };
    let end = APPENDIX.find_at(&whole, heading.end()).map_or(whole.len(), |appendix| appendix.start());
    let removed = &whole[heading.start()..end];
    if removed.chars().count() as f64 > largest_share(source_lang) * whole.chars().count() as f64 {
        return unchanged();
    }
    let rest = format!("{}{}", &whole[..heading.start()], &whole[end..]);
    (rest.split(PAGE_BREAK).map(str::to_owned).collect(), removed.to_owned())
}

/// The sentences of a text. Those of Japanese end without a space.
fn sentences(text: &str) -> Vec<&str> {
    let (mut found, mut start, mut before) = (Vec::new(), 0, None);
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if matches!(before, Some('。' | '．' | '！' | '？')) {
            found.push(&text[start..at]);
            start = at;
        } else if matches!(before, Some('.' | '!' | '?')) && c.is_whitespace() {
            found.push(&text[start..at]);
            while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
            start = chars.peek().map_or(text.len(), |(at, _)| *at);
            before = None;
            continue;
        }
        before = Some(c);
    }
    found.push(&text[start..]);
    found
}

/// Whole sentences together, up to the size of a chunk. No chunk holds text of two pages.
pub fn chunks(pages: &[String], source_lang: &str) -> Vec<String> {
    let limit = CHUNK_TOKENS * if source_lang == "ja" { 1 } else { 4 }; // characters to a token, about
    let mut all = Vec::new();
    for page in pages {
        let (mut chunk, mut size) = (String::new(), 0);
        for sentence in sentences(page) {
            if size > 0 && size + sentence.chars().count() + 1 > limit {
                all.push(std::mem::take(&mut chunk));
            }
            chunk = strip(&format!("{chunk} {sentence}")).to_owned();
            size = chunk.chars().count();
        }
        all.push(chunk);
    }
    all.retain(|chunk| chunk.chars().count() > MIN_CHUNK_CHARS);
    all
}
