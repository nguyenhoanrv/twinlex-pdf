//! Repairs the errors that keep coming back in translations from Japanese, and that model and review tend to miss.
//!
//! Each rule touches only a place the source proves wrong:
//!   - a changed decimal (2.1 became 2.0): the source has exactly one the translation lacks, and the translation exactly one unknown with the
//!     same whole part;
//!   - "năm", "Chú thích", "mục"... glued to a number, because BabelDOC puts the word and the number into two styles;
//!   - items "(1) ... (2) ..." glued to the word before, because Japanese breaks lines without a space.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use fancy_regex::Regex;
use twinlex_contracts::cjk::is_cjk;
use unicode_normalization::UnicodeNormalization;

const TAG: &str = r"(?:</?style[^>]*>)";
const LABELS: &str = "năm|tháng|ngày|thích|mục|hình|bảng|trang|chương|phần|bước|lần|số";

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

static DECIMAL: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?<![\d.])\d+\.\d+(?![\d.]*\d)"));
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| pattern(r"<[^>]+>|\{v\d+\}"));
static LABEL_NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"(?<![A-Za-zÀ-ỹ])({LABELS})((?:{TAG})*)(?=\d)")));
static ITEM: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"(.)\s*(?:{TAG}\s*)?\(\s*\d{{1,2}}\s*\)\s")));
static ITEM_TAGGED: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"(?<=[^\s>])({TAG})(?=\(\d{{1,2}}\)\s)")));
static ITEM_PLAIN: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?<=[^\s(>])(\(\d{1,2}\) )(?=[A-ZÀ-Ỵ])"));

/// How often each decimal of `text` occurs.
fn decimals(text: &str) -> BTreeMap<String, i64> {
    let text: String = PLACEHOLDER.replace_all(text, " ").nfkc().collect();
    let mut counts = BTreeMap::new();
    for found in DECIMAL.find_iter(&text).flatten() {
        *counts.entry(found.as_str().to_owned()).or_default() += 1;
    }
    counts
}

/// What `a` has more often than `b`, and how much more.
fn surplus(a: &BTreeMap<String, i64>, b: &BTreeMap<String, i64>) -> Vec<(String, i64)> {
    a.iter().map(|(text, count)| (text.clone(), count - b.get(text).unwrap_or(&0))).filter(|(_, more)| *more > 0).collect()
}

/// The three characters before `at`.
fn before(text: &str, at: usize) -> &str {
    let start = text[..at].char_indices().rev().nth(2).map_or(0, |(start, _)| start);
    &text[start..at]
}

/// The corrected translation and the reason. The unknown number may also be right somewhere ("Apache-2.0"), so only a place is changed that
/// does not look like one of the source, and only when there is exactly one.
fn repair_decimal(source: &str, output: &str) -> Option<(String, String)> {
    let (wanted, found) = (decimals(source), decimals(output));
    let missing: Vec<_> = surplus(&wanted, &found).into_iter().filter(|(text, _)| !output.contains(&text.replace('.', ","))).collect();
    let extra = surplus(&found, &wanted);
    let ([(want, 1)], [(got, 1)]) = (missing.as_slice(), extra.as_slice()) else { return None };
    if want.split('.').next() != got.split('.').next() {
        return None;
    }
    let places = pattern(&format!(r"(?<![\d.]){}(?![\d.]*\d)", regex::escape(got)));
    let source: String = source.nfkc().collect();
    let in_source: Vec<&str> = places.find_iter(&source).flatten().map(|place| before(&source, place.start())).collect();
    let mut wrong = places.find_iter(output).flatten().filter(|place| !in_source.contains(&before(output, place.start())));
    let (place, None) = (wrong.next()?, wrong.next()) else { return None };
    let text = format!("{}{want}{}", &output[..place.start()], &output[place.end()..]);
    Some((text, format!("số {got} sửa thành {want} theo nguồn")))
}

/// Applies every rule to one translation; returns it with the reasons for what was changed.
pub fn repair_from_japanese(source: &str, output: &str) -> (String, Vec<String>) {
    let (mut text, mut reasons) = (output.to_owned(), Vec::new());
    if let Some((repaired, reason)) = repair_decimal(source, output) {
        text = repaired;
        reasons.push(reason);
    }
    let spaced = LABEL_NUMBER.replace_all(&text, "$1 $2").into_owned();
    if spaced != text {
        reasons.push("thêm dấu cách giữa chữ và số bị tách style".into());
        text = spaced;
    }
    let item_after_japanese = ITEM.captures_iter(source).flatten().any(|found| found[1].chars().next().is_some_and(is_cjk));
    if item_after_japanese {
        let listed = ITEM_PLAIN.replace_all(&ITEM_TAGGED.replace_all(&text, " $1"), " $1").into_owned();
        if listed != text {
            reasons.push("thêm dấu cách trước mục liệt kê".into());
            text = listed;
        }
    }
    (text, reasons)
}
