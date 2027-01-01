//! A set of pages, kept as ranges: a book of a thousand pages stays small. Pages count from 0, as everywhere in the reader; only the text
//! form, the one of the core's `--pages` ("1,3,5-8", "5-", "-3"), counts from 1.

use std::ops::RangeInclusive;

/// Ranges in order that neither overlap nor touch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageSet(Vec<(usize, usize)>);

impl PageSet {
    pub fn whole(pages: usize) -> Self {
        Self(if pages > 0 { vec![(0, pages - 1)] } else { Vec::new() })
    }

    /// `None` when the text is not a list of pages. An empty text is the whole document; pages it does not have are left out.
    pub fn parse(spec: &str, pages: usize) -> Option<Self> {
        let text: String = spec.chars().filter(|c| !c.is_whitespace()).collect();
        if text.is_empty() {
            return Some(Self::whole(pages));
        }
        // A number too long for the type is a page far behind the last one.
        let number = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().unwrap_or(usize::MAX));
        let mut ranges = Vec::new();
        for part in text.split(',') {
            let (first, last) = match part.split_once('-') {
                None => (number(part)?, number(part)?),
                Some(("", "")) => return None,
                Some(("", last)) => (1, number(last)?),
                Some((first, "")) => (number(first)?, pages),
                Some((first, last)) => (number(first)?, number(last)?),
            };
            let (first, last) = (first.max(1), last.min(pages));
            if first <= last {
                ranges.push((first - 1, last - 1));
            }
        }
        Some(ranges.into_iter().collect())
    }

    /// `None` when every page is in the set, as the core writes it.
    pub fn to_spec(&self, pages: usize) -> Option<String> {
        if *self == Self::whole(pages) {
            return None;
        }
        let part = |(a, b): &(usize, usize)| if a == b { format!("{}", a + 1) } else { format!("{}-{}", a + 1, b + 1) };
        Some(self.0.iter().map(part).collect::<Vec<_>>().join(","))
    }

    pub fn has(&self, page: usize) -> bool {
        self.0.iter().any(|(a, b)| (*a..=*b).contains(&page))
    }

    pub fn has_all(&self, pages: RangeInclusive<usize>) -> bool {
        self.0.iter().any(|(a, b)| a <= pages.start() && pages.end() <= b)
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().flat_map(|(a, b)| *a..=*b)
    }

    pub fn len(&self) -> usize {
        self.0.iter().map(|(a, b)| b - a + 1).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn union(&self, other: &Self) -> Self {
        self.0.iter().chain(&other.0).copied().collect()
    }

    pub fn minus(&self, other: &Self) -> Self {
        let mut left = Vec::new();
        for (start, end) in &self.0 {
            let mut from = *start;
            for (a, b) in other.0.iter().filter(|(a, b)| b >= start && a <= end) {
                if *a > from {
                    left.push((from, a - 1));
                }
                from = b + 1;
            }
            if from <= *end {
                left.push((from, *end));
            }
        }
        left.into_iter().collect()
    }

    pub fn intersect(&self, other: &Self) -> Self {
        self.minus(&self.minus(other))
    }
}

/// First and last page of each range, in any order.
impl FromIterator<(usize, usize)> for PageSet {
    fn from_iter<T: IntoIterator<Item = (usize, usize)>>(ranges: T) -> Self {
        let mut ranges: Vec<_> = ranges.into_iter().filter(|(a, b)| a <= b).collect();
        ranges.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (a, b) in ranges {
            match merged.last_mut() {
                Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        Self(merged)
    }
}
