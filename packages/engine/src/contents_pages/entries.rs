//! Finds contents pages, and lists of figures and tables, by the places of their text.
//!
//! Cells on one height are a row, and rows make entries of the form [section number] title [page number]. A page is a contents page when
//! nearly all of its rows have that form and the page numbers grow from top to bottom.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use mupdf::Rect;
use mupdf::drawing::Drawing;
use regex::Regex;
use twinlex_contracts::cjk::{has_cjk, is_cjk};
use unicode_normalization::UnicodeNormalization;

use super::cells::{Cell, LETTERS, read_cells, rows_of};
use super::frame::Frame;
use super::leaders::drawn_leader;
use super::median;
use crate::drawing::PageText;

/// How many entries make a page a contents page.
const MIN_ENTRIES: usize = 6;
/// A page titled "Contents" or "List of Figures" needs only so many.
const SHORT_ENTRIES: usize = 3;
/// And a page next to a contents page, usually the short last one, only so many.
pub(super) const NEIGHBOR_ENTRIES: usize = 2;
/// In Japanese contents the second line of an entry may start this many em left of the first.
const HANGING_INDENT: f32 = 4.0;
/// The next line of a wrapped title is less than this below the one before (in em).
const CONTINUATION_PITCH: f32 = 1.8;
/// Rows without a page number may be this part of the entries, and more on a page titled "Contents", which may have a heading for each
/// chapter.
const MAX_HEADINGS: f32 = 0.25;
const MAX_TITLED_HEADINGS: f32 = 0.5;
/// This part of the page numbers has to follow the one before. OCR misreads some.
const IN_ORDER: f32 = 0.9;
const OCR_IN_ORDER: f32 = 0.75;
/// Rows in this part of the page at its top and bottom are running heads and feet.
const MARGIN: f32 = 0.1;
/// Points. Page numbers are aligned to the right when their right edges differ by less.
const ALIGNED_SPREAD: f32 = 3.0;
/// The boxes of an OCR end up to 4 points apart where the numbers end at the same place.
const OCR_ALIGNED_SPREAD: f32 = 6.0;

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

/// 1, 1.1, A.1, 第3章. OCR often reads "3.1" as "3-1" or "3,1".
static NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:第\d{1,3}[章節編部]|(?:[A-Z]|\d{1,3})(?:[.\-–,:]\d{1,3})*[.,]?)$"));
/// 23, xv, A-1.
static PAGE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?:\d{1,4}|[ivxlcdm]{1,8}|[IVXLCDM]{1,8}|[A-Z]{1,2}[-–.]?\d{1,4})$"));
static APPENDIX_PAGE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^([A-Z]{1,2})[-–.]?(\d{1,4})$"));
/// A section number OCR misread ("4.1" as "4a"); it needs a digit.
static LOOSE_NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[0-9A-Za-z.\-,:]{1,5}$"));
static TITLE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)\b(?:contents|table of contents|list of (?:figures|tables|algorithms|illustrations|exercises))\b|目\s*次|図\s*目次|表\s*目次",
    )
});

/// One entry.
#[derive(Clone, Debug)]
pub struct Entry {
    pub number: Option<Cell>,
    /// The lines of the title.
    pub lines: Vec<Cell>,
    pub page: Cell,
    pub leader: Option<Cell>,
    /// How far right the column of the entry goes.
    pub limit: f32,
    /// The page numbers of the column are aligned to the right.
    pub is_aligned: bool,
}

impl Entry {
    pub fn title(&self) -> String {
        let mut title = String::new();
        for line in self.lines.iter().map(|line| line.text.trim()) {
            let (last, first) = (title.chars().next_back(), line.chars().next());
            // "state-of-the-" goes on with "art", and Japanese has no spaces
            let is_hyphenated = last == Some('-')
                && title.chars().rev().nth(1).is_some_and(char::is_alphabetic)
                && first.is_some_and(char::is_lowercase);
            if last.is_some_and(|last| !is_cjk(last)) && !first.is_some_and(is_cjk) && !is_hyphenated {
                title.push(' ');
            }
            title += line;
        }
        title
    }

    pub fn last_line(&self) -> &Cell {
        self.lines.last().expect("an entry has a title")
    }
}

/// A row with only a title, such as "Contents", and running heads and feet.
#[derive(Clone, Debug)]
pub struct Heading {
    pub line: Cell,
    pub limit: f32,
}

/// What is translated on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Heading(usize),
    Entry(usize),
}

#[derive(Clone, Debug)]
pub struct ContentsPage {
    /// From 0.
    pub index: usize,
    pub width: f32,
    pub height: f32,
    pub entries: Vec<Entry>,
    pub headings: Vec<Heading>,
    /// The usual distance from a title to its page number.
    pub gap: f32,
    /// How far right text may go.
    pub right_limit: f32,
    pub frame: Frame,
}

impl ContentsPage {
    /// Everything that is translated with its source text, in reading order.
    pub fn parts(&self) -> Vec<(Part, String)> {
        let parts = (0..self.headings.len()).map(Part::Heading).chain((0..self.entries.len()).map(Part::Entry));
        parts.map(|part| (part, self.text_of(part))).filter(|(_, text)| LETTERS.is_match(text)).collect()
    }

    pub fn text_of(&self, part: Part) -> String {
        match part {
            Part::Heading(i) => self.headings[i].line.text.trim().to_owned(),
            Part::Entry(i) => self.entries[i].title(),
        }
    }

    /// The box around a heading, or around an entry from its number to its page number.
    pub fn area_of(&self, part: Part) -> Rect {
        match part {
            Part::Heading(i) => self.headings[i].line.bounds,
            Part::Entry(i) => {
                let entry = &self.entries[i];
                let cells = entry.number.iter().chain(&entry.lines);
                cells.fold(entry.page.bounds, |area, cell| area.union(&cell.bounds))
            }
        }
    }
}

fn normalized(text: &str) -> String {
    text.trim().nfkc().collect()
}

/// A page number without the sign after it ("7." of an OCR).
fn clean_page(text: &str) -> String {
    normalized(text).trim_end_matches(['.', ',', ';', ':']).to_owned()
}

pub(super) fn is_page_number(text: &str) -> bool {
    PAGE.is_match(&clean_page(text))
}

/// For comparing page numbers: the Roman ones of the front matter come before all others, those of appendices (A-1) after them.
fn page_value(text: &str) -> Option<i64> {
    if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()) {
        return text.parse().ok();
    }
    if let Some(found) = APPENDIX_PAGE.captures(text) {
        return Some(100_000 * i64::from(found[1].as_bytes()[0] - 64) + found[2].parse::<i64>().ok()?);
    }
    let value = |c: char| Some(match c.to_ascii_lowercase() { 'i' => 1, 'v' => 5, 'x' => 10, 'l' => 50, 'c' => 100, 'd' => 500, 'm' => 1000, _ => return None });
    let values = text.chars().map(value).collect::<Option<Vec<i64>>>()?;
    let signed = values.iter().enumerate().map(|(i, value)| if values.get(i + 1).is_some_and(|next| next > value) { -value } else { *value });
    Some(signed.sum::<i64>() - 10_000)
}

enum Row {
    Entry { number: Option<Cell>, title: Cell, page: Cell, leader: Option<Cell> },
    Title { number: Option<Cell>, title: Cell },
    /// Only a page number.
    Folio,
    Other,
}

/// `is_scan`: OCR often reads "1.2" as "Ie", so any short cell before a title is its number when the row has all three parts.
fn parse_row(row: &[Cell], is_scan: bool) -> Row {
    let leader = row.iter().find(|cell| cell.leader.is_some()).cloned();
    let mut cells: Vec<&Cell> = row.iter().filter(|cell| cell.leader.is_none()).collect();
    if leader.is_some() && cells.len() < 2 {
        return Row::Other;
    }
    let is_short = |cell: &Cell| cell.text.trim().chars().count() <= 4;
    let (count, mut page, mut number) = (cells.len(), None, None);
    if count >= 2 && (is_page_number(&cells[count - 1].text) || (is_scan && count >= 3 && is_short(cells[count - 1]))) {
        page = cells.pop();
    }
    let is_number = |cell: &Cell| NUMBER.is_match(&normalized(&cell.text));
    let is_loose = |cell: &Cell| {
        let text = cell.text.trim();
        (LOOSE_NUMBER.is_match(text) && text.contains(|c: char| c.is_ascii_digit())) || (is_scan && is_short(cell))
    };
    if cells.len() >= 2 && (is_number(cells[0]) || (page.is_some() && cells.len() == 2 && is_loose(cells[0]))) {
        number = Some(cells.remove(0).clone());
    }
    match (&cells[..], page) {
        ([title], page) if LETTERS.is_match(&title.text) => match page {
            Some(page) => Row::Entry { number, title: (*title).clone(), page: page.clone(), leader },
            None => Row::Title { number, title: (*title).clone() },
        },
        _ if row.len() == 1 && PAGE.is_match(row[0].text.trim()) => Row::Folio,
        _ => Row::Other,
    }
}

/// How far right the text of a column may go: as far as the left margin is wide. Word puts the page numbers of Japanese contents outside of
/// that, so there it is never left of the text; in English a running head must not reach the page numbers.
fn right_limit(cells: &[Cell], width: f32, left_margin: f32) -> f32 {
    let limit = width - left_margin;
    if !cells.iter().any(|cell| has_cjk(&cell.text)) {
        return limit;
    }
    cells.iter().map(|cell| cell.bounds.x1).fold(limit, f32::max)
}

/// The columns of a page with their right edges. There are two when many rows have two cells or more in the right half; in one column only
/// the page numbers are there.
fn columns(cells: Vec<Cell>, width: f32) -> Vec<(Vec<Cell>, f32)> {
    let left_margin = cells.iter().map(|cell| cell.bounds.x0).fold(f32::INFINITY, f32::min);
    let mut in_right_half: Vec<(i32, f32, usize)> = Vec::new();
    for cell in cells.iter().filter(|cell| cell.bounds.x0 >= 0.5 * width && cell.leader.is_none()) {
        let height = cell.base.round_ties_even() as i32;
        match in_right_half.iter_mut().find(|(known, ..)| *known == height) {
            Some((_, left, count)) => (*left, *count) = (left.min(cell.bounds.x0), *count + 1),
            None => in_right_half.push((height, cell.bounds.x0, 1)),
        }
    }
    let starts: Vec<f32> = in_right_half.into_iter().filter(|(.., count)| *count >= 2).map(|(_, left, _)| left).collect();
    if starts.len() >= 4 {
        let boundary = starts.into_iter().fold(f32::INFINITY, f32::min) - 1.0;
        if cells.iter().any(|cell| cell.bounds.x0 < boundary) {
            let (left, right): (Vec<_>, Vec<_>) = cells.into_iter().partition(|cell| cell.bounds.x0 < boundary);
            let limit = right_limit(&right, width, left_margin);
            return vec![(left, boundary - 6.0), (right, limit)];
        }
    }
    let limit = right_limit(&cells, width, left_margin);
    vec![(cells, limit)]
}

#[derive(Default)]
struct Found {
    entries: Vec<Entry>,
    headings: Vec<Heading>,
    /// Running heads and feet: their text is translated, the page number beside it stays.
    running: Vec<Heading>,
    /// Rows that are none of this.
    other: usize,
}

/// Whether `next` is the next line of the title that `line` is a part of.
fn goes_on(line: &Cell, next: &Cell) -> bool {
    let (step, indent) = (next.base - line.base, line.bounds.x0 - next.bounds.x0);
    let is_near = 0.0 < step && step <= CONTINUATION_PITCH * line.size.max(next.size);
    let is_page_title = TITLE.find(line.text.trim()).is_some_and(|found| found.len() == line.text.trim().len());
    if !is_near || is_page_title {
        return false;
    }
    // in Japanese contents the next line starts at the margin of the level above
    indent <= 1.0 || ((has_cjk(&line.text) || has_cjk(&next.text)) && indent <= HANGING_INDENT * line.size)
}

/// The rows of one column.
fn scan(cells: Vec<Cell>, page_height: f32, limit: f32, is_scan: bool) -> Found {
    let mut found = Found::default();
    let heading = |line| Heading { line, limit };
    let entry = |number, lines, page, leader| Entry { number, lines, page, leader, limit, is_aligned: false };
    // titles without a page number, which may go on in the next row
    let mut open: Vec<(Option<Cell>, Cell)> = Vec::new();
    let mut at_top: Vec<Entry> = Vec::new();
    let close = |open: &mut Vec<(Option<Cell>, Cell)>, found: &mut Found| found.headings.extend(open.drain(..).map(|(_, line)| heading(line)));
    for row in rows_of(cells) {
        let parsed = parse_row(&row, is_scan);
        let is_top = row[0].base < MARGIN * page_height;
        let is_entry = matches!(parsed, Row::Entry { .. });
        let is_bottom = row[0].base > (1.0 - MARGIN) * page_height && !is_entry; // the last entry may be there
        let parsed = match parsed {
            Row::Entry { number: Some(number), title, page, leader } if is_top => {
                close(&mut open, &mut found);
                at_top.push(entry(Some(number), vec![title], page, leader));
                continue;
            }
            parsed => parsed,
        };
        if is_top || is_bottom {
            close(&mut open, &mut found);
            let is_text = |cell: &Cell| LETTERS.is_match(&cell.text) && !PAGE.is_match(cell.text.trim());
            found.running.extend(row.into_iter().filter(is_text).map(heading));
            continue;
        }
        let (number, title, page) = match parsed {
            Row::Folio => continue,
            Row::Other => {
                close(&mut open, &mut found);
                found.other += 1;
                continue;
            }
            Row::Entry { number, title, page, leader } => (number, title, Some((page, leader))),
            Row::Title { number, title } => (number, title, None),
        };
        let continues = number.is_none() && open.last().is_some_and(|(_, line)| goes_on(line, &title));
        if !continues {
            close(&mut open, &mut found);
        }
        open.push((number, title));
        if let Some((page, leader)) = page {
            let number = open[0].0.take();
            let lines = open.drain(..).map(|(_, line)| line).collect();
            found.entries.push(entry(number, lines, page, leader));
        }
    }
    close(&mut open, &mut found);
    // entries that fill the page begin in its top margin; a running head has no number in the column of the numbers
    let columns: Vec<f32> = found.entries.iter().filter_map(|entry| Some(entry.number.as_ref()?.bounds.x0)).collect();
    let is_in_column = |entry: &Entry| entry.number.as_ref().is_some_and(|number| columns.iter().any(|x| (number.bounds.x0 - x).abs() <= 1.0));
    let (kept, running): (Vec<_>, Vec<_>) = at_top.into_iter().partition(is_in_column);
    found.running.extend(running.into_iter().flat_map(|entry| entry.lines).map(heading));
    found.entries.splice(0..0, kept);
    found
}

/// The contents page that `text` shows; `None` when it is another page. `least` are the entries it needs at least, when a contents page is next
/// to it. `is_scan`: the text is the layer an OCR put there. `drawings` is only asked when an entry has no leader dots in the text.
pub fn parse_page(
    text: &PageText,
    index: usize,
    page: &Rect,
    least: Option<usize>,
    is_scan: bool,
    drawings: impl FnOnce() -> Result<Vec<Drawing>, mupdf::Error>,
) -> Result<Option<ContentsPage>, mupdf::Error> {
    let (width, height) = (page.x1 - page.x0, page.y1 - page.y0);
    let frame = if is_scan { Frame::of_page(text, page) } else { Frame::STRAIGHT };
    let cells = read_cells(text, &frame, is_scan);
    if cells.len() < 4 {
        return Ok(None);
    }
    let (mut entries, mut headings, mut running, mut other) = (Vec::new(), Vec::new(), Vec::new(), 0);
    let mut limit = 0.0;
    for (cells, right) in columns(cells, width) {
        let mut found = scan(cells, height, right, is_scan);
        let edges = || found.entries.iter().map(|entry| entry.page.bounds.x1);
        let spread = edges().fold(f32::NEG_INFINITY, f32::max) - edges().fold(f32::INFINITY, f32::min);
        let is_aligned = found.entries.len() >= 4 && spread <= if is_scan { OCR_ALIGNED_SPREAD } else { ALIGNED_SPREAD };
        found.entries.iter_mut().for_each(|entry| entry.is_aligned = is_aligned);
        entries.extend(found.entries);
        headings.extend(found.headings);
        running.extend(found.running);
        (other, limit) = (other + found.other, right);
    }

    let is_titled = headings.iter().chain(&running).any(|heading: &Heading| TITLE.is_match(heading.line.text.trim()));
    let needed = least.unwrap_or(if is_titled { SHORT_ENTRIES } else { MIN_ENTRIES });
    let share = if is_titled { MAX_TITLED_HEADINGS } else { MAX_HEADINGS };
    if other > (entries.len() / if is_scan { 4 } else { 10 }).max(1)
        || entries.len() < needed
        || headings.len() as f32 > (share * entries.len() as f32).max(3.0)
    {
        return Ok(None);
    }
    let values: Vec<Option<i64>> = entries.iter().map(|entry| page_value(&clean_page(&entry.page.text))).collect();
    let read: Vec<i64> = values.iter().flatten().copied().collect();
    if (!is_scan && read.len() < values.len()) || read.len() < needed {
        return Ok(None); // OCR misreads some, which does not spoil the page
    }
    let in_order = read.windows(2).filter(|pair| pair[1] >= pair[0]).count() as f32;
    let different = read.iter().collect::<BTreeSet<_>>().len();
    let share = if is_scan { OCR_IN_ORDER } else { IN_ORDER };
    if in_order < share * (read.len() - 1) as f32 || different < entries.len().min(3) {
        return Ok(None);
    }

    headings.extend(running);
    if !frame.is_tilted() && entries.iter().any(|entry| entry.leader.is_none()) {
        let drawings = drawings()?;
        for entry in entries.iter_mut().filter(|entry| entry.leader.is_none()) {
            entry.leader = drawn_leader(&drawings, entry.last_line(), &entry.page);
        }
    }
    let gaps = entries.iter().map(|entry| entry.page.bounds.x0 - entry.last_line().bounds.x1).collect();
    let gap = median(gaps).unwrap_or(0.0).max(2.0);
    Ok(Some(ContentsPage { index, width, height, entries, headings, gap, right_limit: limit, frame }))
}
