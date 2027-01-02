//! What the core accepts as a translation of a paragraph. It checks an edit with `review::guards::override_problem`, and one it refuses silently gives
//! way to the machine translation, so the app has to refuse the same ones when they are saved. Both run the cases of
//! `packages/contracts/fixtures/override-guard-cases.json`.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization as _;

/// Formulas (`{v1}`), style tags (`<style id='2'>`, `<b>`) and the markers of the core.
static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{v?\p{Nd}+\}|\[\[[^\n]*?\]\]|%%[^\n]*?%%|<[^>]+>").expect("a valid pattern"));
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Nd}+(?:[.,]\p{Nd}+)?").expect("a valid pattern"));

/// Python's `str.isspace`.
fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Python's `str.strip`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// The key two spellings of a term share: the core's `glossary.norm`.
pub fn norm_term(term: &str) -> String {
    term.to_lowercase().split(is_space).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

pub fn token_ranges(text: &str) -> impl Iterator<Item = Range<usize>> {
    TOKEN.find_iter(text).map(|found| found.range())
}

pub fn tokens(text: &str) -> Vec<&str> {
    TOKEN.find_iter(text).map(|found| found.as_str()).collect()
}

/// Full-width digits count as plain ones, as the core has it.
fn numbers(text: &str) -> Vec<String> {
    let plain: String = TOKEN.replace_all(text, " ").nfkc().collect();
    NUMBER.find_iter(&plain).map(|found| found.as_str().to_owned()).collect()
}

/// The decimal comma or point may change.
fn digits(number: &str) -> String {
    number.replace(['.', ','], "")
}

/// Why an edit cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Empty,
    Tokens,
    Numbers,
}

impl Problem {
    /// The core's words for it.
    pub fn code(self) -> &'static str {
        match self {
            Problem::Empty => "bản dịch rỗng",
            Problem::Tokens => "placeholder hoặc thẻ khác chữ nguồn",
            Problem::Numbers => "số khác chữ nguồn",
        }
    }
}

/// What is missing from an edit, and what it has too much.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    pub missing: Vec<String>,
    pub extra: Vec<String>,
}

impl Difference {
    fn is_none(&self) -> bool {
        self.missing.is_empty() && self.extra.is_empty()
    }

    /// Between two lists in which order does not matter. Things with the same `key` are the same.
    fn of(source: Vec<String>, text: Vec<String>, key: impl Fn(&str) -> String) -> Self {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for thing in &text {
            *counts.entry(key(thing)).or_default() += 1;
        }
        let mut take = |thing: &String| counts.get_mut(&key(thing)).filter(|n| **n > 0).map(|n| *n -= 1).is_none();
        let missing: Vec<String> = source.iter().filter(|thing| take(thing)).cloned().collect();
        let mut left: HashMap<String, usize> = HashMap::new();
        for thing in &source {
            *left.entry(key(thing)).or_default() += 1;
        }
        let extra = text.into_iter().filter(|thing| left.get_mut(&key(thing)).filter(|n| **n > 0).map(|n| *n -= 1).is_none()).collect();
        Self { missing, extra }
    }

    pub fn of_tokens(source: &str, text: &str) -> Self {
        let owned = |text| tokens(text).into_iter().map(str::to_owned).collect();
        Self::of(owned(source), owned(text), str::to_owned)
    }

    pub fn of_numbers(source: &str, text: &str) -> Self {
        Self::of(numbers(source), numbers(text), digits)
    }
}

/// Placeholders, tags and digits have to stay as they are in the source text; the order may change.
pub fn problem(source: &str, text: &str) -> Option<Problem> {
    if strip(text).is_empty() {
        Some(Problem::Empty)
    } else if !Difference::of_tokens(source, text).is_none() {
        Some(Problem::Tokens)
    } else if !Difference::of_numbers(source, text).is_none() {
        Some(Problem::Numbers)
    } else {
        None
    }
}

/// `problem` in words for the user, with what is missing or too much.
pub fn explain(source: &str, text: &str) -> Option<String> {
    let several = |list: &[String]| if list.len() > 1 { "các số" } else { "số" };
    Some(match problem(source, text)? {
        Problem::Empty => "Bản dịch đang trống. Gõ nội dung hoặc bấm Hủy để giữ bản cũ.".into(),
        Problem::Tokens => {
            let Difference { missing, extra } = Difference::of_tokens(source, text);
            let missing = (!missing.is_empty()).then(|| format!("đang thiếu {}", missing.join(", ")));
            let extra = (!extra.is_empty()).then(|| format!("có thêm {} không có trong chữ gốc", extra.join(", ")));
            let parts: Vec<String> = missing.into_iter().chain(extra).collect();
            format!("Ký hiệu công thức và thẻ kiểu chữ phải giữ đúng như chữ gốc: {}. Lõi dùng chúng để dựng lại trang, nên chưa lưu được.", parts.join("; "))
        }
        Problem::Numbers => {
            let Difference { missing, extra } = Difference::of_numbers(source, text);
            let missing = (!missing.is_empty()).then(|| format!("Thiếu {} {} có trong bản gốc", several(&missing), missing.join(", ")));
            let extra = (!extra.is_empty()).then(|| {
                let start = if missing.is_some() { "có" } else { "Có" };
                format!("{start} thêm {} {} không có trong bản gốc", several(&extra), extra.join(", "))
            });
            let parts: Vec<String> = missing.into_iter().chain(extra).collect();
            format!("{}. Giữ nguyên các con số để lõi nhận chỗ sửa (đổi dấu thập phân hay dấu hàng nghìn, như 3.5 thành 3,5, thì được).", parts.join("; "))
        }
    })
}

/// What a placeholder or tag is shown as.
pub fn token_label(token: &str) -> String {
    let number = || token.chars().filter(char::is_ascii_digit).collect::<String>();
    match token {
        "<b>" => "B".into(),
        "</b>" => "/B".into(),
        _ if token.starts_with('{') => format!("ƒ{}", token.trim_matches(['{', '}', 'v'])),
        _ if token.starts_with("</style") => "/kiểu".into(),
        _ if token.starts_with("<style") => format!("kiểu {}", number()),
        _ => {
            let flat = token.split_whitespace().collect::<Vec<_>>().join(" ");
            if flat.chars().count() > 18 { flat.chars().take(17).chain(['…']).collect() } else { flat }
        }
    }
}

/// The core's raw text for reading: without tags, formulas as their labels.
pub fn readable(raw: &str) -> String {
    let text = TOKEN.replace_all(raw, |found: &regex::Captures| if found[0].starts_with('<') { String::new() } else { token_label(&found[0]) });
    text.split([' ', '\t']).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ").trim().to_owned()
}
