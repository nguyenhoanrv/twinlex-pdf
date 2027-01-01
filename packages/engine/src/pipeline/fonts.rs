//! The fonts translations are written with: BabelDOC's family for Latin scripts and one font for symbols, out of the 210 MB BabelDOC has.
//!
//! The family has almost no symbols: no arrows, no dingbats, three operators. Without `SourceHanSansCN-Regular` those a model adds to the
//! translation (→ ≤ ∈ ✓ ●) would vanish from the PDF without a word. `GoNotoKurrent-Regular` alone has `⋮`, `∙`, Hangul, Arabic and Thai.
//!
//! The Japanese fonts are downloaded when a document needs them, and then used wherever they are: for Japanese text, and for the rare kanji
//! of names that only they have (𠮷田, 山﨑). Other Japanese names in an English document are drawn in Chinese shapes until then.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::Context as _;
use babeldoc_engine::Fonts;
use regex::Regex;
use serde_json::Value;

use crate::downloads::JAPANESE_FONTS;
use crate::source_lang::JAPANESE;

/// Made from `babeldoc/assets/embedding_assets_metadata.py`, with the Japanese fonts in the places where they are used.
const TABLE: &str = include_str!("fonts.json");

/// Compatibility ideographs and the supplementary planes.
static ONLY_IN_JAPANESE_FONTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\x{F900}-\x{FAFF}\x{20000}-\x{3FFFF}]").expect("a valid pattern"));

/// Whether the Japanese fonts are in `home`. Looks at the sizes only: a download never leaves a partial file, and the hashes are checked
/// when the fonts are loaded.
pub fn japanese_are_there(home: &Path) -> bool {
    let folder = home.join(JAPANESE_FONTS.folder);
    JAPANESE_FONTS.files.iter().all(|file| folder.join(file.name).metadata().is_ok_and(|found| found.len() == file.size))
}

/// Whether a document with these pages has characters that only the Japanese fonts can draw well.
pub fn needs_japanese<'a>(source_lang: &str, mut pages: impl Iterator<Item = &'a String>) -> bool {
    source_lang == JAPANESE || pages.any(|page| ONLY_IN_JAPANESE_FONTS.is_match(page))
}

/// The names of all these fonts, as a PDF that is written with them has them.
pub fn names() -> BTreeSet<String> {
    let table: Value = serde_json::from_str(TABLE).expect("the table is JSON");
    let fonts = table["fonts"].as_object().into_iter().flatten();
    fonts.filter_map(|(_, font)| Some(font["font_name"].as_str()?.to_owned())).collect()
}

pub fn load(home: &Path, with_japanese: bool) -> anyhow::Result<Fonts> {
    let mut table: Value = serde_json::from_str(TABLE)?;
    if !with_japanese {
        for names in table["family"].as_object_mut().context("the table has no family")?.values_mut() {
            let names = names.as_array_mut().context("a list of fonts")?;
            names.retain(|name| JAPANESE_FONTS.files.iter().all(|file| name != file.name));
        }
    }
    Fonts::load(&table["family"], &table["fonts"], &home.join(JAPANESE_FONTS.folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rare_kanji_need_the_japanese_fonts() {
        let needs = |lang, text: &str| needs_japanese(lang, [text.to_owned()].iter());
        assert!(needs("ja", "abc") && needs("en", "The method of 山﨑 (2019).") && needs("en", "𠮷田"));
        assert!(!needs("en", "The method of 山田 → ≤ ✓ Việt"));
    }

    #[test]
    fn the_table_names_what_is_downloaded() {
        let table: Value = serde_json::from_str(TABLE).unwrap();
        for file in JAPANESE_FONTS.files {
            assert!(table["fonts"][file.name].is_object(), "{}", file.name);
        }
        for (kind, names) in table["family"].as_object().unwrap() {
            let latin = names.as_array().unwrap().iter().filter(|name| JAPANESE_FONTS.files.iter().all(|file| *name != file.name));
            assert!(latin.count() > 0, "{kind}");
        }
        assert!(!japanese_are_there(Path::new("/nowhere")));
    }
}
