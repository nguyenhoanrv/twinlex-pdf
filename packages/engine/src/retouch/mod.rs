//! Repairs of the translated PDF that BabelDOC leaves to do, with the paragraphs of the map before it is written.
//!
//! 1. Headings that came out too small ([`headings`]).
//! 2. Reference lists that were laid out as prose ([`references`]).
//! 3. Numbered lists with items of different sizes ([`lists`]).
//!
//! Every change is tried on a copy of the page first, and kept only if no other word of the page disappears or gets drawn over ([`is_safe`]).
//! Then only the contents of the page are replaced, so outline entries and links that lead to it stay. Pages that are shown turned are left
//! alone. On any error the PDF is as it was.

mod headings;
mod lists;
mod references;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use mupdf::pdf::{PdfDocument, PdfLink, PdfPage};
use mupdf::{Error, Rect};
use regex::Regex;
use serde_json::{Value, json};

pub use references::{is_heading, is_reference_entry, is_reference_list, reference_rows};

use crate::cancel::{self, CancellationToken};
use crate::drawing::page_swap::{add_links, copy_pages, remove_links, swap_in};
use crate::drawing::page_text::Word;
use crate::drawing::save::save_over;
use crate::drawing::{Face, Faces, PageText, Span, area, area_of, grown, holds_point, middle, overlap};
use crate::file_errors::open_pdf;

/// The sizes to try, as parts of the size in the source; a smaller one is not worth the change.
const SCALES: [f32; 5] = [1.0, 0.96, 0.92, 0.88, 0.84];

static BOLD_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?i)bold|black|heavy|semibold|demi").expect("a valid pattern"));
static SERIF_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(?i)serif|times|roman|georgia|garamond|minion|cambria|palatino|book").expect("a valid pattern"));
static ITALIC_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?i)italic|oblique").expect("a valid pattern"));
static MATH_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("(?i)cmmi|cmsy|cmex|msam|msbm|eur[mbs]|rsfs|math|symbol|stix").expect("a valid pattern"));

fn is_bold(span: &Span) -> bool {
    span.is_bold || BOLD_NAME.is_match(&span.font)
}

/// The font that comes closest to the one of `span`.
fn face_of(span: &Span) -> Face {
    let is_serif = (span.is_serif || SERIF_NAME.is_match(&span.font)) && !span.font.to_lowercase().contains("sans");
    Face { is_serif, is_bold: is_bold(span) }
}

/// Whether one plain font cannot show the text: it is italic, raised or part of a formula.
fn is_special(span: &Span) -> bool {
    span.is_raised || span.is_italic || ITALIC_NAME.is_match(&span.font) || MATH_NAME.is_match(&span.font)
}

/// A paragraph of the map that BabelDOC laid out.
#[derive(Clone, Debug)]
pub struct Paragraph {
    /// Where it is in the map.
    pub row: usize,
    /// From 0.
    pub page: usize,
    pub is_title: bool,
    pub source: String,
    pub translation: String,
    /// Its place on the source page, and where its translation is.
    pub place: [f64; 4],
    pub drawn: Vec<[f64; 4]>,
}

impl Paragraph {
    /// `None` for what was drawn after BabelDOC, or is not whole.
    fn read((row, record): (usize, &Value)) -> Option<Self> {
        if record["kind"] != "body" {
            return None;
        }
        let place = |value: &Value| -> Option<[f64; 4]> {
            value.as_array()?.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>()?.try_into().ok()
        };
        Some(Self {
            row,
            page: usize::try_from(record["page"].as_u64()?).ok()?.checked_sub(1)?,
            is_title: record["layout_label"] == "title",
            source: record["src_text"].as_str()?.to_owned(),
            translation: record["dst_text"].as_str().unwrap_or_default().to_owned(),
            place: place(&record["src_box"])?,
            drawn: record["dst_boxes"].as_array().into_iter().flatten().filter_map(place).collect(),
        })
    }
}

/// The paragraphs of the map that BabelDOC laid out, in reading order.
pub fn paragraphs_of(records: &[Value]) -> Vec<Paragraph> {
    let mut found: Vec<Paragraph> = records.iter().enumerate().filter_map(Paragraph::read).collect();
    found.sort_by_key(|paragraph| paragraph.page);
    found
}

/// What was changed: for each paragraph the number of its page, from 1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub headings: Vec<usize>,
    pub references: Vec<usize>,
    /// Left as BabelDOC drew them, because a change would hit their neighbours.
    pub skipped: Vec<usize>,
    pub lists: Vec<usize>,
}

/// One paragraph drawn again.
struct Edit {
    /// Where the map has it.
    rows: Vec<usize>,
    kind: Kind,
    /// Its own areas on the translated page: the words there may go.
    own: Vec<Rect>,
    /// The areas whose text went.
    erased: Vec<Rect>,
    drawn: Rect,
    /// The links that come back with it.
    links: Vec<PdfLink>,
    /// Its new place.
    place: [f64; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Heading,
    Reference,
    ListItem,
}

/// A page with what it shows.
struct Trial {
    document: PdfDocument,
    words: Vec<Word>,
}

impl Trial {
    /// A copy of page `page` of `document`.
    fn of(document: &PdfDocument, page: usize) -> Result<Self, Error> {
        let document = copy_pages(document, [page])?;
        let words = words_of(&document)?;
        Ok(Self { document, words })
    }

    fn copy(&self) -> Result<PdfDocument, Error> {
        copy_pages(&self.document, [0])
    }
}

fn words_of(document: &PdfDocument) -> Result<Vec<Word>, Error> {
    Ok(PageText::read(&document.load_page(0)?)?.words())
}

fn is_mostly_inside(rect: &Rect, areas: &[Rect]) -> bool {
    if area(rect) == 0.0 {
        return areas.iter().any(|one| holds_point(one, middle(rect)));
    }
    let half = area(rect) / 2.0;
    areas.iter().any(|one| {
        let shared = Rect::new(rect.x0.max(one.x0), rect.y0.max(one.y0), rect.x1.min(one.x1), rect.y1.min(one.y1));
        area(&shared) >= half
    })
}

/// How often each word is there; it is the same word when it also starts at the same whole point.
fn counted<'a>(words: impl IntoIterator<Item = &'a Word>) -> HashMap<(&'a str, i32, i32), usize> {
    let mut counts = HashMap::new();
    for word in words {
        *counts.entry((&word.text[..], word.bounds.x0.round() as i32, word.bounds.y0.round() as i32)).or_default() += 1;
    }
    counts
}

/// Whether all words of `before` are in `after`.
fn are_kept<'a>(before: impl IntoIterator<Item = &'a Word>, after: &[Word]) -> bool {
    let after = counted(after);
    counted(before).iter().all(|(word, count)| after.get(word).is_some_and(|left| left >= count))
}

/// Whether the changes spared the rest of the page: every word that is not the paragraphs' own is still there, in the same place, and nothing
/// new was drawn over it.
fn is_safe(before: &[Word], after: &[Word], edits: &[Edit]) -> bool {
    let own: Vec<Rect> = edits.iter().flat_map(|edit| edit.own.iter().copied()).collect();
    are_kept(before.iter().filter(|word| !is_mostly_inside(&word.bounds, &own)), after)
        && edits.iter().all(|edit| {
            let drawn = grown(edit.drawn, -0.5, -0.5);
            !before.iter().any(|word| overlap(&word.bounds, &drawn) && !is_mostly_inside(&word.bounds, &edit.own))
        })
}

/// Everything the page shows, text, images and drawings, except what touches `own`.
fn obstacles(page: &PdfPage, text: &PageText, own: &[Rect]) -> Result<Vec<Rect>, Error> {
    let drawings = page.drawings()?.into_iter().map(|drawing| drawing.rect);
    let all = text.blocks.iter().chain(&text.images).copied().chain(drawings);
    Ok(all.filter(|one| area(one) > 0.0 && !own.iter().any(|own| overlap(one, own))).collect())
}

fn areas_of(page: &PdfPage, places: &[[f64; 4]]) -> Result<Vec<Rect>, Error> {
    places.iter().map(|place| area_of(page, place)).collect()
}

/// What the steps for one page work with.
struct Page<'a> {
    source: &'a PdfDocument,
    page: PdfPage,
    text: PageText,
    index: usize,
    faces: &'a Faces,
}

/// The translation that is being repaired.
struct Work<'a> {
    source: &'a PdfDocument,
    target: PdfDocument,
    faces: &'a Faces,
    report: Report,
    paragraphs: Vec<Paragraph>,
    /// The rows of restored references.
    restored: HashSet<usize>,
    is_changed: bool,
}

impl<'a> Work<'a> {
    fn page(&self, index: usize) -> Result<Page<'a>, Error> {
        let page = self.source.load_pdf_page(index as i32)?;
        let text = PageText::read(&page)?;
        Ok(Page { source: self.source, page, text, index, faces: self.faces })
    }

    fn is_turned(&self, index: usize) -> Result<bool, Error> {
        Ok(self.source.load_pdf_page(index as i32)?.rotation()? != 0 || self.target.load_pdf_page(index as i32)?.rotation()? != 0)
    }

    /// Repairs the titles and the references with these rows on a page. All at once, which is enough for most pages, as reading the page back
    /// is the slow part; when that hurts the page, one by one.
    fn fix_paragraphs(&mut self, index: usize, titles: &[usize], references: &[usize]) -> Result<(), Error> {
        let here: Vec<Paragraph> = self.paragraphs.iter().filter(|one| one.page == index).cloned().collect();
        let of = |rows: &[usize]| here.iter().filter(|one| rows.contains(&one.row)).collect::<Vec<_>>();
        let (titles, references) = (of(titles), of(references));
        let (page, mut current) = (self.page(index)?, Trial::of(&self.target, index)?);
        let attempt = |from: &Trial, titles: &[&Paragraph], references: &[&Paragraph]| {
            let mut trial = from.copy()?;
            let mut edits = Vec::new();
            for title in titles {
                edits.extend(headings::redraw(&page, &mut trial, title, &here)?);
            }
            if !references.is_empty() {
                edits.extend(references::restore(&page, &mut trial, references)?);
            }
            let words = if edits.is_empty() { Vec::new() } else { words_of(&trial)? };
            Ok::<_, Error>((Trial { document: trial, words }, edits))
        };
        let (trial, mut kept) = attempt(&current, &titles, &references)?;
        let mut skipped = 0;
        if is_safe(&current.words, &trial.words, &kept) {
            current = trial;
        } else {
            kept.clear();
            let ones = titles.iter().map(|one| (std::slice::from_ref(one), &[][..]));
            for (title, reference) in ones.chain(references.iter().map(|one| (&[][..], std::slice::from_ref(one)))) {
                let (trial, edits) = attempt(&current, title, reference)?;
                if edits.is_empty() {
                    continue;
                }
                if is_safe(&current.words, &trial.words, &edits) {
                    current = trial;
                    kept.extend(edits);
                } else {
                    skipped += 1;
                }
            }
        }
        self.report.skipped.extend(std::iter::repeat_n(index + 1, skipped));
        self.keep(index, &current.document, kept)
    }

    fn fix_lists(&mut self, index: usize) -> Result<(), Error> {
        let here: Vec<Paragraph> =
            self.paragraphs.iter().filter(|one| one.page == index && !self.restored.contains(&one.row)).cloned().collect();
        let page = self.page(index)?;
        let found = lists::lists_of(&page, &here)?;
        if found.is_empty() {
            return Ok(());
        }
        let (mut current, mut kept, mut skipped) = (Trial::of(&self.target, index)?, Vec::new(), 0);
        for list in &found {
            let mut document = current.copy()?;
            let Some(edits) = lists::redraw(&page, &mut document, list)? else { continue };
            let words = words_of(&document)?;
            if is_safe(&current.words, &words, &edits) {
                current = Trial { document, words };
                kept.extend(edits);
            } else {
                skipped += 1;
            }
        }
        self.report.skipped.extend(std::iter::repeat_n(index + 1, skipped));
        self.keep(index, &current.document, kept)
    }

    /// Moves the repaired page into the translation.
    fn keep(&mut self, index: usize, repaired: &PdfDocument, edits: Vec<Edit>) -> Result<(), Error> {
        if edits.is_empty() {
            return Ok(());
        }
        swap_in(&mut self.target, index, repaired, 0)?;
        let mut page = self.target.load_pdf_page(index as i32)?;
        // links of the erased text go, and those of the source come back
        remove_links(&self.target, &mut page, |link| edits.iter().flat_map(|edit| &edit.erased).any(|erased| overlap(link, erased)))?;
        let back: Vec<PdfLink> = edits.iter().flat_map(|edit| edit.links.iter().cloned()).collect();
        add_links(&mut self.target, &mut page, &back);
        for edit in edits {
            for paragraph in self.paragraphs.iter_mut().filter(|one| edit.rows.contains(&one.row)) {
                paragraph.drawn = vec![edit.place];
                if edit.kind == Kind::Reference {
                    paragraph.translation = paragraph.source.clone();
                }
            }
            match edit.kind {
                Kind::Heading => self.report.headings.push(index + 1),
                Kind::Reference => self.report.references.push(index + 1),
                Kind::ListItem => self.report.lists.push(index + 1),
            }
        }
        self.is_changed = true;
        Ok(())
    }
}

/// What [`retouch`] works with besides the files.
pub struct Options<'a> {
    /// The source keys of the paragraphs the user edited by hand: their translation stays.
    pub edited: &'a HashSet<String>,
    /// What the translation has on the pages that are not in this run.
    pub others: &'a [Value],
    /// All pages that are translated, from 0, those of this run included.
    pub known: &'a BTreeSet<usize>,
    pub cancel: &'a CancellationToken,
    /// Called with how many of how many pages are done.
    pub progress: &'a dyn Fn(usize, usize),
}

/// Repairs `output`, BabelDOC's translation of `source`. The paragraphs of the map in `records` get their new places, and a reference that is
/// shown as in the source its text; `dst_raw` stays the translation of the model, which the memory and the edit box work with. `None` when the
/// two PDFs have different numbers of pages.
pub fn retouch(source: &Path, output: &Path, records: &mut [Value], options: &Options<'_>) -> anyhow::Result<Option<Report>> {
    let (source, target) = (open_pdf(source)?, open_pdf(output)?);
    let count = source.page_count()? as usize;
    if target.page_count()? as usize != count {
        return Ok(None);
    }
    let paragraphs: Vec<Paragraph> = paragraphs_of(records).into_iter().filter(|paragraph| paragraph.page < count).collect();
    let references = reference_rows(&source, &paragraphs, &paragraphs_of(options.others), options.known)?;
    let restored: HashSet<usize> = references.iter().copied().collect();
    let faces = Faces::load()?;
    let mut work = Work { source: &source, target, faces: &faces, report: Report::default(), paragraphs, restored, is_changed: false };

    let (mut todo, mut pages) = (BTreeMap::<usize, [Vec<usize>; 2]>::new(), BTreeSet::new());
    for paragraph in &work.paragraphs {
        pages.insert(paragraph.page);
        if work.restored.contains(&paragraph.row) {
            if !records[paragraph.row]["source_key"].as_str().is_some_and(|key| options.edited.contains(key)) {
                todo.entry(paragraph.page).or_default()[1].push(paragraph.row);
            }
        } else if paragraph.is_title {
            todo.entry(paragraph.page).or_default()[0].push(paragraph.row);
        }
    }
    let turned = pages.iter().filter_map(|&page| work.is_turned(page).map(|is| is.then_some(page)).transpose());
    for page in turned.collect::<Result<Vec<_>, _>>()? {
        pages.remove(&page);
        todo.remove(&page);
    }
    let total = todo.len();
    for (done, (page, [titles, references])) in todo.into_iter().enumerate() {
        cancel::check(options.cancel)?;
        (options.progress)(done, total);
        work.fix_paragraphs(page, &titles, &references)?;
    }
    for page in pages {
        cancel::check(options.cancel)?;
        work.fix_lists(page)?;
    }
    if work.is_changed {
        save_over(work.target, output)?;
        for paragraph in work.paragraphs {
            let record = &mut records[paragraph.row];
            record["dst_boxes"] = json!(paragraph.drawn);
            record["dst_text"] = paragraph.translation.into();
        }
    }
    Ok(Some(work.report))
}
