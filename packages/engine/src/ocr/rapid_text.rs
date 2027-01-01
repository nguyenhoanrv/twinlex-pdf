//! From the answer of the recognition model to text and the boxes of its words, as RapidOCR 3.10 does it (Apache License 2.0, RapidAI and
//! PaddlePaddle authors).

use super::rapid_boxes::length;
use super::{Bounds, Corners, Word, around};
use crate::picture::warp::{perspective_apply, perspective_between};

/// What the model sees in one line: each character with the column of its answer.
pub struct Decoded {
    pub text: String,
    pub confidence: f64,
    words: Vec<Vec<(char, usize)>>,
    /// Whether no word has Han characters or Japanese punctuation: then words have boxes, otherwise characters.
    is_latin: bool,
    /// How many columns the picture of the line covers.
    columns: f64,
}

/// What RapidOCR takes for a Chinese character. Kana are none.
fn is_chinese(c: char) -> bool {
    matches!(c, '\u{4e00}'..='\u{9fff}' | '\u{3000}'..='\u{303f}' | '\u{ff00}'..='\u{ffef}')
}

/// numpy's rounding to 5 places of a 32-bit number that became a 64-bit one.
fn rounded(value: f64) -> f64 {
    (value * 1e5).round_ties_even() / 1e5
}

/// Reads the answer: `classes` numbers for each column, of which the largest names the character. Class 0 is no character, and a character
/// that goes on over several columns counts once. `share`: the part of the columns that the line covers.
pub fn decode(answer: &[f32], classes: usize, characters: &[String], share: f64) -> Decoded {
    let best = answer.chunks_exact(classes).map(|column| {
        let (class, sure) = column.iter().enumerate().fold((0, f32::MIN), |best, (n, v)| if *v > best.1 { (n, *v) } else { best });
        (class, f64::from(sure))
    });
    let best: Vec<(usize, f64)> = best.collect();
    let mut found: Vec<(&str, usize)> = Vec::new();
    let mut sure = Vec::new();
    for (column, (class, confidence)) in best.iter().enumerate() {
        if *class != 0 && (column == 0 || best[column - 1].0 != *class) {
            found.push((characters.get(*class).map_or("", String::as_str), column));
            sure.push(rounded(*confidence));
        }
    }
    let text: String = found.iter().map(|(c, _)| *c).collect();
    let confidence = if sure.is_empty() { 0.0 } else { rounded(sure.iter().sum::<f64>() / sure.len() as f64) };

    let mut words: Vec<Vec<(char, usize)>> = Vec::new();
    let (mut word, mut kind): (Vec<(char, usize)>, Option<bool>) = (Vec::new(), None);
    let mut before = None;
    for (c, column) in found.iter().flat_map(|(text, column)| text.chars().map(move |c| (c, *column))) {
        let gap = match before.replace(column) {
            Some(before) => column - before,
            None => column.min(if is_chinese(c) { 3 } else { 2 }),
        };
        if c.is_whitespace() {
            words.extend((!word.is_empty()).then(|| std::mem::take(&mut word)));
            continue;
        }
        let chinese = is_chinese(c);
        if *kind.get_or_insert(chinese) != chinese || gap > 5 {
            words.extend((!word.is_empty()).then(|| std::mem::take(&mut word)));
            kind = Some(chinese);
        }
        word.push((c, column));
    }
    words.extend((!word.is_empty()).then_some(word));
    let is_latin = !words.iter().any(|word| word.iter().any(|(c, _)| is_chinese(*c)));
    Decoded { text, confidence, words, is_latin, columns: best.len() as f64 * share }
}

impl Decoded {
    /// The boxes of the words in the page's picture. `width` and `height`: of the cut-out line as the model got it, upright lines turned.
    pub fn words(&self, corners: &Corners, width: f64, height: f64) -> Vec<Word> {
        if self.words.is_empty() || self.columns == 0.0 {
            return Vec::new();
        }
        let column = width / self.columns;
        let spacing = |word: &Vec<(char, usize)>| (word[word.len() - 1].1 - word[0].1) as f64 * column / (word.len() - 1) as f64;
        // in a line with Chinese characters a run counts once like any other, though its characters get boxes of their own
        let spacings: Vec<f64> = self.words.iter().filter(|word| word.len() > 1).map(spacing).collect();
        let wide = if spacings.is_empty() { width / self.text.chars().count() as f64 } else { spacings.iter().sum::<f64>() / spacings.len() as f64 };
        let cell = |at: usize| {
            let middle = (at as f64 + 0.5) * column;
            ((middle - wide / 2.0).trunc().max(0.0), (middle + wide / 2.0).trunc().min(width))
        };
        let mut pieces: Vec<(String, f64, f64)> = if self.is_latin {
            let word = |word: &Vec<(char, usize)>| {
                let (left, right) = word.iter().map(|(_, at)| cell(*at)).fold((f64::MAX, f64::MIN), |b, c| (b.0.min(c.0), b.1.max(c.1)));
                (word.iter().map(|(c, _)| *c).collect(), left, right)
            };
            self.words.iter().map(word).collect()
        } else {
            let mut cells: Vec<(f64, f64)> = self.words.iter().flatten().map(|(_, at)| cell(*at)).collect();
            cells.sort_by(|a, b| a.0.total_cmp(&b.0));
            self.words.iter().flatten().zip(cells).map(|((c, _), (left, right))| (c.to_string(), left, right)).collect()
        };
        for n in 1..pieces.len() {
            let overlap = pieces[n - 1].2 - pieces[n].1;
            if overlap > 0.0 {
                pieces[n - 1].2 -= overlap / 2.0;
                pieces[n].1 += overlap / 2.0;
            }
        }
        let Some(back) = Back::of(corners) else { return Vec::new() };
        pieces.into_iter().map(|(text, left, right)| Word { text, bounds: back.bounds(left, right, height) }).collect()
    }
}

/// Leads from the cut-out line back to the page's picture.
struct Back {
    matrix: [f64; 9],
    left: f64,
    top: f64,
    /// The width of the line's box when the line is upright, and was turned for reading.
    upright: Option<f64>,
}

impl Back {
    fn of(corners: &Corners) -> Option<Self> {
        let side = |a: usize, b: usize| length(corners[a], corners[b]);
        let (wide, high) = (side(0, 1).max(side(2, 3)), side(1, 2).max(side(3, 0)));
        let is_upright = wide < 1e-6 || (high / wide * 100.0).round_ties_even() / 100.0 >= 1.5;
        let bounds = around(corners);
        let (left, top) = (bounds[0].trunc(), bounds[1].trunc());
        let (wide, high) = (side(0, 1).trunc(), side(0, 3).trunc());
        let flat = [(0.0, 0.0), (wide, 0.0), (wide, high), (0.0, high)];
        let matrix = perspective_between(&flat, &corners.map(|(x, y)| (x - left, y - top)))?;
        Some(Self { matrix, left, top, upright: is_upright.then_some(wide) })
    }

    fn bounds(&self, left: f64, right: f64, height: f64) -> Bounds {
        let corners = [(left, 0.0), (right, 0.0), (right, height), (left, height)].map(|(x, y)| {
            let at = self.upright.map_or((x, y), |wide| (wide - y, x));
            let (x, y) = perspective_apply(&self.matrix, at);
            ((x + self.left).trunc(), (y + self.top).trunc())
        });
        around(&corners)
    }
}
