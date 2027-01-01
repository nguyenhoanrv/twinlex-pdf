//! Japanese has no blanks between words, and PP-OCR gives one box for each character of a line with Han characters: here they become words.

use twinlex_contracts::cjk::{has_cjk, is_cjk};

use super::{Bounds, Word};

/// A run of Japanese characters is one word, and a run of others without a blank.
pub fn script_runs(text: &str) -> Vec<&str> {
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    let mut joined = false;
    for (at, c) in text.char_indices() {
        let kind = is_cjk(c);
        if !kind && c.is_whitespace() {
            joined = false;
            continue;
        }
        let end = at + c.len_utf8();
        match runs.last_mut() {
            Some(run) if joined && run.2 == kind => run.1 = end,
            _ => runs.push((at, end, kind)),
        }
        joined = true;
    }
    runs.into_iter().map(|(start, end, _)| &text[start..end]).collect()
}

/// Joins the characters of the line `text` into words by script: "APIの設計" gives "API" and "の設計". Words with a blank between them in the
/// line stay two words.
pub fn by_script(text: &str, pieces: Vec<Word>) -> Vec<Word> {
    let mut out: Vec<(Word, bool)> = Vec::new();
    let mut at = 0;
    for piece in pieces {
        let start = text[at..].find(&piece.text).map(|n| n + at);
        let apart = start.is_some_and(|start| text[at..start].chars().any(char::is_whitespace));
        if let Some(start) = start {
            at = start + piece.text.len();
        }
        let kind = has_cjk(&piece.text);
        match out.last_mut() {
            Some((word, before)) if !apart && *before == kind => {
                word.text += &piece.text;
                word.bounds = union(&word.bounds, &piece.bounds);
            }
            _ => out.push((piece, kind)),
        }
    }
    out.into_iter().map(|(word, _)| word).collect()
}

pub fn union(a: &Bounds, b: &Bounds) -> Bounds {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The boxes of the `words` of a line whose engine gave none: its box cut up by the number of characters.
pub fn by_length(text: &str, words: &[&str], line: &Bounds) -> Vec<Word> {
    let share = (line[2] - line[0]) / text.chars().count().max(1) as f64;
    let mut at = 0;
    let word = |word: &&str| {
        let start = text[at..].find(word).map_or(at, |n| n + at);
        at = start + word.len();
        let before = text[..start].chars().count() as f64;
        let bounds = [line[0] + before * share, line[1], line[0] + (before + word.chars().count() as f64) * share, line[3]];
        Word { text: (*word).to_owned(), bounds }
    };
    words.iter().map(word).collect()
}
