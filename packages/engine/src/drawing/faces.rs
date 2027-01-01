//! The fonts that come with the program, and how much room a text takes in them.

use mupdf::Font;

/// The style of one of the fonts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Face {
    pub is_serif: bool,
    pub is_bold: bool,
}

/// The Noto font for each [`Face`]. Reading them takes a moment: load them once for a document. They have every letter of Vietnamese, and few mathematical signs: ask [`Faces::can_show`].
pub struct Faces([Font; 4]);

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

    pub(super) fn name(self) -> &'static str {
        ["NotoSans", "NotoSansBold", "NotoSerif", "NotoSerifBold"][self.index()]
    }
}

impl Faces {
    pub fn load() -> Result<Self, mupdf::Error> {
        let [sans, sans_bold, serif, serif_bold] = FILES;
        let font = |file| Font::from_bytes("", file);
        Ok(Self([font(sans)?, font(sans_bold)?, font(serif)?, font(serif_bold)?]))
    }

    pub fn font(&self, face: Face) -> &Font {
        &self.0[face.index()]
    }

    fn glyph(&self, face: Face, c: char) -> i32 {
        self.font(face).encode_character(c as i32).unwrap_or(0)
    }

    /// The glyphs of `text`; a character that is not there has glyph 0, an empty box.
    pub(super) fn glyphs(&self, face: Face, text: &str) -> impl Iterator<Item = i32> {
        text.chars().map(move |c| self.glyph(face, c))
    }

    /// Whether the font has every character of `text`; blanks do not count.
    pub fn can_show(&self, face: Face, text: &str) -> bool {
        text.chars().all(|c| c.is_whitespace() || self.glyph(face, c) > 0)
    }

    /// The length of `text` in points at font size `size`.
    pub fn width(&self, face: Face, text: &str, size: f32) -> f32 {
        let font = self.font(face);
        self.glyphs(face, text).map(|glyph| font.advance_glyph(glyph).unwrap_or(0.0)).sum::<f32>() * size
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
