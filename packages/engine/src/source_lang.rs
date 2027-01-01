//! The language of the document: English or Japanese; the translation is always Vietnamese.
//!
//! It is found once, at the start of a translation, by the share of kana and kanji among the letters of the text. The app follows the same
//! rule for what it shows; both are tested with packages/contracts/fixtures/source-lang-cases.json.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use crate::page_text::MIN_CHARS;

pub const ENGLISH: &str = "en";
pub const JAPANESE: &str = "ja";

/// Fewer letters are not enough evidence.
const MIN_LETTERS: usize = 200;
const SAMPLE_PAGES: usize = 10;
/// Kana among all letters.
const KANA_SHARE: f64 = 0.05;
/// Kana and kanji among all letters.
const CJK_SHARE: f64 = 0.2;

static KANA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Hiragana}\p{Katakana}ー]").expect("a valid pattern"));
static HAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Han}").expect("a valid pattern"));
static LATIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Latin}").expect("a valid pattern"));

/// The language cannot be told; the message is meant for the user.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct SourceLangError(pub &'static str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detection {
    Language(&'static str),
    /// With the number of letters there are.
    TooFewLetters(usize),
    /// Many Han characters but almost no kana: Chinese, or something else.
    OtherCjk,
}

pub fn detect(text: &str) -> Detection {
    let count = |script: &Regex| script.find_iter(text).count();
    let (kana, han) = (count(&KANA), count(&HAN));
    let letters = kana + han + count(&LATIN);
    let is_share = |part: usize, share: f64| part as f64 >= share * letters as f64;
    match () {
        () if letters < MIN_LETTERS => Detection::TooFewLetters(letters),
        () if !is_share(kana + han, CJK_SHARE) => Detection::Language(ENGLISH),
        () if is_share(kana, KANA_SHARE) => Detection::Language(JAPANESE),
        () => Detection::OtherCjk,
    }
}

/// Looks at the chosen pages (`None`: all) that have text, until there are enough letters.
pub fn detect_pages(pages: &[String], selected: Option<&BTreeSet<usize>>) -> Detection {
    let chosen = pages.iter().enumerate().filter(|(index, _)| selected.is_none_or(|selected| selected.contains(index)));
    let (mut text, mut found) = (String::new(), Detection::TooFewLetters(0));
    for (_, page) in chosen.filter(|(_, page)| page.trim().chars().count() >= MIN_CHARS).take(SAMPLE_PAGES) {
        text += page;
        text.push('\n');
        found = detect(&text);
        if !matches!(found, Detection::TooFewLetters(_)) {
            break;
        }
    }
    found
}

pub fn name(lang: &str) -> &'static str {
    if lang == JAPANESE { "tiếng Nhật" } else { "tiếng Anh" }
}

pub fn english_name(lang: &str) -> &'static str {
    if lang == JAPANESE { "Japanese" } else { "English" }
}

/// The first lines of BabelDOC's prompts.
pub fn system_prompt(lang: &str) -> &'static str {
    if lang == JAPANESE {
        include_str!("../../core/src/twinlex/prompts/system-vi.ja.txt")
    } else {
        include_str!("../../core/src/twinlex/prompts/system-vi.txt")
    }
}

/// The table of terms of AI and language technology that comes with the program.
pub fn core_table(lang: &str) -> &'static str {
    if lang == JAPANESE {
        include_str!("../../core/src/twinlex/data/ai-vi.ja.csv")
    } else {
        include_str!("../../core/src/twinlex/data/ai-vi.csv")
    }
}

/// The language to translate from, and how it was found. `log` tells the user when it is only assumed.
pub fn resolve(
    requested: Option<&'static str>,
    pages: &[String],
    selected: Option<&BTreeSet<usize>>,
    log: impl Fn(String),
) -> Result<(&'static str, &'static str), SourceLangError> {
    if let Some(lang) = requested {
        return Ok((lang, "chọn tay"));
    }
    match detect_pages(pages, selected) {
        Detection::Language(lang) => Ok((lang, "tự nhận")),
        Detection::OtherCjk => Err(SourceLangError(
            "PDF có nhiều chữ Hán nhưng gần như không có kana: có thể là tiếng Trung hay ngôn ngữ khác, chưa hỗ trợ. Nếu đúng là tiếng Nhật, \
             chọn --source-lang ja",
        )),
        Detection::TooFewLetters(letters) => {
            log(format!("== Quá ít chữ để nhận ngôn ngữ nguồn ({letters} chữ): dùng {}", name(ENGLISH)));
            Ok((ENGLISH, "mặc định"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATIN_TEXT: &str = "The method sends each paragraph to a small model. ";

    #[test]
    fn the_shared_cases() {
        let cases: serde_json::Value =
            serde_json::from_str(include_str!("../../contracts/fixtures/source-lang-cases.json")).unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let found = match detect(case["text"].as_str().unwrap()) {
                Detection::Language(lang) => Some(lang),
                _ => None,
            };
            assert_eq!(found, case["expect"].as_str(), "{}", case["name"]);
        }
    }

    #[test]
    fn pages_are_read_until_there_is_enough() {
        let (english, short, japanese) = (LATIN_TEXT.repeat(6), "Fig. 1".to_owned(), "大規模言語モデルの発展は目覚ましく".repeat(20));
        let pages = [short.clone(), english.clone(), japanese.clone()];
        assert_eq!(detect_pages(&pages, None), Detection::Language(ENGLISH), "the first page with enough letters decides");
        assert_eq!(detect_pages(&pages, Some(&[2].into())), Detection::Language(JAPANESE), "only the chosen pages");
        assert_eq!(detect_pages(&pages, Some(&[0].into())), Detection::TooFewLetters(0), "a page without text is not looked at");
        let sixty = vec!["a".repeat(60); 12];
        assert_eq!(detect_pages(&sixty[..3], None), Detection::TooFewLetters(180));
        assert_eq!(detect_pages(&sixty, None), Detection::Language(ENGLISH), "the letters of several pages count together");
    }

    #[test]
    fn what_cannot_be_told_is_said() {
        let resolve = |requested, page: &str| {
            let log = std::cell::RefCell::new(Vec::new());
            let found = resolve(requested, &[page.to_owned()], None, |line| log.borrow_mut().push(line));
            (found, log.into_inner())
        };
        assert_eq!(resolve(None, &LATIN_TEXT.repeat(6)), (Ok((ENGLISH, "tự nhận")), vec![]));
        let (found, log) = resolve(None, LATIN_TEXT);
        assert_eq!(found, Ok((ENGLISH, "mặc định")));
        assert!(log.len() == 1 && log[0].contains("Quá ít chữ"));
        let chinese = "大型语言模型的发展令人瞩目".repeat(30);
        assert!(resolve(None, &chinese).0.unwrap_err().to_string().contains("--source-lang ja"));
        assert_eq!(resolve(Some(JAPANESE), &chinese).0, Ok((JAPANESE, "chọn tay")), "the user's choice is not questioned");
    }

    #[test]
    fn each_language_has_its_prompt_and_table() {
        for lang in [ENGLISH, JAPANESE] {
            assert!(!system_prompt(lang).is_empty() && core_table(lang).starts_with("source,target"));
        }
        assert_ne!(system_prompt(ENGLISH), system_prompt(JAPANESE));
        assert_ne!(core_table(ENGLISH), core_table(JAPANESE));
    }
}
