//! Finds the paragraphs of a translation again after their page was read once more. Another reading differs in a few letters, and a text that
//! differs has another key: the translation that was paid for and the edit of the user would not be found.
//!
//! The same place on the same page of the same PDF holds the same paragraph when the text is nearly equal. Anything less certain is no match:
//! a wrong one would put a translation under another text.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::ocr::Bounds;
use crate::paragraphs::place_in;

/// The smaller of two places lies by this share in the other.
const MIN_OVERLAP: f64 = 0.5;
/// Of the letters, without blanks and case.
const MIN_LIKENESS: f64 = 0.9;

/// A paragraph of the map.
#[derive(Clone, Debug, PartialEq)]
pub struct FormerParagraph {
    pub id: String,
    pub key: String,
    /// As one reads it.
    pub text: String,
    /// As the model got it.
    pub raw: String,
    place: Bounds,
    letters: String,
}

/// The paragraphs of the translation that a run changes.
#[derive(Default)]
pub struct FormerParagraphs {
    by_page: HashMap<usize, Vec<FormerParagraph>>,
    keys: HashSet<String>,
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

fn is_over(a: &Bounds, b: &Bounds) -> bool {
    let area = |b: &Bounds| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let both = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    both[0] < both[2] && both[1] < both[3] && area(&both) >= MIN_OVERLAP * area(a).min(area(b))
}

fn lies_over(former: &FormerParagraph, places: &[Bounds; 2]) -> bool {
    places.iter().any(|place| is_over(&former.place, place))
}

impl FormerParagraphs {
    pub fn new<'a>(records: impl IntoIterator<Item = &'a Value>) -> Self {
        let mut all = Self::default();
        for record in records {
            let text = |name: &str| record[name].as_str().unwrap_or_default().to_owned();
            let page = record["page"].as_u64().and_then(|page| (page as usize).checked_sub(1));
            let (Some(page), Some(place)) = (page, place_in(record)) else { continue };
            let found = FormerParagraph {
                id: text("id"),
                key: text("source_key"),
                raw: text("src_raw"),
                place,
                letters: letters(&text("src_text")),
                text: text("src_text"),
            };
            all.keys.insert(found.key.clone());
            all.by_page.entry(page).or_default().push(found);
        }
        all
    }

    /// Whether the translation has a paragraph with this key anywhere.
    pub fn has(&self, key: &str) -> bool {
        self.keys.contains(key)
    }

    /// The paragraph with this key on a page (from 0).
    pub fn on_page(&self, page: usize, key: &str) -> Option<&FormerParagraph> {
        self.by_page.get(&page)?.iter().find(|former| former.key == key)
    }

    /// For each text on a page (from 0) the former paragraph it is. It comes with its place, as the map has places. A page that is stored on
    /// its side has two: where the text lies in the file, and where on the page as it is shown, which an older program noted instead.
    pub fn find(&self, page: usize, new: &[([Bounds; 2], &str)]) -> Vec<Option<&FormerParagraph>> {
        let Some(former) = self.by_page.get(&page) else { return vec![None; new.len()] };
        let new: Vec<(&[Bounds; 2], String)> = new.iter().map(|(places, text)| (places, letters(text))).collect();
        let mut found: Vec<Option<&FormerParagraph>> = vec![None; new.len()];
        // texts that are the same leave no doubt, and are no candidates for another one
        let mut left: Vec<&FormerParagraph> = former.iter().collect();
        for ((places, text), found) in new.iter().zip(&mut found) {
            if let Some(at) = left.iter().position(|former| former.letters == *text && lies_over(former, places)) {
                *found = Some(left.remove(at));
            }
        }
        let is_like = |former: &FormerParagraph, (places, text): &(&[Bounds; 2], String)| {
            lies_over(former, places) && strsim::normalized_levenshtein(&former.letters, text) >= MIN_LIKENESS
        };
        let open: Vec<usize> = (0..new.len()).filter(|n| found[*n].is_none()).collect();
        let pairs: Vec<(usize, &FormerParagraph)> =
            open.iter().flat_map(|n| left.iter().filter(|former| is_like(former, &new[*n])).map(|former| (*n, *former))).collect();
        for (n, former) in &pairs {
            if pairs.iter().filter(|(other, _)| other == n).count() == 1 && pairs.iter().filter(|(_, other)| std::ptr::eq(*other, *former)).count() == 1 {
                found[*n] = Some(former);
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TEXT: &str = "The dominant sequence transduction models are based on complex recurrent networks";

    fn record(page: u64, place: Bounds, text: &str) -> Value {
        json!({"id": format!("p{page}-{text}"), "page": page, "src_box": place, "src_text": text, "src_raw": text, "source_key": text})
    }

    fn found(records: &[Value], page: usize, new: &[(Bounds, &str)]) -> Vec<Option<String>> {
        let new: Vec<_> = new.iter().map(|(place, text)| ([*place; 2], *text)).collect();
        FormerParagraphs::new(records).find(page, &new).into_iter().map(|former| former.map(|former| former.text.clone())).collect()
    }

    #[test]
    fn a_paragraph_is_known_by_its_place_and_nearly_the_same_text() {
        let (place, moved, below) = ([0.1, 0.2, 0.9, 0.3], [0.1, 0.21, 0.88, 0.3], [0.1, 0.4, 0.9, 0.5]);
        let read = TEXT.replace("sequence", "sequcnce").replace("based on", "basedon");
        let records = [record(1, place, TEXT), record(2, below, TEXT)];
        assert_eq!(found(&records, 0, &[(moved, &read)]), [Some(TEXT.to_owned())]);
        assert_eq!(found(&records, 0, &[(below, &read)]), [None], "another place");
        assert_eq!(found(&records, 2, &[(place, &read)]), [None], "another page");
        assert_eq!(found(&records, 0, &[(place, &TEXT[..60])]), [None], "a part of it");
    }

    #[test]
    fn a_page_on_its_side_has_two_places() {
        let (stored, shown) = ([0.38, 0.11, 0.51, 0.49], [0.51, 0.38, 0.89, 0.51]);
        for noted in [stored, shown] {
            let records = [record(1, noted, TEXT)];
            assert!(FormerParagraphs::new(&records).find(0, &[([stored, shown], &TEXT[..TEXT.len() - 2])])[0].is_some());
        }
    }

    #[test]
    fn a_doubt_is_no_match() {
        let (place, other) = ([0.1, 0.2, 0.9, 0.3], [0.1, 0.22, 0.9, 0.32]);
        let (one, two) = (format!("{TEXT} a"), format!("{TEXT} b"));
        let records = [record(1, place, &one), record(1, other, &two)];
        assert_eq!(found(&records, 0, &[(place, TEXT)]), [None], "two that it may be");
        assert_eq!(found(&records, 0, &[(place, &one), (other, TEXT)]), [Some(one.clone()), Some(two)], "one of them is taken");
        assert_eq!(found(&records[..1], 0, &[(place, TEXT), (other, TEXT)]), [None, None], "two that may be it");
    }
}
