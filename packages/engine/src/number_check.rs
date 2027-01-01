//! Numbers of a source paragraph that its translation no longer has.
//!
//! Compared by value, not by spelling: "4.5 million" is "4,5 triệu", "1,000" is "1.000", "36M" is "36 triệu", "1億2000万" is "120 triệu".
//! The check runs one way only, from the digits of the source to the translation. A translation may well write digits the source spells out
//! ("five" -> "5", "March" -> "tháng 3"), so an extra number is no sign of an error.

use std::sync::LazyLock;

use bigdecimal::{BigDecimal, Zero};
use fancy_regex::Regex as Lookaround;
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::text::strip;

type Values = Vec<BigDecimal>;
/// Digits as written, and the power of ten of the scale word after them.
type Part = (String, i64);

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

fn lookaround(text: &str) -> Lookaround {
    Lookaround::new(text).expect("a valid pattern")
}

static TAGS: LazyLock<Regex> = LazyLock::new(|| pattern(r"\{v?\d+\}|\[\[.*?\]\]|%%.*?%%|<[^>]+>"));
static TOKEN: LazyLock<Regex> = LazyLock::new(|| pattern(r"\d+(?:[.,]\d+)*"));
static DIGITS: LazyLock<Regex> = LazyLock::new(|| pattern(r"\d+"));
/// "1 000" with a non-breaking or thin space; an ordinary space is not taken for a thousands separator.
static GROUP_SPACE: LazyLock<Lookaround> = LazyLock::new(|| lookaround(r"(?<=\d)[\x{a0}\x{2009}\x{202f}](?=\d{3}(?!\d))"));

const SCALES: [(&str, i64); 21] = [
    ("nghìn tỷ", 12),
    ("nghìn tỉ", 12),
    ("ngàn tỷ", 12),
    ("ngàn tỉ", 12),
    ("nghìn", 3),
    ("ngàn", 3),
    ("vạn", 4),
    ("triệu", 6),
    ("tỷ", 9),
    ("tỉ", 9),
    ("thousand", 3),
    ("million", 6),
    ("billion", 9),
    ("trillion", 12),
    ("bn", 9),
    ("mn", 6),
    ("千", 3),
    ("万", 4),
    ("億", 8),
    ("兆", 12),
    ("", 0),
];
/// Only glued to the number: "36M", not "3 m".
const LETTER_SCALES: [(&str, i64); 5] = [("K", 3), ("k", 3), ("M", 6), ("B", 9), ("T", 12)];
static SCALE: LazyLock<Lookaround> = LazyLock::new(|| {
    let mut words: Vec<&str> = SCALES.iter().map(|(word, _)| *word).filter(|word| word.chars().count() > 1).collect();
    words.sort_by_key(|word| std::cmp::Reverse(word.chars().count()));
    lookaround(&format!(r"(?i)^(?:[KkMBT](?![\w-])|\s*(?:{})s?(?!\w)|\s*[千万億兆])", words.join("|")))
});

/// Numbers a Vietnamese sentence may spell out. "năm" also means "year", so it counts only where it cannot be one.
const VI_WORDS: [(&str, u32); 21] = [
    ("không", 0),
    ("một", 1),
    ("hai", 2),
    ("ba", 3),
    ("bốn", 4),
    ("tư", 4),
    ("năm", 5),
    ("sáu", 6),
    ("bảy", 7),
    ("tám", 8),
    ("chín", 9),
    ("mười", 10),
    ("mười một", 11),
    ("mười hai", 12),
    ("nhất", 1),
    ("nhì", 2),
    ("đầu tiên", 1),
    ("thập kỷ", 10),
    ("thập niên", 10),
    ("thế kỷ", 100),
    ("", 0),
];
static VI_WORD: LazyLock<Lookaround> = LazyLock::new(|| {
    let mut words: Vec<&str> = VI_WORDS.iter().map(|(word, _)| *word).filter(|word| !word.is_empty()).collect();
    words.sort_by_key(|word| std::cmp::Reverse(word.chars().count()));
    lookaround(&format!(r"(?i)(?<!\w)(?:{})(?!\w)", words.join("|")))
});
static YEAR_WORD: LazyLock<Lookaround> = LazyLock::new(|| {
    lookaround(
        r"(?i)(?:(?:mỗi|hằng|hàng|trong|vào|từ|đến|cuối|giữa|đầu|các|những)\s+năm(?!\w))|năm(?=\s*(?:\d|nay|trước|sau|qua))",
    )
});
static MONTHS: LazyLock<Vec<Lookaround>> = LazyLock::new(|| {
    let names =
        ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    names.iter().map(|name| lookaround(&format!(r"(?i)(?<!\w){name}(?!\w)"))).collect()
});
/// "LAION-5B", "GPT-4": a name, which a translation may mention fewer times.
static NAMED: LazyLock<Regex> = LazyLock::new(|| pattern(r"[A-Za-z]-?$"));
/// "1990s", "1990年代" -> "thập niên 90".
static DECADE: LazyLock<Lookaround> = LazyLock::new(|| lookaround(r"^\s?(?:s(?!\w)|年代)"));
static TENTHS: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*割"));
const ERAS: [(&str, u32); 5] = [("令和", 2018), ("平成", 1988), ("昭和", 1925), ("大正", 1911), ("明治", 1867)];

fn found(pattern: &Lookaround, text: &str) -> Option<String> {
    pattern.find(text).ok().flatten().map(|found| found.as_str().to_owned())
}

fn decimal(digits: &str) -> BigDecimal {
    // `\d` also finds the digits of other scripts
    let digits: String = digits.chars().map(|c| if c == '.' { c } else { ascii_digit(c) }).collect();
    digits.parse::<BigDecimal>().unwrap_or_default().normalized()
}

/// NFKC has turned full-width digits into ordinary ones; what is left of other scripts has its digits in blocks of ten.
fn ascii_digit(c: char) -> char {
    if c.is_ascii_digit() {
        return c;
    }
    let first = (0..10).rev().filter_map(|back| char::from_u32(c as u32 - back)).find(|first| first.is_numeric()).unwrap_or(c);
    char::from_digit(c as u32 - first as u32, 10).unwrap_or('0')
}

#[derive(Clone, Copy)]
enum Way {
    English,
    Vietnamese,
}

/// The value of `token` read one way; `None` when that way cannot write it.
fn value_of(token: &str, way: Way) -> Option<BigDecimal> {
    let (thousands, point) = match way {
        Way::English => (',', '.'),
        Way::Vietnamese => ('.', ','),
    };
    let (whole, fraction) = match token.split_once(point) {
        Some((_, fraction)) if fraction.contains([thousands, point]) => return None,
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (token, None),
    };
    let mut groups = whole.split(thousands);
    let first = groups.next()?;
    let rest: Vec<&str> = groups.collect();
    if !rest.is_empty() && (first.chars().count() > 3 || rest.iter().any(|group| group.chars().count() != 3)) {
        return None;
    }
    let whole = format!("{first}{}", rest.concat());
    Some(decimal(&fraction.map_or(whole.clone(), |fraction| format!("{whole}.{fraction}"))))
}

/// The power of ten of the scale word at the start of `after`, and its length; zeros when there is none.
fn scale_of(after: &str) -> (i64, usize) {
    let Some(word) = found(&SCALE, after) else { return (0, 0) };
    if let Some((_, power)) = LETTER_SCALES.iter().find(|(letter, _)| *letter == word) {
        return (*power, word.len());
    }
    let lower = strip(&word).to_lowercase();
    let known = |name: &str| SCALES.iter().find(|(scale, _)| !name.is_empty() && *scale == name).map(|(_, power)| *power);
    match known(&lower).or_else(|| known(lower.trim_end_matches('s'))) {
        Some(power) => (power, word.len()),
        None => (0, 0),
    }
}

struct Number {
    spelled: String,
    start: usize,
    /// More than one is a compound such as 1億2000万 or "1 triệu 200 nghìn", whose value is the sum.
    parts: Vec<Part>,
}

impl Number {
    fn end(&self) -> usize {
        self.start + self.spelled.len()
    }

    fn total(&self, way: Way) -> Option<BigDecimal> {
        let values = self.parts.iter().map(|(token, power)| Some(value_of(token, way)? * BigDecimal::new(1.into(), -power)));
        Some(values.sum::<Option<BigDecimal>>()?.normalized())
    }

    /// The value of the digits without a glued letter: the "m" of "10m" may be metres, which a translation may write "10M".
    fn as_written(&self, way: Way) -> Option<BigDecimal> {
        let glued = LETTER_SCALES.iter().any(|(letter, _)| self.spelled.ends_with(letter));
        match self.parts.as_slice() {
            [(token, power)] if glued && *power != 0 => value_of(token, way),
            _ => None,
        }
    }

    fn is_named(&self, text: &str) -> bool {
        let before = text[..self.start].char_indices().rev().nth(1).map_or(0, |(at, _)| at);
        NAMED.is_match(&text[before..self.start])
    }
}

fn numbers(text: &str) -> Vec<Number> {
    let mut all: Vec<Number> = Vec::new();
    let (mut previous_end, mut previous_power) = (0, 0);
    for token in TOKEN.find_iter(text) {
        let (power, length) = scale_of(&text[token.end()..]);
        let (end, part) = (token.end() + length, (token.as_str().to_owned(), power));
        let joins = previous_power != 0 && power < previous_power && strip(&text[previous_end..token.start()]).is_empty();
        match all.last_mut().filter(|_| joins) {
            Some(number) => {
                number.spelled = text[number.start..end].to_owned();
                number.parts.push(part);
            }
            None => all.push(Number { spelled: text[token.start()..end].to_owned(), start: token.start(), parts: vec![part] }),
        }
        (previous_end, previous_power) = (end, power);
    }
    all
}

fn clean(text: &str) -> String {
    // before NFKC, which turns those spaces into ordinary ones
    let grouped = GROUP_SPACE.replace_all(text, "");
    TAGS.replace_all(&grouped.nfkc().collect::<String>(), " ").into_owned()
}

/// A number the translation has to keep: how it is spelled, the values that stand for it, and whether it belongs to a name.
struct Needed {
    spelled: String,
    values: Values,
    named: bool,
}

fn needed_numbers(source: &str, source_lang: &str) -> Vec<Needed> {
    let text = clean(source);
    let mut needed = Vec::new();
    for number in numbers(&text) {
        let named = number.is_named(&text);
        let Some(value) = number.total(Way::English) else {
            // "1,2" in a citation or "3.1.4": the parts are numbers of their own
            for part in number.parts.iter().flat_map(|(token, _)| DIGITS.find_iter(token)) {
                needed.push(Needed { spelled: part.as_str().to_owned(), values: vec![decimal(part.as_str())], named });
            }
            continue;
        };
        let mut values = vec![value.clone()];
        values.extend(number.as_written(Way::English));
        let after = &text[number.end()..];
        if (BigDecimal::from(1900)..BigDecimal::from(2100)).contains(&value) && found(&DECADE, after).is_some() {
            values.push((&value % BigDecimal::from(100)).normalized());
        }
        if source_lang == "ja" {
            if TENTHS.is_match(after) {
                values.push((&value * BigDecimal::from(10)).normalized()); // tenths: 6割 is 60 %
            }
            let before = text[..number.start].char_indices().rev().nth(3).map_or(0, |(at, _)| at);
            let before = text[before..number.start].trim_end();
            values.extend(ERAS.iter().filter(|(era, _)| before.ends_with(era)).map(|(_, base)| (&value + BigDecimal::from(*base)).normalized()));
        }
        needed.push(Needed { spelled: strip(&number.spelled).to_owned(), values, named });
    }
    needed
}

fn meet(a: &[BigDecimal], b: &[BigDecimal]) -> bool {
    a.iter().any(|value| b.contains(value))
}

/// Removes the first number of `pool` that can be one of `values`.
fn take(pool: &mut Vec<Values>, values: &[BigDecimal]) -> bool {
    let at = pool.iter().position(|have| meet(have, values));
    at.map(|at| pool.remove(at)).is_some()
}

#[derive(Default)]
struct Translated {
    /// The possible values of each number the translation writes.
    wholes: Vec<Values>,
    /// The same for numbers inside names.
    names: Vec<Values>,
    /// The parts of what may be a list or a version.
    pieces: Values,
}

fn translated_numbers(output: &str) -> Translated {
    let text = clean(output);
    let mut all = Translated::default();
    for number in numbers(&text) {
        let ways = [Way::English, Way::Vietnamese];
        let mut values: Values = ways.iter().filter_map(|way| number.total(*way)).collect();
        values.extend(ways.iter().filter_map(|way| number.as_written(*way)));
        if !values.is_empty() {
            if number.is_named(&text) { all.names.push(values) } else { all.wholes.push(values) }
        }
        for (token, _) in &number.parts {
            let pieces: Values = DIGITS.find_iter(token).map(|piece| decimal(piece.as_str())).collect();
            if pieces.len() > 1 {
                all.pieces.extend(pieces);
            }
        }
    }
    let spelled_out = YEAR_WORD.replace_all(&text, " ");
    for word in VI_WORD.find_iter(&*spelled_out).flatten() {
        let word = word.as_str().to_lowercase();
        let value = VI_WORDS.iter().find(|(name, _)| *name == word).map_or(BigDecimal::zero(), |(_, value)| (*value).into());
        all.wholes.push(vec![value.normalized()]);
    }
    for (month, name) in (1u32..).zip(MONTHS.iter()) {
        if found(name, &text).is_some() {
            all.wholes.push(vec![BigDecimal::from(month).normalized()]);
        }
    }
    all
}

/// The numbers of `source`, as written there, that `output` has no equal value for; none when all are there.
pub fn missing_numbers(source: &str, output: &str, source_lang: &str) -> Vec<String> {
    let needed = needed_numbers(source, source_lang);
    if needed.is_empty() {
        return Vec::new();
    }
    let mut there = translated_numbers(output);
    let present: Values = there.pieces.iter().chain(there.wholes.iter().chain(&there.names).flatten()).cloned().collect();
    let mut missing: Vec<String> = Vec::new();
    for name in needed.iter().filter(|number| number.named) {
        if !meet(&name.values, &present) {
            missing.push(name.spelled.clone());
        }
        take(&mut there.names, &name.values); // what stands for a name is not there for another number
    }
    for number in needed.into_iter().filter(|number| !number.named) {
        if take(&mut there.wholes, &number.values) || take(&mut there.names, &number.values) {
            continue;
        }
        match there.pieces.iter().position(|piece| number.values.contains(piece)) {
            Some(at) => drop(there.pieces.remove(at)),
            None => missing.push(number.spelled),
        }
    }
    missing
}
