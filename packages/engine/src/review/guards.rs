//! What a reviewed or hand-edited translation must keep of its source.

use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::text::strip;

/// Placeholders and tags.
pub static STRICT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{v?\d+\}|\[\[.*?\]\]|%%.*?%%|<[^>]+>").expect("a valid pattern"));
pub static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:[.,]\d+)?").expect("a valid pattern"));

fn sorted<'a>(pattern: &Regex, text: &'a str) -> Vec<&'a str> {
    let mut found: Vec<&str> = pattern.find_iter(text).map(|found| found.as_str()).collect();
    found.sort_unstable();
    found
}

/// Whether a translation of one source can stand under the other: both have the same placeholders and tags. Marks of bold words in the text
/// of a picture do not count.
pub fn have_same_marks(a: &str, b: &str) -> bool {
    let plain = |text: &str| text.replace("<b>", "").replace("</b>", "");
    sorted(&STRICT, &plain(a)) == sorted(&STRICT, &plain(b))
}

/// Why a reviewed text is refused; `None` when it is good. It is compared with the source, because the draft may contain the very error to
/// correct.
///
/// In Japanese, full-width and ordinary digits are the same, and the length is compared with the draft: Vietnamese is about twice as long as
/// Japanese, so against the source nearly every good correction would fail. There only the lower bound stays, against empty answers.
pub fn refusal(source: &str, draft: &str, edited: &str, source_lang: &str) -> Option<String> {
    let japanese = source_lang == "ja";
    let fold = |text: &str| if japanese { text.nfkc().collect::<String>() } else { text.to_owned() };
    if sorted(&STRICT, edited) != sorted(&STRICT, draft) {
        return Some("placeholder".into());
    }
    let (source_digits, edited_digits, draft_digits) = (fold(source), fold(edited), fold(draft));
    let wanted = sorted(&NUMBER, &source_digits);
    if !source.is_empty() && sorted(&NUMBER, &edited_digits) != wanted && sorted(&NUMBER, &draft_digits) == wanted {
        return Some("numbers".into()); // the draft had the right numbers, the review broke them
    }
    let length = |text: &str| text.chars().count() as f64;
    let outside = |ratio: f64| !(0.5..=1.7).contains(&ratio);
    if japanese && !draft.is_empty() {
        let ratio = length(edited) / length(draft);
        if outside(ratio) {
            return Some(format!("length ratio {ratio:.2} vs draft"));
        }
        let ratio = length(edited) / length(source);
        return (!source.is_empty() && ratio < 0.5).then(|| format!("length ratio {ratio:.2} vs source"));
    }
    let ratio = length(edited) / length(if source.is_empty() { draft } else { source }).max(1.0);
    outside(ratio).then(|| format!("length ratio {ratio:.2} vs source"))
}

/// The numbers of a text without their separators: 3.5 or 3,5 may be written either way, and ４ counts as 4.
fn digits(text: &str) -> Vec<String> {
    let text: String = STRICT.replace_all(text, " ").nfkc().collect();
    let mut numbers: Vec<String> = NUMBER.find_iter(&text).map(|number| number.as_str().replace(['.', ','], "")).collect();
    numbers.sort_unstable();
    numbers
}

/// Why a translation written by the user cannot be used; `None` when it can. Placeholders and tags must stay as in the source, because
/// BabelDOC makes the formulas and styles from them, and numbers must keep their digits.
pub fn override_problem(source: Option<&str>, text: &str) -> Option<&'static str> {
    if strip(text).is_empty() {
        return Some("bản dịch rỗng");
    }
    let source = source?;
    if sorted(&STRICT, text) != sorted(&STRICT, source) {
        return Some("placeholder hoặc thẻ khác chữ nguồn");
    }
    (digits(text) != digits(source)).then_some("số khác chữ nguồn")
}
