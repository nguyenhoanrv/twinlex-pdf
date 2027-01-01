//! Which font a line looks like, how large, and how bold.

use super::glyphs::{self, ink_bounds};
use super::ink::{Ink, stroke};
use crate::drawing::Face;
use crate::ocr::Word;
use crate::picture::{Plane, filter, median, resize};

pub const FACES: [Face; 4] = [
    Face { is_serif: false, is_bold: false },
    Face { is_serif: false, is_bold: true },
    Face { is_serif: true, is_bold: false },
    Face { is_serif: true, is_bold: true },
];

/// Strokes as parts of the font size. At least this on average is bold: plain letters have 0.10 to 0.123, bold ones 0.13 to 0.17.
const BOLD: f64 = 0.128;
/// A word up to this is certainly plain.
const PLAIN: f64 = 0.12;
/// A word from this on is certainly bold.
const SURELY_BOLD: f64 = 0.14;
/// Bold and plain words in one line are told apart only when their strokes differ by this.
const MIXED_GAP: f64 = 0.035;
/// A shorter word has too few strokes to measure, and follows its neighbour.
const MEASURED_LETTERS: usize = 3;

/// How well a line matches one of the fonts.
#[derive(Clone, Copy, Debug)]
pub struct Match {
    /// Up to 1.
    pub score: f64,
    /// The font size in pixels that gives letters as high as those in the picture.
    pub size: f64,
    /// How much wider the text is in this font.
    pub width: f64,
    pub baseline: f64,
}

/// The matches with [`FACES`], in that order.
pub type Matches = [Option<Match>; 4];

pub fn of(matches: &Matches, face: Face) -> Option<&Match> {
    FACES.iter().position(|known| *known == face).and_then(|n| matches[n].as_ref())
}

fn centered(plane: &Plane<f32>) -> (Vec<f32>, f64) {
    let mean = (plane.data.iter().map(|v| f64::from(*v)).sum::<f64>() / plane.data.len() as f64) as f32;
    let values: Vec<f32> = plane.data.iter().map(|v| v - mean).collect();
    let length = values.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>().sqrt();
    (values, if length == 0.0 { 1.0 } else { length })
}

/// Draws `text` as high as `ink` in each font and compares the two.
fn compare(text: &str, ink: &Plane<f32>) -> Result<Matches, freetype::Error> {
    let (width, height) = (ink.width, ink.height);
    let soft = (0.02 * height as f64).max(0.8);
    let (own, own_length) = centered(&filter::blur_plane(ink, soft));
    let mut out = [None; 4];
    for (to, face) in out.iter_mut().zip(FACES) {
        let size = height as f64 * 1.2;
        let Some(first) = glyphs::draw(text, face, size)? else { continue };
        let size = size * (height as f64 / first.ink.height as f64);
        let Some(drawn) = glyphs::draw(text, face, size)? else { continue };
        let (other, length) = centered(&filter::blur_plane(&resize::area(&drawn.ink, width, height), soft));
        let same: f64 = own.iter().zip(&other).map(|(a, b)| f64::from(a * b)).sum();
        *to = Some(Match {
            score: same / (length * own_length),
            size,
            width: drawn.ink.width as f64 / width as f64,
            baseline: drawn.baseline * height as f64 / drawn.ink.height as f64,
        });
    }
    Ok(out)
}

/// Compares every word of a line with the fonts. Returns the matches of the line, words counting by their length, and the stroke of each
/// word as a part of the font size, `None` where it could not be measured.
pub fn line(words: &[Word], text: &str, ink: &Ink) -> Result<(Matches, Vec<Option<f64>>), freetype::Error> {
    #[derive(Default)]
    struct Total {
        score: f64,
        sizes: Vec<f64>,
        widths: Vec<f64>,
        baselines: Vec<f64>,
    }
    let whole = [Word { text: text.to_owned(), bounds: ink.bounds.map(|v| v as f64) }];
    let words = if words.is_empty() { &whole } else { words };
    let (left, top) = (ink.bounds[0], ink.bounds[1]);
    let mut totals: [Total; 4] = Default::default();
    let mut letters = 0;
    let mut strokes: Vec<Option<f64>> = Vec::new();
    let mut short: Vec<(usize, f64)> = Vec::new();
    for (n, word) in words.iter().enumerate() {
        strokes.push(None);
        let (x0, x1) = ((word.bounds[0] as i64 - 2 - left).max(0), (word.bounds[2] as i64 + 3 - left).min(ink.dark.width as i64));
        if x1 - x0 < 3 {
            continue;
        }
        let part = ink.dark.crop(x0 as usize, 0, x1 as usize, ink.dark.height);
        let Some((px0, py0, px1, py1)) = ink_bounds(&part) else { continue };
        let label = word.text.trim();
        if label.is_empty() || py1 - py0 < 4 || px1 - px0 < 3 {
            continue;
        }
        let part = part.crop(px0, py0, px1, py1);
        let matches = compare(label, &part)?;
        if matches.iter().all(Option::is_none) {
            continue;
        }
        let count = label.chars().count();
        letters += count;
        for (total, found) in totals.iter_mut().zip(matches) {
            if let Some(found) = found {
                total.score += found.score * count as f64;
                total.sizes.push(found.size);
                total.widths.push(found.width);
                total.baselines.push((top + py0 as i64) as f64 + found.baseline);
            }
        }
        match label.chars().filter(|c| c.is_alphanumeric()).count() {
            0 => {}
            count if count >= MEASURED_LETTERS => strokes[n] = Some(stroke(&part)),
            _ => short.push((n, stroke(&part))),
        }
    }
    if strokes.iter().all(Option::is_none) {
        short.into_iter().for_each(|(n, wide)| strokes[n] = Some(wide)); // a line of short words only ("ML", "1x"): better than nothing
    }
    let matches = totals.map(|mut total| {
        (!total.sizes.is_empty()).then(|| Match {
            score: total.score / letters.max(1) as f64,
            size: median(&mut total.sizes),
            width: median(&mut total.widths),
            baseline: median(&mut total.baselines),
        })
    });
    let size = matches[0].map_or(ink.dark.height as f64, |found| found.size);
    Ok((matches, strokes.into_iter().map(|stroke| stroke.map(|wide| wide / size)).collect()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Plain,
    Bold,
    /// A part is bold, such as a lead-in like "Note:".
    Mixed,
}

/// The weight of a run of words, and which of them are bold. A word that could not be measured follows the nearest one that was.
pub fn weight(words: &[Word], strokes: &[Option<f64>], may_mix: bool) -> (Weight, Vec<bool>) {
    let letters = words.iter().map(|word| word.text.chars().filter(|c| c.is_alphanumeric()).count() as f64);
    let known: Vec<(f64, f64)> = strokes.iter().zip(letters).filter_map(|(stroke, letters)| Some(((*stroke)?, letters))).collect();
    if known.is_empty() {
        return (Weight::Plain, vec![false; strokes.len()]);
    }
    let mut bold: Vec<f64> = known.iter().map(|k| k.0).filter(|s| *s >= SURELY_BOLD).collect();
    let mut plain: Vec<f64> = known.iter().map(|k| k.0).filter(|s| *s <= PLAIN).collect();
    if may_mix && !bold.is_empty() && !plain.is_empty() && median(&mut bold) - median(&mut plain) >= MIXED_GAP {
        let measured: Vec<(usize, f64)> = strokes.iter().enumerate().filter_map(|(n, s)| Some((n, (*s)?))).collect();
        let nearest = |n: usize| measured.iter().min_by_key(|(at, _)| at.abs_diff(n)).is_some_and(|(_, s)| *s >= (SURELY_BOLD + PLAIN) / 2.0);
        return (Weight::Mixed, (0..strokes.len()).map(nearest).collect());
    }
    let mean = known.iter().map(|(s, n)| s * n).sum::<f64>() / known.iter().map(|k| k.1).sum::<f64>().max(1.0);
    let is_bold = mean >= BOLD;
    (if is_bold { Weight::Bold } else { Weight::Plain }, vec![is_bold; strokes.len()])
}
