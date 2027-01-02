//! The language of a document, as the dialog shows it before a translation.

use desktop_core::contracts::source_lang::{Detection, ENGLISH, JAPANESE};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Ja,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => ENGLISH,
            Lang::Ja => JAPANESE,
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
        if code == Some(JAPANESE) { Lang::Ja } else { Lang::En }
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

impl From<Detection> for Guess {
    fn from(found: Detection) -> Self {
        match found {
            Detection::Language(code) => Self::Lang(Lang::of(Some(code))),
            Detection::TooFewLetters(_) => Self::Unknown,
            Detection::OtherCjk => Self::OtherCjk,
        }
    }
}
