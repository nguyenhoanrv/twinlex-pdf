//! Reference lists: BabelDOC merges their entries into one paragraph and lays it out as prose, while the underlines of the addresses stay where
//! they were, and every link is lost. Such a paragraph is replaced with the same part of the source page: the original text, the underlines in
//! their place and the links. The other text of the source page is not carried along.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use mupdf::pdf::PdfDocument;
use mupdf::{Error, Rect};
use regex::Regex;

use super::{Edit, Kind, Page, Paragraph, areas_of, are_kept, is_bold, is_mostly_inside, words_of};
use crate::drawing::erase::{What, erase};
use crate::drawing::page_swap::{copy_pages, links};
use crate::drawing::page_text::{Word, dominant};
use crate::drawing::show_page::show_parts;
use crate::drawing::{PageText, area_of, grown, holds_point, middle, overlap};

/// How much a part grows when leftover underlines are erased: a line counts with its width, and ends right at the edge. Points.
const LINE_PAD: f32 = 1.0;
/// The longest entry of a numbered list outside of a references section.
const MAX_ENTRY: usize = 400;
/// The title of a references section is bold, or at least this much larger than the text of the page.
const TITLE_SIZE: f32 = 1.1;

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

static URL: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)(?:https?://|www\.)\S+"));
static DOI: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\bdoi\b|\b10\.\d{4,9}/"));
static NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"\d+"));
static MARKER: LazyLock<Regex> = LazyLock::new(|| pattern(r"\[(\d{1,3})\]"));
static ENTRY_START: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*(?:\[\d{1,3}\]|\d{1,3}\.\s|\(\d{1,3}\)\s)"));
static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    let names = r"references?(?:\s+and\s+notes)?|reference\s+(?:list|materials?)|bibliography|works\s+cited|literature\s+cited|further\s+reading|citations|sources|tài\s+liệu\s+tham\s+khảo|参考文献|引用文献";
    pattern(&format!(r"(?i)^\s*(?:(?:\d{{1,2}}|[IVX]{{1,4}}|[A-Z])\.?\s+)?(?:{names})\s*:?\s*$"))
});

/// Whether a whole line is the title of a references section.
pub fn is_heading(line: &str) -> bool {
    HEADING.is_match(line)
}

fn has_year(text: &str) -> bool {
    NUMBER.find_iter(text).any(|number| {
        let digits: Vec<u32> = number.as_str().chars().map(|c| c.to_digit(10).unwrap_or(10)).collect();
        digits.len() == 4 && matches!(digits[..2], [1, 8 | 9] | [2, 0])
    })
}

/// Inside a references section: whether a paragraph looks like an entry, with a year, an address, a DOI or a number in front.
pub fn is_reference_entry(text: &str) -> bool {
    has_year(text) || URL.is_match(text) || DOI.is_match(text) || ENTRY_START.is_match(text)
}

/// Outside of a references section: whether a text is one or more entries `[n] ...`, numbered one after the other from its start, each with
/// an address and not too long. A paragraph of prose that cites `[1]` and `[2]` does not start with a marker.
pub fn is_reference_list(text: &str) -> bool {
    let markers: Vec<(usize, u32)> = MARKER
        .captures_iter(text)
        .filter_map(|found| Some((found.get(0)?.start(), found[1].chars().try_fold(0, |all, c| Some(all * 10 + c.to_digit(10)?))?)))
        .collect();
    let Some(&(start, _)) = markers.first() else { return false };
    let is_numbered = markers.windows(2).all(|pair| pair[1].1 == pair[0].1 + 1);
    let ends = markers.iter().skip(1).map(|marker| marker.0).chain([text.len()]);
    let mut entries = markers.iter().zip(ends).map(|(&(from, _), to)| &text[from..to]);
    text[..start].trim().is_empty() && is_numbered && entries.all(|entry| URL.is_match(entry) && entry.chars().count() <= MAX_ENTRY)
}

/// The page and the area of every title of a references section on `pages`. An entry "References" of a contents page is neither bold nor larger
/// than the text.
fn section_titles(source: &PdfDocument, pages: impl Iterator<Item = usize>) -> Result<Vec<(usize, Rect)>, Error> {
    let mut found = Vec::new();
    for index in pages {
        let text = PageText::read(&source.load_page(index as i32)?)?;
        let mut lines = text.lines.iter().filter(|line| is_heading(&line.text())).peekable();
        if lines.peek().is_none() {
            continue;
        }
        let body = dominant(text.spans()).map_or(0.0, |span| span.size);
        for line in lines {
            let main = dominant(line.spans.iter().filter(|span| !span.text.trim().is_empty()));
            if main.is_some_and(|main| is_bold(main) || main.size >= TITLE_SIZE * body) {
                found.push((index, line.bounds));
            }
        }
    }
    Ok(found)
}

/// The rows of the paragraphs to show as in the source, out of `paragraphs`, which are in reading order.
///
/// A section goes on over the pages until the next title, which may be on a page that is not in this run: `others` are the paragraphs the
/// rest of the translation has, and `known` all pages whose paragraphs are in one of the two lists. Where a page in between is not known, the
/// section may have ended there, and what follows is not taken for its entries.
pub fn reference_rows(
    source: &PdfDocument,
    paragraphs: &[Paragraph],
    others: &[Paragraph],
    known: &BTreeSet<usize>,
) -> Result<BTreeSet<usize>, Error> {
    let mut rows = BTreeSet::new();
    let Some(last) = paragraphs.last() else { return Ok(rows) };
    let mut all: Vec<(&Paragraph, bool)> =
        paragraphs.iter().map(|paragraph| (paragraph, true)).chain(others.iter().map(|paragraph| (paragraph, false))).collect();
    all.sort_by_key(|(paragraph, _)| paragraph.page);
    for (index, title) in section_titles(source, known.range(..=last.page).copied())? {
        let page = source.load_pdf_page(index as i32)?;
        let end = (index..).find(|page| !known.contains(page)).unwrap_or(index);
        for &(paragraph, is_own) in all.iter().filter(|(paragraph, _)| (index..end).contains(&paragraph.page)) {
            if paragraph.page == index {
                let area = area_of(&page, &paragraph.place)?;
                let is_under = area.y0 >= title.y1 - 1.0 && area.x0 < title.x1 && area.x1 > title.x0;
                if holds_point(&area, middle(&title)) || !is_under {
                    continue; // the title itself, or not below it in its column
                }
            }
            if paragraph.is_title {
                break; // the next section
            }
            if is_own && is_reference_entry(&paragraph.source) {
                rows.insert(paragraph.row);
            }
        }
    }
    rows.extend(paragraphs.iter().filter(|paragraph| is_reference_list(&paragraph.source)).map(|paragraph| paragraph.row));
    Ok(rows)
}

/// A copy of page `index` without the text outside of `parts`. A clip alone hides that text but leaves it in the PDF: a search or a selection
/// would find the whole source page again under the translation.
fn only_parts(source: &PdfDocument, index: usize, parts: &[Rect], words: &[Word]) -> Result<PdfDocument, Error> {
    let is_inside: Vec<bool> = words.iter().map(|word| is_mostly_inside(&word.bounds, parts)).collect();
    let mut gone = Vec::new();
    let mut from = 0;
    for line in words.chunk_by(|a, b| a.line == b.line) {
        let inside = &is_inside[from..from + line.len()];
        from += line.len();
        if inside.iter().any(|is| *is) {
            gone.extend(line.iter().zip(inside).filter(|(_, is)| !**is).map(|(word, _)| word.bounds));
        } else {
            gone.extend(line.iter().map(|word| word.bounds).reduce(|a, b| a.union(&b))); // many areas are slow
        }
    }
    // the middle of the line: the full height would also take letters of the lines above and below
    let gone = gone.into_iter().map(|one| grown(one, 0.0, -(one.y1 - one.y0) / 4.0));
    let copy = copy_pages(source, [index])?;
    erase(&mut copy.load_pdf_page(0)?, gone, What::Text)?;
    let kept = words.iter().zip(&is_inside).filter(|(_, is)| **is).map(|(word, _)| word);
    if are_kept(kept, &words_of(&copy)?) {
        Ok(copy)
    } else {
        copy_pages(source, [index]) // a letter of an entry went too: better hidden text than a damaged reference
    }
}

/// Replaces `references` on the one page of `target` with the same parts of the source page, drawn together.
pub(super) fn restore(page: &Page<'_>, target: &mut PdfDocument, references: &[&Paragraph]) -> Result<Vec<Edit>, Error> {
    let mut out = target.load_pdf_page(0)?;
    let mut parts = Vec::new();
    for reference in references {
        parts.push((area_of(&page.page, &reference.place)?, areas_of(&out, &reference.drawn)?));
    }
    let areas = || parts.iter().flat_map(|(part, drawn)| std::iter::once(part).chain(drawn).copied());
    erase(&mut out, areas(), What::Text)?; // exactly these areas, so that the lines of neighbours stay
    let mut out = target.load_pdf_page(0)?;
    erase(&mut out, areas().map(|area| grown(area, LINE_PAD, LINE_PAD)), What::LineArt)?;
    let shown: Vec<Rect> = parts.iter().map(|(part, _)| *part).collect();
    let donor = only_parts(page.source, page.index, &shown, &page.text.words())?;
    show_parts(target, &mut target.load_pdf_page(0)?, &donor, 0, &shown)?;

    let links = links(&page.page)?;
    let edits = references.iter().zip(parts).map(|(reference, (part, own))| Edit {
        rows: vec![reference.row],
        kind: Kind::Reference,
        erased: std::iter::once(part).chain(own.iter().copied()).collect(),
        own,
        drawn: part,
        links: links.iter().filter(|link| overlap(&link.bounds, &part)).cloned().collect(),
        place: reference.place,
    });
    Ok(edits.collect())
}
