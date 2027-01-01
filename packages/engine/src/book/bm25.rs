//! Ranks passages by the words they share with a query: BM25 as the `rank-bm25` package computes it (Okapi, with a floor for the weight of
//! words that are in more than half of the passages). The crates for BM25 weigh words differently, and split texts in their own way.

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use crate::text::is_space;

const K1: f64 = 1.5;
const B: f64 = 0.75;
const EPSILON: f64 = 0.25;

static CJK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\x{3040}-\x{30FF}\x{4E00}-\x{9FFF}]").expect("a valid pattern"));
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-z0-9]+").expect("a valid pattern"));

/// Words in small letters without a plural "s"; a text with Japanese in it gives every pair of neighbouring characters instead.
pub fn words(text: &str) -> Vec<String> {
    if CJK.is_match(text) {
        let chars: Vec<char> = text.chars().filter(|c| !is_space(*c)).collect();
        return chars.windows(2).map(|pair| pair.iter().collect()).collect();
    }
    let singular = |word: &str| if word.len() > 3 { word.strip_suffix('s').unwrap_or(word) } else { word }.to_owned();
    WORD.find_iter(&text.to_lowercase()).map(|word| singular(word.as_str())).collect()
}

struct Word {
    weight: f64,
    /// The passages that hold it, and how often.
    places: Vec<(usize, f64)>,
}

pub struct Bm25 {
    words: HashMap<String, Word>,
    /// What a passage's length adds below the line.
    lengths: Vec<f64>,
}

impl Bm25 {
    pub fn new<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        let mut places: Vec<(String, Vec<(usize, f64)>)> = Vec::new(); // in the order they turn up: sums of fractions depend on it
        let mut known: HashMap<String, usize> = HashMap::new();
        let mut counts = Vec::new();
        for (passage, text) in texts.into_iter().enumerate() {
            let words = words(text);
            counts.push(words.len() as f64);
            for word in words {
                let at = *known.entry(word.clone()).or_insert_with(|| {
                    places.push((word, Vec::new()));
                    places.len() - 1
                });
                match places[at].1.last_mut() {
                    Some((last, count)) if *last == passage => *count += 1.0,
                    _ => places[at].1.push((passage, 1.0)),
                }
            }
        }
        let weight = |places: &[(usize, f64)]| {
            let with = places.len() as f64;
            (counts.len() as f64 - with + 0.5).ln() - (with + 0.5).ln()
        };
        let weights: Vec<f64> = places.iter().map(|(_, places)| weight(places)).collect();
        let floor = EPSILON * weights.iter().sum::<f64>() / weights.len().max(1) as f64;
        let mean = (counts.iter().sum::<f64>() / counts.len().max(1) as f64).max(f64::MIN_POSITIVE);
        Self {
            words: places.into_iter().zip(weights).map(|((word, places), weight)| (word, Word { weight: if weight < 0.0 { floor } else { weight }, places })).collect(),
            lengths: counts.iter().map(|count| K1 * (1.0 - B + B * count / mean)).collect(),
        }
    }

    /// One score per passage.
    pub fn scores(&self, query: &str) -> Vec<f64> {
        let mut scores = vec![0.0; self.lengths.len()];
        for word in words(query).iter().filter_map(|word| self.words.get(word)) {
            for (passage, count) in &word.places {
                scores[*passage] += word.weight * (count * (K1 + 1.0) / (count + self.lengths[*passage]));
            }
        }
        scores
    }
}
