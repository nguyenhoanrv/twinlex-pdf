//! The single definition of "CJK text" (Han, kana, full-width punctuation) and the helpers for joining Japanese text: the rule of the
//! Python core's `cjk.py`. Every place that needs to know whether a character is Japanese uses this module instead of its own ranges.

use std::sync::LazyLock;

use regex::Regex;

// `ー` and `・` belong to no script of their own; the two ranges are CJK punctuation and the halfwidth and fullwidth forms.
static CJK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{Han}\p{Hiragana}\p{Katakana}・ー\x{3000}-\x{303F}\x{FF00}-\x{FFEF}]").expect("a valid pattern")
});
static FOREIGN_SCRIPT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{Han}\p{Hiragana}\p{Katakana}ー\p{Hangul}]").expect("a valid pattern"));

pub fn is_cjk(c: char) -> bool {
    CJK.is_match(c.encode_utf8(&mut [0; 4]))
}

pub fn has_cjk(text: &str) -> bool {
    CJK.is_match(text)
}

/// Han, kana or Hangul: what a page of English never holds (multilingual models often read icons as Han).
pub fn has_foreign_script(text: &str) -> bool {
    FOREIGN_SCRIPT.is_match(text)
}

/// Without the spaces between two CJK characters ("API の 設計" becomes "API の設計"); those next to Latin letters or digits stay.
/// Japanese PDFs break lines without a space, but BabelDOC inserts one at every line break.
pub fn strip_cjk_spaces(text: &str) -> String {
    if !has_cjk(text) {
        return text.to_owned();
    }
    let blank = |c: &char| matches!(c, ' ' | '\t' | '\u{a0}' | '\u{3000}');
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if !blank(&c) || !out.chars().next_back().is_some_and(is_cjk) {
            out.push(c);
            continue;
        }
        let mut run = String::from(c);
        while let Some(c) = chars.next_if(blank) {
            run.push(c);
        }
        if !chars.peek().copied().is_some_and(is_cjk) {
            out.push_str(&run);
        }
    }
    out
}

/// Joins pieces of text, such as the lines of a paragraph: no space where either side of the join is a CJK character, one space between
/// two Latin or numeric pieces.
pub fn join_cjk<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for part in parts.into_iter().map(str::trim) {
        let Some(first) = part.chars().next() else { continue };
        if out.chars().next_back().is_some_and(|last| !is_cjk(last) && !is_cjk(first)) {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_between_two_japanese_characters_go() {
        for (text, expected) in [
            ("API の 設計", "API の設計"),
            ("我 々", "我々"),
            ("機械 翻訳 は GPT-4 を 使う。 次 に", "機械翻訳は GPT-4 を使う。次に"),
            ("第 １ 章", "第１章"),
            ("hello  world 123", "hello  world 123"),
            ("機械\n翻訳", "機械\n翻訳"),
        ] {
            assert_eq!(strip_cjk_spaces(text), expected);
        }
    }

    #[test]
    fn what_counts_as_cjk() {
        for c in "漢ひカー々〆。．，、！？「」『』（）・﨑𠀋".chars() {
            assert!(is_cjk(c), "{c}");
        }
        for c in "aZ5 .,-é".chars() {
            assert!(!is_cjk(c), "{c}");
        }
        assert!(has_foreign_script("안녕") && !has_foreign_script("abc"));
    }

    #[test]
    fn pieces_are_joined_with_a_space_only_between_latin_ones() {
        assert_eq!(join_cjk(["機械", "翻訳"]), "機械翻訳");
        assert_eq!(join_cjk(["machine", "translation", "2024"]), "machine translation 2024");
        assert_eq!(join_cjk(["GPT-4", "を", "使う"]), "GPT-4を使う");
        assert_eq!(join_cjk([" a ", "", " b"]), "a b");
    }
}
