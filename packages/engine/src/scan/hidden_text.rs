//! Text that is not drawn but can be found and copied, over the letters of a picture.

use std::fmt::Write as _;
use std::path::Path;

use mupdf::pdf::{InsertFontOptions, PdfDocument, PdfPage};
use mupdf::{Font, Matrix};
use twinlex_contracts::cjk::is_cjk;

use crate::downloads::JAPANESE_FONTS;
use crate::drawing::Face;
use crate::ocr::{Line, Word};
use crate::picture::page::PagePicture;

/// Fonts of BabelDOC that come with the program: kana, kanji and many scripts; mathematical signs and arrows.
const MORE: [(&str, &str); 2] = [("GoNotoKurrent-Regular.ttf", "TwinlexWideText"), ("SourceHanSansCN-Regular.ttf", "TwinlexSigns")];
/// The height of a line box, above and below the baseline, in the font's measure.
const ABOVE: f64 = 1.069;
const BELOW: f64 = 0.293;
/// A box higher than wide whose text would be this many times wider for its height holds upright text, which was read badly.
const IMPLAUSIBLE: f64 = 0.1;

struct Loaded {
    font: Font,
    file: Vec<u8>,
    name: &'static str,
}

impl Loaded {
    fn glyph(&self, c: char) -> i32 {
        self.font.encode_character(c as i32).unwrap_or(0)
    }

    /// How many characters of `text` are not there.
    fn lacks(&self, text: &str) -> usize {
        text.chars().filter(|c| self.glyph(*c) == 0).count()
    }

    /// At font size 1.
    fn width(&self, text: &str) -> f64 {
        text.chars().map(|c| f64::from(self.font.advance_glyph(self.glyph(c)).unwrap_or(0.0))).sum()
    }
}

/// Writes hidden text. Each word takes the first of the fonts with most of its characters.
pub struct HiddenText(Vec<Loaded>);

/// A piece of text that starts at `at` on the baseline and is `width` wide, without the blank that may follow.
struct Piece<'a> {
    text: &'a str,
    at: (f64, f64),
    size: f64,
    width: Option<f64>,
    has_blank_after: bool,
}

/// The operators for one page.
struct Operators<'a> {
    fonts: &'a [Loaded],
    names: Vec<Option<String>>,
    to_contents: Matrix,
    text: String,
}

impl Operators<'_> {
    fn font_for(&self, text: &str) -> usize {
        (0..self.fonts.len()).min_by_key(|n| self.fonts[*n].lacks(text)).unwrap_or(0)
    }

    fn add(&mut self, document: &mut PdfDocument, page: &mut PdfPage, piece: &Piece<'_>) -> Result<(), mupdf::Error> {
        let Piece { text, at: (x, y), size, width, has_blank_after } = *piece;
        let n = self.font_for(text);
        let font = &self.fonts[n];
        if self.names[n].is_none() {
            let options = InsertFontOptions { fontfile: Some(&font.file), simple: false, ..InsertFontOptions::new(font.name) };
            self.names[n] = Some(page.insert_font(document, &options)?.0);
        }
        let name = self.names[n].as_deref().unwrap_or_default();
        let natural = font.width(text) * size;
        let stretch = width.filter(|width| *width > 0.0 && natural > 0.0).map_or(100.0, |width| 100.0 * width / natural);
        // letters stand up, while the places on a page count down
        let Matrix { a, b, c, d, e, f } = Matrix::new(1.0, 0.0, 0.0, -1.0, x as f32, y as f32) * &self.to_contents;
        write!(self.text, "{name} {size:.2} Tf {stretch:.2} Tz {a:.5} {b:.5} {c:.5} {d:.5} {e:.2} {f:.2} Tm <").expect("text grows without errors");
        for c in text.chars().chain(has_blank_after.then_some(' ')) {
            write!(self.text, "{:04x}", font.glyph(c)).expect("text grows without errors");
        }
        self.text += "> Tj\n";
        Ok(())
    }
}

impl HiddenText {
    /// `home`: the folder with BabelDOC's fonts. Without them only Latin letters can be written.
    pub fn load(home: &Path) -> Result<Self, mupdf::Error> {
        let latin = Face { is_serif: false, is_bold: false }.file().to_vec();
        let mut fonts = vec![Loaded { font: Font::from_bytes("", &latin)?, file: latin, name: "TwinlexText" }];
        for (name, resource) in MORE {
            if let Ok(file) = std::fs::read(home.join(JAPANESE_FONTS.folder).join(name)) {
                fonts.push(Loaded { font: Font::from_bytes("", &file)?, file, name: resource });
            }
        }
        Ok(Self(fonts))
    }

    /// Adds what `write` makes over what the page shows.
    fn on_page(
        &mut self,
        document: &mut PdfDocument,
        page: &mut PdfPage,
        write: impl FnOnce(&mut Operators<'_>, &mut PdfDocument, &mut PdfPage) -> Result<(), mupdf::Error>,
    ) -> Result<(), mupdf::Error> {
        let Some(to_contents) = page.ctm()?.invert() else { return Ok(()) };
        let mut operators = Operators { names: vec![None; self.0.len()], fonts: &self.0, to_contents, text: String::new() };
        write(&mut operators, document, page)?;
        if operators.text.is_empty() {
            return Ok(());
        }
        page.insert_contents(document, b"q\n", false)?;
        page.insert_contents(document, format!("\nQ\nq BT 3 Tr\n{}ET Q\n", operators.text).as_bytes(), true)?;
        Ok(())
    }

    /// Writes the words of `lines`, each as wide as its box. The height of a line gives the font size.
    pub fn write_words(&mut self, document: &mut PdfDocument, page: &mut PdfPage, picture: &PagePicture, lines: &[Line]) -> Result<(), mupdf::Error> {
        self.on_page(document, page, |operators, document, page| {
            for line in lines {
                let [x0, y0, x1, y1] = picture.to_points(line.bounds);
                let (width, height) = (x1 - x0, y1 - y0);
                let size = height * ABOVE / (ABOVE + BELOW);
                if width <= 0.0 || height <= 0.0 {
                    continue;
                }
                if height > width {
                    let natural = operators.fonts[operators.font_for(&line.text)].width(&line.text); // as a multiple of the font size
                    if natural > 0.0 && width / height / natural < IMPLAUSIBLE {
                        continue;
                    }
                }
                let words: Vec<&Word> = line.words.iter().filter(|word| !word.text.is_empty()).collect();
                for (n, word) in words.iter().enumerate() {
                    let [left, _, right, _] = picture.to_points(word.bounds);
                    let is_cjk_only = |text: &str| text.chars().all(is_cjk);
                    let has_blank_after = words.get(n + 1).is_some_and(|next| next.bounds[0] > word.bounds[0] && !(is_cjk_only(&word.text) && is_cjk_only(&next.text)));
                    let piece = Piece { text: &word.text, at: (left, y0 + size), size, width: Some(right - left), has_blank_after };
                    operators.add(document, page, &piece)?;
                }
            }
            Ok(())
        })
    }

    /// Writes `lines` as they are. The font size makes the text about as wide as its box.
    pub fn write_lines(&mut self, document: &mut PdfDocument, page: &mut PdfPage, picture: &PagePicture, lines: &[Line]) -> Result<(), mupdf::Error> {
        self.on_page(document, page, |operators, document, page| {
            for line in lines {
                let [x0, y0, x1, y1] = picture.to_points(line.bounds);
                let (width, height) = (x1 - x0, y1 - y0);
                let natural = operators.fonts[operators.font_for(&line.text)].width(&line.text).max(1.0);
                let size = (width / natural).max(0.6 * height).min(1.1 * height);
                let piece = Piece { text: &line.text, at: (x0, y1 - 0.2 * size), size, width: None, has_blank_after: false };
                operators.add(document, page, &piece)?;
            }
            Ok(())
        })
    }
}
