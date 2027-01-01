//! The part of a paragraph on one side that matches a stretch of its text on the other side. The paragraph map does not say which sentence is
//! which, so sentences are paired by position, and only when both sides have the same number of them.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

/// A full stop after one of these does not end a sentence: "Fig. 3", "et al. [5]".
const ABBREVIATIONS: [&str; 30] = [
    "Fig", "Figs", "Eq", "Eqs", "Sec", "Ch", "No", "Nos", "Vol", "p", "pp", "Tab", "Ref", "Refs", "Dr", "Mr", "Mrs", "Ms", "Prof", "St", "vs", "cf",
    "al", "e.g", "i.e", "TS", "ThS", "PGS", "GS", "Tr",
];

fn ends_in_abbreviation(text: &str) -> bool {
    let Some(text) = text.trim_end().strip_suffix('.') else { return false };
    let word = text.rsplit(|c: char| c.is_whitespace() || c == '(' || c == '[').next().unwrap_or_default();
    ABBREVIATIONS.contains(&word)
}

fn has_word(text: &str) -> bool {
    text.contains(char::is_alphanumeric)
}

/// The sentences of `text` without the space around them. A piece without a letter or digit belongs to the one before.
pub fn sentences(text: &str) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut goes_on = false;
    for (at, piece) in text.split_sentence_bound_indices() {
        let body = piece.trim();
        if body.is_empty() {
            continue;
        }
        let start = at + piece.len() - piece.trim_start().len();
        let end = start + body.len();
        match found.last_mut() {
            Some(last) if goes_on || !has_word(body) => last.end = end,
            _ => found.push(start..end),
        }
        goes_on = ends_in_abbreviation(piece);
    }
    found
}

/// The sentences of `other` that match those of `own` which `range` touches. `None` means the whole paragraph: `range` touches every sentence, or
/// the numbers of sentences differ and pairing them would be a guess.
pub fn matching(own: &str, other: &str, range: Range<usize>) -> Option<Range<usize>> {
    let mine = sentences(own);
    // A stray full stop at the edge of a selection does not count as touching that sentence.
    let touched = |s: &Range<usize>| own.get(s.start.max(range.start)..s.end.min(range.end)).is_some_and(has_word);
    let first = mine.iter().position(touched)?;
    let last = mine.iter().rposition(touched)?;
    if last - first + 1 == mine.len() {
        return None;
    }
    let theirs = sentences(other);
    (theirs.len() == mine.len()).then(|| theirs[first].start..theirs[last].end)
}
