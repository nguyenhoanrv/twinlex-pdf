//! Whether a text contains a term of the glossary: the rule of the core's `term_match.py`, which explains it. Both run the cases of
//! `packages/contracts/fixtures/term-match-cases.json`; a change here needs the same change there.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use regex::Regex;

/// How a term stands in a text. The core translates paragraphs with either again after the term changed; lists for the reader take only `Word`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Occurrence {
    /// A word of the text, on its own or with an ending ("planning" for "plan").
    Word,
    /// Inside a word that starts before it ("redesign" for "design", but also "factor" for "actor").
    Inside,
}

/// Letters from which a term counts as long: then it may have any ending, and stand inside a word.
const LONG: usize = 4;
const LONG_ABBREVIATION: usize = 6;

macro_rules! pattern {
    ($name:ident, $pattern:literal) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).expect("a valid pattern"));
    };
}

pattern!(STYLE_TAG, r"</?style[^>]*>");
pattern!(PLACEHOLDER, r"\{v?\p{Nd}+\}");
pattern!(LETTER, r"^\p{Latin}$");
pattern!(LETTERS, r"^\p{Latin}*");
pattern!(DIGIT, r"^\p{Nd}$");
pattern!(LOWER, r"^\p{Ll}$");
pattern!(ABBREVIATION, r"\p{Latin}\p{Lu}");
// The characters of the core's `cjk.CLASS`.
pattern!(CJK, r"^[\p{Han}\p{Hiragana}\p{Katakana}・ー\x{3000}-\x{303F}\x{FF00}-\x{FFEF}]$");

fn is(pattern: &Regex, c: Option<char>) -> bool {
    c.is_some_and(|c| pattern.is_match(c.encode_utf8(&mut [0; 4])))
}

fn is_upper(c: Option<char>) -> bool {
    c.is_some_and(char::is_uppercase)
}

/// Without the spaces a line break leaves between two Japanese characters.
fn strip_cjk_spaces(text: &str) -> String {
    if !text.chars().any(|c| is(&CJK, Some(c))) {
        return text.to_owned();
    }
    let blank = |c: &char| matches!(c, ' ' | '\t' | '\u{a0}' | '\u{3000}');
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if !blank(&c) || !is(&CJK, out.chars().next_back()) {
            out.push(c);
            continue;
        }
        let mut run = String::from(c);
        while let Some(c) = chars.next_if(blank) {
            run.push(c);
        }
        if !is(&CJK, chars.peek().copied()) {
            out.push_str(&run);
        }
    }
    out
}

/// The text to look for terms in, from the core's raw text.
pub fn searchable(raw: &str) -> String {
    let plain = STYLE_TAG.replace_all(raw, "");
    strip_cjk_spaces(&PLACEHOLDER.replace_all(&plain, " "))
}

struct Term {
    text: String,
    abbreviation: bool,
    long: bool,
    pattern: Option<Regex>,
    endings: Option<Regex>,
}

impl Term {
    fn parse(source: &str) -> Self {
        let source = strip_cjk_spaces(source);
        let parts: Vec<&str> = source.split_whitespace().collect();
        let text = parts.join(" ");
        let letters = text.chars().filter(|c| is(&LETTER, Some(*c))).count();
        let abbreviation = ABBREVIATION.is_match(&text);
        let last = text.chars().next_back();
        let endings = match last {
            Some(last) if letters >= LONG - 1 && is(&LETTER, Some(last)) => {
                let endings = if last.eq_ignore_ascii_case(&'e') { "s|d".into() } else { format!("e?s|{last}?(?:ed|ing)") };
                Regex::new(&format!("(?i)^(?:{endings})$")).ok()
            }
            _ => None,
        };
        let pattern = parts.iter().map(|part| regex::escape(part)).collect::<Vec<_>>().join(r"\s+");
        Self {
            abbreviation,
            long: letters >= if abbreviation { LONG_ABBREVIATION } else { LONG },
            // A term too long for a pattern is in no text.
            pattern: (!text.is_empty()).then(|| Regex::new(&format!("(?i){pattern}")).ok()).flatten(),
            endings,
            text,
        }
    }

    /// Patterns take long to make, and the same terms are looked for in every paragraph.
    fn of(source: &str) -> Arc<Self> {
        static KNOWN: LazyLock<Mutex<HashMap<String, Arc<Term>>>> = LazyLock::new(Mutex::default);
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(term) = known.get(source) {
            return term.clone();
        }
        let term = Arc::new(Self::parse(source));
        known.insert(source.to_owned(), term.clone());
        term
    }

    fn starts_word(hit: &str, before: Option<char>) -> bool {
        let first = hit.chars().next();
        if is(&LETTER, first) {
            // A capital after a small letter starts a word too: "EncoderandDecoder", "BiLSTM".
            return !is(&LETTER, before) || (is(&LOWER, before) && is_upper(first));
        }
        !(is(&DIGIT, first) && is(&DIGIT, before))
    }

    fn ends_word(&self, hit: &str, after: &str) -> bool {
        let last = hit.chars().next_back();
        if is(&DIGIT, last) {
            return !is(&DIGIT, after.chars().next());
        }
        let rest = if is(&LETTER, last) { LETTERS.find(after).map_or("", |found| found.as_str()) } else { "" };
        rest.is_empty()
            || self.long
            || (is(&LOWER, last) && is_upper(rest.chars().next()))
            // "SMEs" and "BERTBASE", but not "after" for "AF".
            || (self.abbreviation && hit.split_whitespace().eq(self.text.split(' ')))
            || self.endings.as_ref().is_some_and(|endings| endings.is_match(rest))
    }

    fn occurrence(&self, text: &str) -> Option<Occurrence> {
        let mut inside = false;
        for found in self.pattern.as_ref()?.find_iter(text) {
            let hit = found.as_str();
            if !self.ends_word(hit, &text[found.end()..]) {
                continue;
            }
            if Self::starts_word(hit, text[..found.start()].chars().next_back()) {
                return Some(Occurrence::Word);
            }
            inside |= self.long && is(&LETTER, hit.chars().next());
        }
        inside.then_some(Occurrence::Inside)
    }
}

/// How a term stands in a text from `searchable`.
pub fn occurrence(term: &str, text: &str) -> Option<Occurrence> {
    Term::of(term).occurrence(text)
}
