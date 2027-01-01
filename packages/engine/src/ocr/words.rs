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

#[cfg(test)]
mod tests {
    use super::*;

    fn letters(text: &str) -> Vec<Word> {
        let word = |(n, c): (usize, char)| Word { text: c.into(), bounds: [50.0 + 20.0 * n as f64, 50.0, 70.0 + 20.0 * n as f64, 70.0] };
        text.chars().enumerate().filter(|(_, c)| !c.is_whitespace()).map(word).collect()
    }

    fn texts(words: &[Word]) -> Vec<&str> {
        words.iter().map(|word| word.text.as_str()).collect()
    }

    #[test]
    fn characters_become_words_by_their_script() {
        let line = "APIの設計と機械学習";
        let words = by_script(line, letters(line));
        assert_eq!(texts(&words), ["API", "の設計と機械学習"]);
        assert_eq!((words[0].bounds, words[1].bounds), ([50.0, 50.0, 110.0, 70.0], [110.0, 50.0, 270.0, 70.0]));
        assert_eq!(texts(&by_script("Hi you", letters("Hi you"))), ["Hi", "you"], "a blank parts words");
        assert_eq!(script_runs("APIの設計 2024年版 v1.0"), ["API", "の設計", "2024", "年版", "v1.0"]);
    }

    #[test]
    fn without_boxes_a_line_is_cut_by_its_characters() {
        let line = [50.0, 50.0, 250.0, 70.0];
        let words = by_length("Hello world", &["Hello", "world"], &line);
        assert_eq!((texts(&words), words[0].bounds[0]), (vec!["Hello", "world"], 50.0));
        assert!(words[1].bounds[0] > words[0].bounds[2] && (words[1].bounds[2] - 250.0).abs() < 1e-9);
        assert_eq!(texts(&by_length("APIの設計", &script_runs("APIの設計"), &line)), ["API", "の設計"]);
    }
}
