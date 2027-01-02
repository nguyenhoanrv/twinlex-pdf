//! The language of a document, English or Japanese, by the share of kana and kanji among the letters of its first pages with text. The app
//! shows it before a translation; the engine looks again when it runs and has the last word. The cases are in
//! `packages/contracts/fixtures/source-lang-cases.json`.

use std::convert::Infallible;
use std::ops::AddAssign;
use std::sync::LazyLock;

use regex::Regex;

pub const ENGLISH: &str = "en";
pub const JAPANESE: &str = "ja";

/// A page with fewer characters is a picture.
pub const MIN_CHARS: usize = 50;
pub const SAMPLE_PAGES: usize = 10;
/// Fewer letters are not enough evidence.
const MIN_LETTERS: usize = 200;
/// Kana among all letters.
const KANA_SHARE: f64 = 0.05;
/// Kana and kanji among all letters.
const CJK_SHARE: f64 = 0.2;

static KANA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Hiragana}\p{Katakana}ー]").expect("a valid pattern"));
static HAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Han}").expect("a valid pattern"));
static LATIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Latin}").expect("a valid pattern"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detection {
    Language(&'static str),
    /// With the number of letters there are.
    TooFewLetters(usize),
    /// Many Han characters but almost no kana: Chinese, or something else.
    OtherCjk,
}

/// How many letters of each script a text has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Letters {
    pub kana: usize,
    pub han: usize,
    pub latin: usize,
}

impl Letters {
    pub fn of(text: &str) -> Self {
        let count = |script: &Regex| script.find_iter(text).count();
        Self { kana: count(&KANA), han: count(&HAN), latin: count(&LATIN) }
    }

    /// The letters of a page; `None` when it has too little text to be more than a picture.
    pub fn of_page(text: &str) -> Option<Self> {
        has_text(text).then(|| Self::of(text))
    }
}

impl AddAssign for Letters {
    fn add_assign(&mut self, other: Self) {
        self.kana += other.kana;
        self.han += other.han;
        self.latin += other.latin;
    }
}

/// Whether the text of a page is more than what a picture may have around it.
pub fn has_text(page: &str) -> bool {
    page.trim().chars().count() >= MIN_CHARS
}

pub fn detect(Letters { kana, han, latin }: Letters) -> Detection {
    let letters = kana + han + latin;
    let is_share = |part: usize, share: f64| part as f64 >= share * letters as f64;
    match () {
        () if letters < MIN_LETTERS => Detection::TooFewLetters(letters),
        () if !is_share(kana + han, CJK_SHARE) => Detection::Language(ENGLISH),
        () if is_share(kana, KANA_SHARE) => Detection::Language(JAPANESE),
        () => Detection::OtherCjk,
    }
}

/// Takes pages until there are enough letters, and no more than the first [`SAMPLE_PAGES`].
pub fn detect_pages(pages: impl IntoIterator<Item = Letters>) -> Detection {
    let Ok(found) = try_detect_pages(pages.into_iter().map(Ok::<_, Infallible>));
    found
}

/// [`detect_pages`] for pages that may fail to be read. A page that is not needed is not asked for.
pub fn try_detect_pages<E>(pages: impl IntoIterator<Item = Result<Letters, E>>) -> Result<Detection, E> {
    let mut sum = Letters::default();
    for page in pages.into_iter().take(SAMPLE_PAGES) {
        sum += page?;
        if !matches!(detect(sum), Detection::TooFewLetters(_)) {
            break;
        }
    }
    Ok(detect(sum))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_cases() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../fixtures/source-lang-cases.json")).unwrap();
        for case in cases["cases"].as_array().unwrap() {
            let found = detect(Letters::of(case["text"].as_str().unwrap()));
            let language = if let Detection::Language(language) = found { Some(language) } else { None };
            assert_eq!(language, case["expect"].as_str(), "{}", case["name"]);
            assert_eq!(found == Detection::OtherCjk, case["name"].as_str().unwrap().starts_with("kanji only"), "{}", case["name"]);
        }
    }

    #[test]
    fn letters_are_counted_by_script() {
        assert_eq!(Letters::of("APIの設計ー, 12"), Letters { kana: 2, han: 2, latin: 3 });
        assert_eq!(Letters::of_page(&format!("{}{}", "a".repeat(49), " ".repeat(9))), None, "spaces are no text");
        assert_eq!(Letters::of_page(&"a".repeat(50)), Some(Letters { latin: 50, ..Letters::default() }));
    }

    #[test]
    fn pages_are_taken_until_there_is_enough() {
        let page = |latin| Letters { latin, ..Letters::default() };
        let mut taken = 0;
        assert_eq!(detect_pages([60; 20].map(page).into_iter().inspect(|_| taken += 1)), Detection::Language(ENGLISH));
        assert_eq!(taken, 4);
        taken = 0;
        assert_eq!(detect_pages([3; 20].map(page).into_iter().inspect(|_| taken += 1)), Detection::TooFewLetters(30));
        assert_eq!(taken, SAMPLE_PAGES);
        assert_eq!(try_detect_pages([Ok(page(3)), Err("unreadable")]), Err("unreadable"));
        assert_eq!(try_detect_pages([Ok(page(300)), Err("unreadable")]), Ok(Detection::Language(ENGLISH)));
    }
}
