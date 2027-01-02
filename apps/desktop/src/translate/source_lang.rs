//! The language of a document, guessed to show it before translating. Same rules as the core's `source_lang.rs`; the core looks again when it
//! runs and has the last word.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Ja,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ja => "ja",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "Tiếng Anh",
            Lang::Ja => "Tiếng Nhật",
        }
    }

    /// Results and run logs from before Japanese have no language: English.
    pub fn of(code: Option<&str>) -> Self {
        if code == Some("ja") { Lang::Ja } else { Lang::En }
    }
}

const MIN_LETTERS: usize = 200;
const SAMPLE_PAGES: usize = 10;
const MIN_CHARS_PER_PAGE: usize = 50;

/// Letters for each script.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scripts {
    pub kana: usize,
    pub kanji: usize,
    pub latin: usize,
}

impl Scripts {
    pub fn of(text: &str) -> Self {
        static KANA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{Hiragana}\p{Katakana}ー]").unwrap());
        static HAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Han}").unwrap());
        static LATIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Latin}").unwrap());
        let count = |of: &Regex| of.find_iter(text).count();
        Self { kana: count(&KANA), kanji: count(&HAN), latin: count(&LATIN) }
    }

    fn letters(self) -> usize {
        self.kana + self.kanji + self.latin
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guess {
    Lang(Lang),
    /// Too few letters.
    Unknown,
    /// Many Han characters without kana: Chinese, or something else.
    OtherCjk,
}

pub fn guess(s: Scripts) -> Guess {
    let letters = s.letters();
    let share = |n: usize| n as f64 / letters as f64;
    if letters < MIN_LETTERS {
        Guess::Unknown
    } else if share(s.kana + s.kanji) < 0.2 {
        Guess::Lang(Lang::En)
    } else if share(s.kana) >= 0.05 {
        Guess::Lang(Lang::Ja)
    } else {
        Guess::OtherCjk
    }
}

/// From the characters and scripts of the pages in order: the first pages with text decide.
pub fn guess_pages(pages: impl IntoIterator<Item = (usize, Scripts)>) -> Guess {
    let mut sum = Scripts::default();
    for (_, page) in pages.into_iter().filter(|(chars, _)| *chars >= MIN_CHARS_PER_PAGE).take(SAMPLE_PAGES) {
        sum = Scripts { kana: sum.kana + page.kana, kanji: sum.kanji + page.kanji, latin: sum.latin + page.latin };
        if sum.letters() >= MIN_LETTERS {
            break;
        }
    }
    guess(sum)
}
