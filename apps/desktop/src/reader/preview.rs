//! The text of an edit over the paragraph it changes, until the PDF is made again: one font, no bold or italic words, formulas as plain
//! characters.

use std::collections::HashMap;

use gpui_kit::{Font, FontWeight, Rgba, SharedString, TextRun, Window, font, px};

use crate::edits::guard::token_ranges;
use crate::notes::text::clean;
use crate::theme::SERIF;

/// Stands for a formula whose characters were not found in the text on the page.
const FORMULA: &str = "(công thức)";

/// Of the size of the letters.
pub(super) const LINE: f32 = 1.2;
/// The sizes tried, in points.
const SMALLEST: f32 = 3.0;
const LARGEST: f32 = 48.0;
/// Text is measured this much larger than printed, so that rounding to pixels does not matter.
const MEASURE: f32 = 4.0;

/// `raw` cut at its formulas, without style tags: the words between them, and the formulas.
fn parts(raw: &str) -> (Vec<String>, Vec<&str>) {
    let (mut words, mut formulas, mut at) = (vec![String::new()], Vec::new(), 0);
    for range in token_ranges(raw) {
        let token = &raw[range.clone()];
        if let Some(last) = words.last_mut() {
            last.push_str(&raw[at..range.start]);
        }
        at = range.end;
        if token.starts_with('{') {
            formulas.push(token);
            words.push(String::new());
        } else if !token.starts_with('<')
            && let Some(last) = words.last_mut()
        {
            last.push_str(token);
        }
    }
    if let Some(last) = words.last_mut() {
        last.push_str(&raw[at..]);
    }
    (words, formulas)
}

/// The characters each formula of `raw` stands for, read from `shown`, the same paragraph as printed: what lies between the words around the
/// formula. It stops at the first words that are not found, so that nothing after them is guessed.
fn formulas<'a>(raw: &'a str, shown: &str) -> HashMap<&'a str, String> {
    let (words, names) = parts(raw);
    let letters: Vec<(usize, char)> = shown.char_indices().filter(|(_, c)| !c.is_whitespace()).collect();
    let words: Vec<Vec<char>> = words.iter().map(|words| words.chars().filter(|c| !c.is_whitespace()).collect()).collect();
    let is_at = |at: usize, word: &[char]| letters.get(at..at + word.len()).is_some_and(|found| found.iter().map(|(_, c)| c).eq(word));
    let mut found = HashMap::new();
    if !is_at(0, &words[0]) {
        return found;
    }
    let mut at = words[0].len();
    for (i, name) in names.iter().enumerate() {
        let after = &words[i + 1];
        let end = match after.is_empty() {
            true if i + 1 == names.len() => letters.len(),
            // Nothing between two formulas: their characters cannot be told apart.
            true => return found,
            false => match (at..letters.len()).find(|end| is_at(*end, after)) {
                Some(end) => end,
                None => return found,
            },
        };
        let text = if end > at { &shown[letters[at].0..letters[end - 1].0 + letters[end - 1].1.len_utf8()] } else { "" };
        found.insert(*name, text.to_owned());
        at = end + after.len();
    }
    found
}

/// An edit as plain text. `raw` and `shown` are the paragraph as it is now, in the core's words and as printed.
pub fn plain(edit: &str, raw: &str, shown: &str) -> String {
    let (words, names) = parts(edit);
    let known = formulas(raw, shown);
    let formulas = names.into_iter().map(|name| known.get(name).map_or(FORMULA, String::as_str)).chain([""]);
    clean(&words.iter().map(String::as_str).zip(formulas).flat_map(|(words, formula)| [words, formula]).collect::<String>())
}

/// Paper and ink of a part of a page, from its pixels as the graphics card takes them (blue first): the most common colour, and the one
/// furthest from it.
pub fn paper_and_ink(pixels: impl Iterator<Item = [u8; 3]>) -> (Rgba, Rgba) {
    let mut counts: HashMap<[u8; 3], (usize, [u8; 3])> = HashMap::new();
    for pixel in pixels {
        counts.entry(pixel.map(|v| v >> 3)).or_insert((0, pixel)).0 += 1;
    }
    let far = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(b))).sum::<u32>();
    let paper = counts.values().max_by_key(|(n, pixel)| (*n, *pixel)).map_or([255; 3], |(_, pixel)| *pixel);
    let ink = counts.values().map(|(_, pixel)| *pixel).max_by_key(|pixel| (far(*pixel, paper), *pixel)).unwrap_or(paper);
    // No text there, or too faint to read.
    let ink = if far(ink, paper) >= 120 { ink } else if far(paper, [0; 3]) > 380 { [0; 3] } else { [255; 3] };
    let color = |[b, g, r]: [u8; 3]| Rgba { r: f32::from(r) / 255.0, g: f32::from(g) / 255.0, b: f32::from(b) / 255.0, a: 1.0 };
    (color(paper), color(ink))
}

pub(super) fn text_font(bold: bool) -> Font {
    Font { weight: if bold { FontWeight::SEMIBOLD } else { FontWeight::NORMAL }, ..font(SERIF) }
}

/// The largest size up to `most` at which `text` fits into a box, all in points.
fn fit(text: &SharedString, bold: bool, width: f32, height: f32, most: f32, window: &Window) -> f32 {
    let run = TextRun { len: text.len(), font: text_font(bold), ..Default::default() };
    let fits = |size: f32| {
        let lines = window.text_system().shape_text(text.clone(), px(size * MEASURE), std::slice::from_ref(&run), Some(px(width * MEASURE)), None);
        lines.is_ok_and(|lines| lines.iter().map(|line| line.wrap_boundaries().len() + 1).sum::<usize>() as f32 * size * LINE <= height)
    };
    if fits(most) {
        return most;
    }
    let (mut low, mut high) = (SMALLEST, most);
    for _ in 0..9 {
        let middle = (low + high) / 2.0;
        if fits(middle) { low = middle } else { high = middle }
    }
    low
}

/// The size for a new text in the box of a paragraph: not larger than the text that is printed there.
pub(super) fn size(now: &SharedString, new: &SharedString, bold: bool, width: f32, height: f32, window: &Window) -> f32 {
    let printed = fit(now, bold, width, height, LARGEST, window);
    fit(new, bold, width, height, printed, window)
}
