//! Splits the text of a page into cells: runs of text that stand close together. In a contents page they are the section number, the title
//! with its leader dots, and the page number.

use std::sync::LazyLock;

use mupdf::{Point, Rect};
use regex::Regex;
use twinlex_contracts::cjk::{has_foreign_script, is_cjk};

use super::entries::is_page_number;
use super::frame::Frame;
use crate::drawing::page_text::{PageText, Span, Word};
use crate::drawing::{Face, middle};

/// Runs on a row closer than this (in em) are one cell; from title to page number there are usually 1.5 em or more.
const MERGE_GAP: f32 = 0.9;
/// A run that is only a page number starts its own cell after a wider gap than this; a space between words has about 0.3 em.
const PAGE_GAP: f32 = 0.5;
/// Two runs are on one row when their baselines differ by less than this (in em).
pub(super) const ROW_TOLERANCE: f32 = 0.5;
/// Radians, about 11 degrees. Text that differs more from the direction of the page is upright or diagonal, and is left out.
const MAX_TILT: f32 = 0.2;
const MIN_DOTS: usize = 3;

static DOT_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.…‥·・](?:[.…‥·・\s]*[.…‥·・])?").expect("a valid pattern"));
pub(super) static LETTERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\W\d_]{2,}").expect("a valid pattern"));

pub(super) const SERIF_NAMES: [&str; 17] = [
    "times", "garamond", "palatino", "pagella", "georgia", "minion", "charter", "bookman", "century", "cambria", "roman", "cmr", "cmbx",
    "cmti", "cmsl", "lmroman", "glyphless", // the font of OCR text layers: books usually have serifs
];

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub face: Face,
    pub is_italic: bool,
    /// Red, green and blue, from 0 to 1.
    pub color: [f32; 3],
}

/// The row of dots from the title to the page number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Leader {
    Text,
    /// Drawn: round dots, or a dashed line, with the distance of two dots and the radius of one.
    Drawn { pitch: f32, radius: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub text: String,
    pub bounds: Rect,
    /// The height of the baseline.
    pub base: f32,
    pub size: f32,
    pub style: Style,
    /// The cell is nothing but leader dots.
    pub leader: Option<Leader>,
    /// The length of the run whose style the cell has: the longest decides.
    style_length: usize,
}

impl Cell {
    pub fn new(text: impl Into<String>, bounds: Rect, base: f32, size: f32, style: Style) -> Self {
        let text = text.into();
        Self { style_length: text.trim().chars().count(), text, bounds, base, size, style, leader: None }
    }

    /// A drawn row of dots on the line of `title`.
    pub(super) fn drawn_leader(bounds: Rect, pitch: f32, radius: f32, color: [f32; 3], title: &Self) -> Self {
        let style = Style { color, ..title.style.clone() };
        Self { leader: Some(Leader::Drawn { pitch, radius }), ..Self::new("", bounds, title.base, title.size, style) }
    }
}

pub(super) fn style_of(span: &Span) -> Style {
    let name = span.font.to_lowercase();
    let has = |part: &str| name.contains(part);
    Style {
        face: Face {
            is_serif: span.is_serif || (!has("sans") && SERIF_NAMES.iter().any(|name| has(name))),
            is_bold: span.is_bold || has("bold"),
        },
        is_italic: span.is_italic || has("ital") || has("oblique"),
        color: span.color,
    }
}

fn is_dot(c: char) -> bool {
    matches!(c, '.' | '…' | '‥' | '·' | '・')
}

pub(super) fn dot_count(text: &str) -> usize {
    text.chars().map(|c| if c == '…' { 3 } else if c == '‥' { 2 } else { usize::from(is_dot(c)) }).sum()
}

fn is_leader(text: &str) -> bool {
    text.chars().all(|c| is_dot(c) || c.is_whitespace()) && dot_count(text) >= MIN_DOTS
}

/// The words of a page, read only when leader dots have to be cut out of a run.
struct Words<'a> {
    page: &'a PageText,
    words: Option<Vec<Word>>,
}

struct Piece {
    text: String,
    left: f32,
    right: f32,
    is_leader: bool,
}

/// Cuts a run of text into what stands before, in and after its leader dots, by the places of its words.
fn pieces(span: &Span, words: &mut Words<'_>) -> Vec<Piece> {
    let Rect { x0, y0, x1, y1 } = span.bounds;
    let whole = |is_leader| vec![Piece { text: span.text.clone(), left: x0, right: x1, is_leader }];
    if is_leader(&span.text) {
        return whole(true);
    }
    let mut dots: Option<regex::Match<'_>> = None;
    for run in DOT_RUN.find_iter(&span.text).filter(|run| dot_count(run.as_str()) >= MIN_DOTS) {
        if dots.is_none_or(|longest| dot_count(run.as_str()) > dot_count(longest.as_str())) {
            dots = Some(run);
        }
    }
    let Some(dots) = dots else { return whole(false) };
    let all = words.words.get_or_insert_with(|| words.page.words());
    let is_inside = |word: &&Word| {
        let Point { x, y } = middle(&word.bounds);
        x0 - 0.5 <= x && x <= x1 + 0.5 && y0 - 1.0 <= y && y <= y1 + 1.0
    };
    let mut inside: Vec<&Word> = all.iter().filter(is_inside).collect();
    inside.sort_by(|a, b| a.bounds.x0.total_cmp(&b.bounds.x0));
    let is_dots = |word: &&Word| word.text.chars().all(is_dot);
    let (Some(first), Some(last)) = (inside.iter().position(is_dots), inside.iter().rposition(is_dots)) else { return whole(false) };
    let (before, after) = (span.text[..dots.start()].trim(), span.text[dots.end()..].trim());
    let mut out = Vec::new();
    if !before.is_empty() {
        let right = inside[..first].iter().map(|word| word.bounds.x1).reduce(f32::max).unwrap_or(x0);
        out.push(Piece { text: before.to_owned(), left: x0, right, is_leader: false });
    }
    let (left, right) = (inside[first].bounds.x0, inside[last].bounds.x1);
    out.push(Piece { text: dots.as_str().trim().to_owned(), left, right, is_leader: true });
    if !after.is_empty() {
        let left = inside[last + 1..].iter().map(|word| word.bounds.x0).reduce(f32::min).unwrap_or(x1);
        out.push(Piece { text: after.to_owned(), left, right: x1, is_leader: false });
    }
    out
}

/// A run of text in straightened coordinates.
struct Place<'a> {
    span: &'a Span,
    bounds: Rect,
    base: f32,
}

fn place<'a>(span: &'a Span, frame: &Frame) -> Place<'a> {
    if !frame.is_tilted() {
        return Place { span, bounds: span.bounds, base: span.origin.y };
    }
    let origin = frame.to_straight(span.origin);
    let width = (span.bounds.x1 - span.bounds.x0) / frame.angle.cos();
    let (top, bottom) = (origin.y - span.ascender * span.size, origin.y - span.descender * span.size);
    Place { span, bounds: Rect::new(origin.x, top, origin.x + width, bottom), base: origin.y }
}

/// Line by line, from left to right. A line takes the runs whose baseline is near that of its first, highest one, so that a raised sign
/// ("BABOK®") stays in its line and does not become one of its own.
fn in_reading_order(mut places: Vec<Place<'_>>) -> Vec<Place<'_>> {
    places.sort_by(|a, b| a.base.total_cmp(&b.base));
    let mut lines: Vec<Vec<Place<'_>>> = Vec::new();
    for place in places {
        match lines.last_mut() {
            Some(line) if place.base - line[0].base < ROW_TOLERANCE * place.span.size.max(line[0].span.size) => line.push(place),
            _ => lines.push(vec![place]),
        }
    }
    lines.iter_mut().for_each(|line| line.sort_by(|a, b| a.bounds.x0.total_cmp(&b.bounds.x0)));
    lines.into_iter().flatten().collect()
}

/// Whether the two texts need a space between them.
fn needs_space(before: &str, after: &str, gap: f32, size: f32) -> bool {
    let (last, first) = (before.chars().next_back(), after.chars().next());
    let is_cjk_at = |c: Option<char>| c.is_some_and(is_cjk);
    gap > 0.12 * size && last != Some(' ') && first != Some(' ') && !is_cjk_at(last) && !is_cjk_at(first)
}

/// The cells of a page, line by line. `is_scan`: the text is the layer an OCR put there, with the coordinates of `frame`.
pub fn read_cells(page: &PageText, frame: &Frame, is_scan: bool) -> Vec<Cell> {
    let is_in_direction = |line: &&crate::drawing::page_text::Line| {
        if frame.is_tilted() { (line.direction.y.atan2(line.direction.x) - frame.angle).abs() <= MAX_TILT } else { line.is_level() }
    };
    let is_text = |span: &&Span| !span.text.trim().is_empty() && span.size > 1.0;
    // an OCR often puts signs that are not there between title and page number ("—_", "=.")
    let is_readable = |span: &&Span| {
        let is_word = |c: char| c.is_ascii_alphanumeric() || ('\u{c0}'..='\u{1ef9}').contains(&c) || has_foreign_script(c.encode_utf8(&mut [0; 4]));
        !is_scan || span.text.chars().any(is_word) || is_leader(&span.text)
    };
    let lines = page.lines.iter().filter(is_in_direction);
    let spans = lines.flat_map(|line| &line.spans).filter(is_text).filter(is_readable);
    let places = in_reading_order(spans.map(|span| place(span, frame)).collect());

    let mut words = Words { page, words: None };
    let mut cells: Vec<Cell> = Vec::new();
    for Place { span, bounds, base } in places {
        let (style, size) = (style_of(span), span.size);
        let parts = if frame.is_tilted() {
            vec![Piece { text: span.text.clone(), left: bounds.x0, right: bounds.x1, is_leader: is_leader(&span.text) }]
        } else {
            pieces(span, &mut words)
        };
        for Piece { text, left, right, is_leader } in parts {
            let length = text.trim().chars().count();
            let joins = |last: &&mut Cell| {
                let gap = left - last.bounds.x1;
                let is_page = gap > PAGE_GAP * size && LETTERS.is_match(&last.text) && is_page_number(&text);
                last.leader.is_some() == is_leader
                    && (last.base - base).abs() < ROW_TOLERANCE * size.max(last.size)
                    && -0.3 * size <= gap
                    && gap < MERGE_GAP * size
                    && !is_page
            };
            if let Some(last) = cells.last_mut().filter(joins) {
                if needs_space(&last.text, &text, left - last.bounds.x1, size) {
                    last.text.push(' ');
                }
                last.text += &text;
                last.bounds.x1 = last.bounds.x1.max(right);
                last.bounds.y0 = last.bounds.y0.min(bounds.y0);
                last.bounds.y1 = last.bounds.y1.max(bounds.y1);
                if length > last.style_length {
                    (last.style, last.style_length) = (style.clone(), length); // a few characters in italics do not count
                }
                continue;
            }
            let area = Rect::new(left, bounds.y0, right, bounds.y1);
            cells.push(Cell { leader: is_leader.then_some(Leader::Text), ..Cell::new(text, area, base, size, style.clone()) });
        }
    }
    cells
}

/// The cells by row, from top to bottom, each row from left to right.
pub(super) fn rows_of(mut cells: Vec<Cell>) -> Vec<Vec<Cell>> {
    cells.sort_by(|a, b| a.base.total_cmp(&b.base).then(a.bounds.x0.total_cmp(&b.bounds.x0)));
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    for cell in cells {
        match rows.last_mut() {
            Some(row) if (row[0].base - cell.base).abs() < ROW_TOLERANCE * cell.size.max(row[0].size) => row.push(cell),
            _ => rows.push(vec![cell]),
        }
    }
    rows.iter_mut().for_each(|row| row.sort_by(|a, b| a.bounds.x0.total_cmp(&b.bounds.x0)));
    rows
}
