//! Finds a piece of text in the text of a paragraph and on its page.
//!
//! The two do not agree letter by letter: a page breaks lines, sometimes inside a word, has ligatures, and may keep the marks of Vietnamese
//! letters apart. So spaces do not count, and letters are compared in their composed, compatible form.

use std::ops::Range;

use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

use crate::reader::geometry::{PageBox, union};

/// A letter of a page and where it is. A line ends with a letter without a place.
pub type Letter = (char, Option<PageBox>);

/// One running text, as it is kept with a highlight.
pub fn clean(text: &str) -> String {
    text.nfc().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The letters to compare, and the bytes of `text` each comes from.
fn key(text: &str) -> (Vec<char>, Vec<Range<usize>>) {
    let (mut letters, mut from) = (Vec::new(), Vec::new());
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let mut end = start + c.len_utf8();
        while let Some((at, mark)) = chars.next_if(|(_, c)| is_combining_mark(*c)) {
            end = at + mark.len_utf8();
        }
        for letter in text[start..end].nfkc().filter(|c| !c.is_whitespace()) {
            letters.push(letter);
            from.push(start..end);
        }
    }
    (letters, from)
}

/// Every place `needle` stands at in `text`, as bytes of `text`. Places may overlap.
pub fn find_all(text: &str, needle: &str) -> Vec<Range<usize>> {
    let (letters, from) = key(text);
    let (needle, _) = key(needle);
    if needle.is_empty() {
        return Vec::new();
    }
    let places = letters.windows(needle.len()).enumerate().filter(|(_, window)| **window == needle);
    places.map(|(at, _)| from[at].start..from[at + needle.len() - 1].end).collect()
}

/// Position of a byte of `text` as `notes.json` counts it: in UTF-16 units.
pub fn offset(text: &str, byte: usize) -> i64 {
    text[..byte].encode_utf16().count() as i64
}

/// Boxes of every place `needle` stands at on a page, one for each line.
pub fn places(page: &[Letter], needle: &str) -> Vec<Vec<PageBox>> {
    let text: String = page.iter().map(|(c, _)| c).collect();
    let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let letter_at = |byte: usize| starts.partition_point(|start| *start < byte);
    let boxes = |range: Range<usize>| {
        let lines = page[letter_at(range.start)..letter_at(range.end)].split(|(_, place)| place.is_none());
        lines.filter_map(|line| union(&line.iter().filter_map(|(_, place)| *place).collect::<Vec<_>>())).collect()
    };
    find_all(&text, needle).into_iter().map(boxes).collect()
}
