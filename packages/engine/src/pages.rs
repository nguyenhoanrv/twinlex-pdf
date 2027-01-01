//! Reads a `--pages` text with the syntax of BabelDOC: "1,3,5-8", "5-" (to the end), "-3" (from page 1).
//!
//! Every function takes `total`, the number of pages of the document, and clamps to it first, so "1-999999999" is no long loop. Sets hold
//! page indexes, which start at 0.

use std::collections::BTreeSet;
use std::num::IntErrorKind;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PagesError {
    #[error("khoảng trang rỗng trong \"{0}\"")]
    EmptyRange(String),
    #[error("số trang không hợp lệ: \"{0}\"")]
    NotANumber(String),
}

/// The number in `text`; one too large for a number is as good as the largest.
fn number(text: &str) -> Result<i64, PagesError> {
    text.parse().or_else(|e: std::num::ParseIntError| match e.kind() {
        IntErrorKind::PosOverflow => Ok(i64::MAX),
        IntErrorKind::NegOverflow => Ok(i64::MIN),
        _ => Err(PagesError::NotANumber(text.to_owned())),
    })
}

/// The pages of `spec`, without those outside the document; `None` when it does not restrict them.
pub fn parse(spec: Option<&str>, total: usize) -> Result<Option<BTreeSet<usize>>, PagesError> {
    let Some(spec) = spec.filter(|spec| !spec.trim().is_empty()) else { return Ok(None) };
    let last_page = i64::try_from(total).unwrap_or(i64::MAX);
    let mut chosen = BTreeSet::new();
    for part in spec.split(',').map(str::trim) {
        if part.is_empty() {
            return Err(PagesError::EmptyRange(spec.to_owned()));
        }
        let (first, last) = match part.split_once('-').map(|(first, last)| (first.trim(), last.trim())) {
            Some((first, last)) => {
                (if first.is_empty() { 1 } else { number(first)? }, if last.is_empty() { last_page } else { number(last)? })
            }
            None => (number(part)?, number(part)?),
        };
        chosen.extend((first.max(1)..=last.min(last_page)).map(|page| page as usize - 1));
    }
    Ok(Some(chosen))
}

/// The shortest text for a set of pages: [0, 1, 2, 3] is "1-4", [0, 2, 3] is "1,3-4".
pub fn to_spec(pages: &BTreeSet<usize>) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for page in pages.iter().map(|index| index + 1) {
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == page => *last = page,
            _ => ranges.push((page, page)),
        }
    }
    let texts = ranges.iter().map(|(first, last)| if first == last { first.to_string() } else { format!("{first}-{last}") });
    texts.collect::<Vec<_>>().join(",")
}

/// The pages `spec` covers; no `spec` means the whole document.
pub fn covered(spec: Option<&str>, total: usize) -> Result<BTreeSet<usize>, PagesError> {
    Ok(parse(spec, total)?.unwrap_or_else(|| (0..total).collect()))
}

/// The `pages` of `result.json`: `None` when the whole document is covered.
pub fn canonical(pages: &BTreeSet<usize>, total: usize) -> Option<String> {
    (!(0..total).all(|page| pages.contains(&page))).then(|| to_spec(pages))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(spec: &str, total: usize) -> Vec<usize> {
        parse(Some(spec), total).unwrap().unwrap().into_iter().collect()
    }

    #[test]
    fn ranges_are_read_and_clamped() {
        assert_eq!(pages("1-2", 10), [0, 1]);
        assert_eq!(pages("1,3,5-", 7), [0, 2, 4, 5, 6]);
        assert_eq!(pages("-3", 10), [0, 1, 2]);
        assert_eq!(pages("4", 10), [3]);
        assert_eq!(pages("8-12", 10), [7, 8, 9]);
        assert_eq!(pages(" 2 - 3 , 2", 7), [1, 2]);
        assert_eq!(pages("5-999999999", 6), [4, 5]);
        assert_eq!(pages("5-99999999999999999999", 6), [4, 5]);
        assert_eq!(pages("0,9,4-2", 6), [] as [usize; 0]);
        assert_eq!(parse(None, 10), Ok(None));
        assert_eq!(parse(Some(""), 10), Ok(None));
    }

    #[test]
    fn a_wrong_text_is_refused() {
        assert_eq!(parse(Some("1,,2"), 6).unwrap_err().to_string(), "khoảng trang rỗng trong \"1,,2\"");
        assert!(parse(Some("a-2"), 6).is_err());
    }

    #[test]
    fn a_set_is_written_as_ranges() {
        assert_eq!(to_spec(&[0, 1, 2, 3].into()), "1-4");
        assert_eq!(to_spec(&[3, 0, 2].into()), "1,3-4");
        assert_eq!(canonical(&(0..4).collect(), 4), None);
        assert_eq!(canonical(&[1].into(), 4).as_deref(), Some("2"));
        assert_eq!(covered(None, 3).unwrap(), (0..3).collect());
    }
}
