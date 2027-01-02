//! The fonts that come with the program, and how much room a text takes in them.

use std::path::Path;

use mupdf::Font;

use crate::downloads::JAPANESE_FONTS;

/// The style of one of the fonts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Face {
    pub is_serif: bool,
    pub is_bold: bool,
}

/// Fonts of BabelDOC that come with the program, for what the Noto fonts lack: arrows, mathematical signs and kanji in all but the last, which
/// has Hangul and other scripts. The first is only there when a Japanese document was translated before; it has the Japanese shapes of kanji.
pub(crate) const MORE: [(&str, &str); 3] = [
    ("SourceHanSansJP-Regular.ttf", "TwinlexJapanese"),
    ("SourceHanSansCN-Regular.ttf", "TwinlexSigns"),
    ("GoNotoKurrent-Regular.ttf", "TwinlexWideText"),
];

/// The Noto font for each [`Face`], and others for the characters these lack. Reading them takes a moment: load them once for a document. The
/// Noto fonts have every letter of Vietnamese, and few mathematical signs: ask [`Faces::can_show`].
pub struct Faces {
    noto: [Font; 4],
    more: Vec<More>,
}

struct More {
    font: Font,
    file: Vec<u8>,
    name: &'static str,
}

/// A character in one of the fonts.
#[derive(Clone, Copy)]
pub(super) struct Glyph {
    /// The number of the font, see [`Faces::file`].
    pub font: usize,
    /// 0 is an empty box.
    pub id: i32,
}

/// Characters that say how others are shown and are nothing to see themselves, such as the one that asks for a coloured sign.
fn is_unseen(c: char) -> bool {
    matches!(c, '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}')
}

const FILES: [&[u8]; 4] = [
    include_bytes!("../../../core/src/twinlex/data/fonts/NotoSans-Regular.ttf"),
    include_bytes!("../../../core/src/twinlex/data/fonts/NotoSans-Bold.ttf"),
    include_bytes!("../../../core/src/twinlex/data/fonts/NotoSerif-Regular.ttf"),
    include_bytes!("../../../core/src/twinlex/data/fonts/NotoSerif-Bold.ttf"),
];

impl Face {
    fn index(self) -> usize {
        usize::from(self.is_serif) * 2 + usize::from(self.is_bold)
    }

    pub(crate) fn file(self) -> &'static [u8] {
        FILES[self.index()]
    }

}

/// The name of the first font in hidden text.
pub(crate) const HIDDEN: &str = "TwinlexText";

/// The names all these fonts have in a PDF.
pub(super) fn names() -> impl Iterator<Item = &'static str> {
    NAMES.into_iter().chain(MORE.map(|(_, name)| name)).chain([HIDDEN])
}

const NAMES: [&str; 4] = ["NotoSans", "NotoSansBold", "NotoSerif", "NotoSerifBold"];

impl Faces {
    /// Only the Noto fonts.
    pub fn load() -> Result<Self, mupdf::Error> {
        let [sans, sans_bold, serif, serif_bold] = FILES;
        let font = |file| Font::from_bytes("", file);
        Ok(Self { noto: [font(sans)?, font(sans_bold)?, font(serif)?, font(serif_bold)?], more: Vec::new() })
    }

    /// Also those of [`MORE`] that are in `home`.
    pub fn with_signs(home: &Path) -> Result<Self, mupdf::Error> {
        let mut out = Self::load()?;
        for (file, name) in MORE {
            if let Ok(file) = std::fs::read(home.join(JAPANESE_FONTS.folder).join(file)) {
                out.more.push(More { font: Font::from_bytes("", &file)?, file, name });
            }
        }
        Ok(out)
    }

    fn font(&self, face: Face) -> &Font {
        &self.noto[face.index()]
    }

    fn numbered(&self, number: usize) -> &Font {
        self.noto.get(number).unwrap_or_else(|| &self.more[number - self.noto.len()].font)
    }

    /// The name and the file of a font.
    pub(super) fn file(&self, number: usize) -> (&'static str, &[u8]) {
        NAMES.get(number).map_or_else(|| (self.more[number - NAMES.len()].name, &*self.more[number - NAMES.len()].file), |name| (name, FILES[number]))
    }

    /// From the font of `face`, or else from the first one that has the character.
    fn glyph(&self, face: Face, c: char) -> Glyph {
        let of = |font: usize| Glyph { font, id: self.numbered(font).encode_character(c as i32).unwrap_or(0) };
        let own = of(face.index());
        if own.id > 0 || c.is_whitespace() {
            return own;
        }
        (self.noto.len()..self.noto.len() + self.more.len()).map(of).find(|glyph| glyph.id > 0).unwrap_or(own)
    }

    /// The glyphs of `text`; a character that no font has is an empty box.
    pub(super) fn glyphs(&self, face: Face, text: &str) -> impl Iterator<Item = Glyph> {
        text.chars().filter(|c| !is_unseen(*c)).map(move |c| self.glyph(face, c))
    }

    /// Whether the fonts have every character of `text`; blanks do not count.
    pub fn can_show(&self, face: Face, text: &str) -> bool {
        text.chars().all(|c| c.is_whitespace() || is_unseen(c) || self.glyph(face, c).id > 0)
    }

    /// The length of `text` in points at font size `size`.
    pub fn width(&self, face: Face, text: &str, size: f32) -> f32 {
        self.glyphs(face, text).map(|glyph| self.numbered(glyph.font).advance_glyph(glyph.id).unwrap_or(0.0)).sum::<f32>() * size
    }

    /// How far letters reach above the baseline, in points at font size `size`.
    pub fn above(&self, face: Face, size: f32) -> f32 {
        self.font(face).ascender() * size
    }

    /// How far letters reach below the baseline.
    pub fn below(&self, face: Face, size: f32) -> f32 {
        -self.font(face).descender() * size
    }
}

/// Puts the words of `text` on lines. `room` is the room on each line, from 0, and `None` after the last one. `None` when a word is wider
/// than its line, or when there are too few lines.
pub fn wrap(text: &str, room: impl Fn(usize) -> Option<f32>, width: impl Fn(&str) -> f32) -> Option<Vec<String>> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(line) = lines.last() {
            let longer = format!("{line} {word}");
            if width(&longer) <= room(lines.len() - 1)? {
                *lines.last_mut()? = longer;
                continue;
            }
        }
        if width(word) > room(lines.len())? {
            return None;
        }
        lines.push(word.to_owned());
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Face = Face { is_serif: false, is_bold: false };

    #[test]
    fn the_fonts_show_vietnamese() {
        let faces = Faces::load().unwrap();
        for (is_serif, is_bold) in [(false, false), (false, true), (true, false), (true, true)] {
            assert!(faces.can_show(Face { is_serif, is_bold }, "Mục lục: Kiến trúc chú ý đa đầu, ưỡ ẵ ỵ"));
        }
        assert!(!faces.can_show(PLAIN, "∇f"));
        assert!(faces.width(PLAIN, "chú ý", 20.0) > 1.9 * faces.width(PLAIN, "chú ý", 10.0));
        assert!(faces.width(Face { is_bold: true, ..PLAIN }, "chú ý", 10.0) > faces.width(PLAIN, "chú ý", 10.0));
        assert!(faces.above(PLAIN, 10.0) > 8.0 && faces.below(PLAIN, 10.0) > 2.0);
    }

    #[test]
    fn words_go_on_the_lines_there_are() {
        let width = |text: &str| text.chars().count() as f32;
        let lines = |text, rooms: &[f32]| wrap(text, |line| rooms.get(line).copied(), width);
        assert_eq!(lines("một hai ba", &[10.0]).unwrap(), ["một hai ba"]);
        assert_eq!(lines("một hai ba", &[7.0, 5.0]).unwrap(), ["một hai", "ba"]);
        assert_eq!(lines("một hai ba", &[7.0]), None);
        assert_eq!(lines("một hai ba", &[2.0, 9.0]), None, "the first word does not fit");
    }
}
