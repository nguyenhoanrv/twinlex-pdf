//! Recognises entries of a reference list, which stay as they are.
//!
//! BabelDOC sends the "[1]" of an entry as a placeholder, puts several entries into one paragraph, adds style tags, and may cut an entry at a
//! column, so that its authors are missing. An entry is recognised by its content without tags and placeholders:
//!   (a) it starts with a list of authors, "First Last, First Last, and First Last." or "First Last. 2018.", or
//!   (b) it names where it was published (arXiv, CoRR, In Proceedings..., pages 12–34, 9(8):1735) and is not prose.

use std::sync::LazyLock;

use regex::Regex;

use crate::text::{squeeze, strip};

macro_rules! patterns {
    ($($(#[$note:meta])* $name:ident = $pattern:expr;)*) => {
        $($(#[$note])* static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).expect("a valid pattern"));)*
    };
}

const NAME: &str = r"[A-ZÀ-Ý][\w\-'’.]*(?:\s+[A-ZÀ-Ý][\w\-'’.]*){0,4}";

patterns! {
    TAG = r"</?style[^>]*>|\{v\d+\}|^\s*\[\d+\]\s*";
    AUTHORS = &format!(r"^\s*{NAME}(?:,\s*{NAME})*(?:,?\s+and\s+{NAME})?\.\s+(?:(?:19|20)\d\d[a-z]?\.\s+)?[A-Z]");
    VENUE = r"arXiv|CoRR|\bIn\s+(?:Proceedings|Proc\.|Advances|International|Conference|Workshop|Association|ICLR|ICML|NIPS|NeurIPS|ACL|EMNLP|NAACL|CVPR)|\bpages?\s+\d+\s*[–-]\s*\d+|\b\d+\(\d+\):\d+";
    YEAR = r"\b(?:19|20)\d\d\b";
    PROSE = r"(?i)\b(?:we|our|this paper|this work|these|which|that|can|is|are)\b";
    /// Japanese writes "2023年" glued to the text, and kanji have no word boundaries.
    JA_YEAR = r"(?:^|\D)(?:19|20)\d\d(?:\D|$)";
    JA_VOLUME = r"(?i)[\d０-９]+\s*[巻号頁]|第\s*[\d０-９]+\s*[巻号]|(?:^|[^A-Za-z])(?:pp?|vol|no)\.\s*\d";
    JA_LATIN_VOLUME = r"(?i)(?:^|[^A-Za-z])(pp?|vol|no)\.\s*\d";
    JA_AUTHORS = r"^\s*(?:[\p{Han}\p{Hiragana}\p{Katakana}・ー]{2,10}\s*[、,，・]\s*){0,6}[\p{Han}\p{Hiragana}\p{Katakana}・ー]{2,10}\s*[（(]\s*(?:19|20)\d\d";
    /// "Abadi, Martin, ... and Li Zhang (2016)".
    LATIN_AUTHOR_YEAR = r"^\s*[A-Z][\w'’\-]+,\s+[A-Z][\w'’.\-]*(?:\s+[A-Z][\w'’.\-]*){0,2}(?:,|\s+and\b|\s+et al\.?)[^()]{0,250}\((?:19|20)\d\d[a-z]?\)";
    JA_PROSE = r"本研究|本稿|本論文|我々|私たち|である|であり|します|している|された|ことが|示した|提案";
    /// "[12]" at the start of an entry, which BabelDOC sends as a placeholder.
    JA_ENTRY_NUMBER = r"^\s*(?:\{v\d+\}|[\[［]\s*[\d０-９]+\s*[\]］])";
}

/// Shorter paragraphs say too little to be found in the section of references.
const REGION_MIN_CHARS: usize = 20;

/// Whether `text` is an entry of a reference list. `region` is the document's list of references without whitespace, for Japanese.
pub fn is_reference_entry(text: &str, source_lang: &str, region: Option<&str>) -> bool {
    let plain = TAG.replace_all(text, "");
    let plain = strip(&plain);
    if source_lang == "ja" {
        return is_japanese_entry(text, plain, region);
    }
    YEAR.is_match(plain) && (AUTHORS.is_match(plain) || (VENUE.is_match(plain) && PROSE.find_iter(plain).count() <= 1))
}

/// A Japanese entry lies in the section after the document's own 参考文献 heading, or has a year and two strong signals: a list of authors
/// with a year, 巻/号/pp./Vol., or a conference or journal. Quotes 「」 are no signal: prose has them too.
fn is_japanese_entry(text: &str, plain: &str, region: Option<&str>) -> bool {
    let squeezed = squeeze(plain);
    let has_year = JA_YEAR.is_match(plain);
    if region.is_some_and(|region| !region.is_empty() && squeezed.chars().count() >= REGION_MIN_CHARS && region.contains(&squeezed))
        && (has_year || JA_ENTRY_NUMBER.is_match(text))
    {
        return true; // footnotes after the heading have neither a year nor a number
    }
    if !has_year || JA_PROSE.find_iter(plain).count() >= 2 {
        return false;
    }
    let mut marks: Vec<String> = JA_LATIN_VOLUME.captures_iter(plain).map(|found| found[1].to_lowercase()).collect();
    marks.sort_unstable();
    marks.dedup();
    let signals = [
        JA_AUTHORS.is_match(plain) || LATIN_AUTHOR_YEAR.is_match(plain) || AUTHORS.is_match(plain),
        JA_VOLUME.is_match(plain),
        VENUE.is_match(plain),
        // "著者, “title,” journal, vol.30, no.2, pp.273–274, 2023."
        marks.len() >= 2,
    ];
    signals.iter().filter(|signal| **signal).count() >= 2
}
