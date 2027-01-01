//! Text inside pictures on pages that have text of their own: diagrams, axes of charts, tables that are pictures. BabelDOC translates the
//! text of figures that are drawn, and cannot read a picture. Each figure is read, translated and drawn over like an image page.

use std::sync::LazyLock;

use mupdf::pdf::PdfDocument;
use mupdf::{Error, Rect};
use regex::Regex;

use super::layout::Block;
use super::read::{ReadError, Reader, in_rows};
use crate::drawing::{PageText, overlap};
use crate::ocr::{Line, Reading};
use crate::picture::page::{PagePicture, part_at};

/// In points. A picture with a shorter side is a logo or an icon.
const SHORTEST: f32 = 80.0;
/// A picture with more characters of the page over it is a figure whose text BabelDOC translated.
const MAX_CHARS: usize = 20;
/// A line this many times higher than wide is upright: written level it would leave the figure.
const UPRIGHT: f64 = 1.5;
/// A block with fewer letters is a sign: error bars are read as "H" or "HO".
const MIN_LETTERS: usize = 3;
/// A figure needs so many lines with two letters or more.
const MIN_LINES: usize = 2;
const CODE_SIGNS: &str = "{}[]=;\"<>";
/// A line with so many of them is code.
const CODE_SIGNS_IN_LINE: usize = 2;
/// A figure with this share of code lines is code. It stays as it is.
const CODE_SHARE: f64 = 0.5;
const DPI: f32 = 300.0;

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

/// How lines of code without those signs start: SQL, shell, Python, HTTP, Redis. Labels such as "Where to start" or "Update service" do not.
static CODE_START: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^\s*(?:(?:SELECT|FROM|WHERE|INSERT\s*INTO|UPDATE|DELETE\s*FROM|(?:CREATE|ALTER|DROP)\s*(?:TABLE|INDEX|VIEW|DATABASE)",
        r"|(?:(?:LEFT|RIGHT|INNER|OUTER|FULL|CROSS)\s*)?JOIN|GROUP\s*BY|ORDER\s*BY|HAVING|LIMIT|VALUES|UNION)\b",
        r"|(?:select\s.+\sfrom|insert\s+into|delete\s+from|update\s+\w+\s+set|create\s+table|(?:group|order)\s+by)\b",
        r"|where\s+[\w.]+\s*(?:[=<>]|like\b)|limit\s+\d+\s*$",
        r"|(?:sudo )?(?:git (?:clone|commit|push|pull|add|checkout|merge)|docker (?:run|build|pull|push|exec)",
        r"|kubectl (?:get|apply|describe|delete)|npm (?:install|run)|pip install|apt(?:-get)? install)\b|curl\s+(?:-|https?:)",
        r"|\$ |#include\b|def \w+\(|class \w+[(:]|from [\w.]+ import |import [\w.]+\s*$",
        r"|(?:if|for|while|elif)\s.*:\s*$|return\s+[\w.]+(?:\(.*\))?\s*$|(?:const|let|var)\s+\w+\s*=",
        r"|[\w.\[\]]+\s*=\s*\w+[._]\w+\(.*\)",
        r"|(?:GET|POST|PUT|PATCH|DELETE|HEAD)\s+/|[A-Z][a-z]+(?:-[A-Z][a-z]+)+:\s|[A-Z]{3,}\s+\w+:\w+)",
    ))
});
/// Too weak to call one block of a diagram code; they only count towards a whole figure of code (keys of YAML, types of columns, brackets).
static CODE_HINT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^\s*(?:(?:- )?[a-z_][\w-]*:(?:\s+\S+)?\s*$|- [\w.]+:[\w.]+\s*$|[)\]}]+[;,]?\s*$|.*[{;]\s*$",
        r"|[a-z_]+\s+(?:bigint|int|integer|varchar|char|timestamp|datetime|boolean|decimal)\b)",
    ))
});
/// The caption of a picture of code is prose, and translated.
static CAPTION: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*(?:Figure|Fig\.|Table|Listing|図|表)\s*\d"));

/// A picture on a page.
#[derive(Clone, Debug)]
pub struct Figure {
    /// From 0.
    pub page: usize,
    /// In points.
    pub area: Rect,
}

/// What the model is told about the texts of a figure on page `page` (from 1).
pub fn hint(page: usize, total: usize) -> String {
    format!(
        "Each item is one text label inside a figure (diagram, chart axis, legend, or a table drawn as an image) on page {page} of {total} \
         of a technical document. Translate it as a short label; keep symbols, units, variable names and proper names unchanged. Use ASCII \
         punctuation. If an item is source code (even a single clause of an SQL query), a command or a data listing, return it unchanged."
    )
}

/// The pictures on `pages` (from 0) that are large enough and have no text of the page over them. Image pages must not be among the pages;
/// pages shown turned are left out.
pub fn find(document: &PdfDocument, pages: impl IntoIterator<Item = usize>) -> Result<Vec<Figure>, Error> {
    let mut found = Vec::new();
    for index in pages {
        let page = document.load_pdf_page(index as i32)?;
        if page.rotation()? != 0 {
            continue;
        }
        let (text, whole) = (PageText::read(&page)?, page.bounds()?);
        let (words, mut seen) = (text.words(), Vec::<[i64; 4]>::new());
        for image in &text.images {
            let area = image.intersect(&whole);
            let key = [area.x0, area.y0, area.x1, area.y1].map(|v| (v * 10.0).round_ties_even() as i64);
            if area.is_empty() || area.width().min(area.height()) < SHORTEST || seen.contains(&key) {
                continue;
            }
            seen.push(key);
            let over = words.iter().filter(|word| overlap(&word.bounds, &area)).map(|word| word.text.chars().count()).sum::<usize>();
            if over <= MAX_CHARS {
                found.push(Figure { page: index, area });
            }
        }
    }
    Ok(found)
}

/// The picture of a figure with everything that is drawn over it, and its lines without the upright ones.
pub fn read(document: &PdfDocument, figure: &Figure, reader: &mut Reader, reading: Reading) -> Result<(PagePicture, Vec<Line>), ReadError> {
    let page = document.load_pdf_page(figure.page as i32)?;
    let picture = part_at(&page, &figure.area, DPI)?;
    let mut lines = reader.read(&picture.image, reading)?;
    lines.retain(|line| {
        let [x0, y0, x1, y1] = line.bounds;
        line.corners.is_some() || y1 - y0 <= UPRIGHT * (x1 - x0) || line.text.trim().chars().count() <= 1
    });
    Ok((picture, in_rows(lines)))
}

fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphabetic()).count()
}

/// Whether the figure is a picture of code: many of its lines, without captions, look like it.
fn is_code<'a>(lines: impl Iterator<Item = &'a str>) -> bool {
    let lines: Vec<&str> = lines.filter(|line| !CAPTION.is_match(line)).collect();
    let is_code = |line: &&&str| {
        CODE_START.is_match(line) || CODE_HINT.is_match(line) || line.chars().filter(|c| CODE_SIGNS.contains(*c)).count() >= CODE_SIGNS_IN_LINE
    };
    !lines.is_empty() && lines.iter().filter(is_code).count() as f64 >= CODE_SHARE * lines.len() as f64
}

/// Whether there is something to translate.
pub fn has_labels(lines: &[Line]) -> bool {
    let texts = || lines.iter().map(|line| line.text.as_str());
    texts().filter(|text| letters(text) >= 2).count() >= MIN_LINES && (!is_code(texts()) || texts().any(|text| CAPTION.is_match(text)))
}

/// Signs and code stay as they are.
pub fn leave_out_code<'a>(lines: &[Line], blocks: impl Iterator<Item = &'a mut Block>) {
    let is_code = is_code(lines.iter().map(|line| line.text.as_str()));
    for block in blocks {
        if letters(&block.text) < MIN_LETTERS || (is_code && !CAPTION.is_match(&block.text)) || CODE_START.is_match(&block.text) {
            block.translate = false;
        }
    }
}

/// Plain punctuation for the wide one of Japanese sources (：，（), which the fonts do not have.
pub fn with_plain_punctuation(text: &str) -> String {
    let plain = |c: char| match c {
        '\u{FF01}'..='\u{FF5E}' if !c.is_alphanumeric() => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
        _ => c,
    };
    text.chars().map(plain).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_told_from_labels() {
        let code = |text: &str| is_code(text.lines());
        assert!(code("SELECT id\nFROM users\nWHERE age > 3"));
        assert!(code("name: web\n- image:latest\nports:"));
        assert!(code("def run(x):\n    return x"));
        assert!(!code("Encoder\nDecoder\nWhere to start\nUpdate service"));
        assert!(!code("Figure 3: SELECT id FROM users;"), "a caption alone");
        assert!(!code(""));
    }

    #[test]
    fn wide_punctuation_becomes_plain() {
        assert_eq!(with_plain_punctuation("Mục（１）：ａ，b"), "Mục(１):ａ,b");
    }
}
