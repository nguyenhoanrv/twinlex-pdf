//! The paragraph map, `paragraphs.json`: for each paragraph its place on the page of the source and on the translated one, and both texts.
//!
//! It is made from the document as it goes through BabelDOC: what the paragraphs were before the translation ([`SourcePage`]), what was asked
//! and answered (BabelDOC's tracking), and where the characters of the translation were put ([`drawn_boxes`]).
//!
//! Places are parts of the page's CropBox, from its top left corner, as the page is without its rotation.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use babeldoc_engine::ir::{
    BoundingBox, ParagraphOrigin, StylePool, StylesAndFormulasIrDocument, TypesettingIrDocument, TypesettingParagraph, TypesettingParagraphContent,
};
use babeldoc_engine::stages::translation::llm_only::DocumentTracking;
use babeldoc_engine::stages::translation::ordinary::PlaceholderRecord;
use chrono::{DateTime, Local};
use regex::{Captures, Regex};
use serde_json::{Value, json};
use twinlex_contracts::cjk::{join_cjk, strip_cjk_spaces};

use crate::files::write_atomic;
use crate::glossary::VERSION as ENGINE_VERSION;
use crate::json::{indented, round};
use crate::memory::{sha1_hex, source_key};
use crate::resume;
use crate::text::{one_line, strip};

pub const FILE_NAME: &str = "paragraphs.json";
const VERSION: u64 = 1;
/// How far letters reach below the baseline (g, p, the dot below in Vietnamese), as a part of the font size.
const DESCENT: f64 = 0.25;

static STYLE_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</?style[^>]*>").expect("a valid pattern"));
static FORMULA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{v(\d+)\}").expect("a valid pattern"));
static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]+").expect("a valid pattern"));

/// Which rules found the paragraphs of a translation: BabelDOC's own, or those of the engine, which measures characters better. A paragraph
/// that is found differently has another source key, so a document keeps the rules of its first translation. Kept in
/// `generator`, and while a translation is unfinished in the version of the partial work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generator {
    PythonCore,
    Engine,
}

impl Generator {
    const ENGINE: &str = "twinlex-engine";

    pub fn text(self) -> String {
        format!("{} {ENGINE_VERSION}", if self == Self::Engine { Self::ENGINE } else { "twinlex" })
    }

    /// The rules of the translation in `out_dir`, or of the partial work there; those of the engine when there is neither.
    pub fn of_translation(out_dir: &Path) -> Self {
        let file = |name| serde_json::from_str::<Value>(&std::fs::read_to_string(out_dir.join(name)).ok()?).ok();
        let map = file(FILE_NAME).map(|map| map["generator"].clone());
        let partial = || file(resume::FILE_NAME).map(|partial| partial["fingerprint"]["version"].clone());
        match map.or_else(partial) {
            Some(name) if name.as_str().is_some_and(|name| name.split(' ').next() == Some(Self::ENGINE)) => Self::Engine,
            Some(_) => Self::PythonCore,
            // a good translation without a map is an old one; a run that failed without partial work left nothing to match
            None if file("result.json").is_some_and(|result| !matches!(result["status"].as_str(), Some("error" | "cancelled"))) => {
                Self::PythonCore
            }
            None => Self::Engine,
        }
    }
}

/// A paragraph before the translation.
#[derive(Clone, Debug)]
pub struct SourceParagraph {
    /// BabelDOC's name for it in this run.
    pub id: String,
    pub place: [f64; 4],
    pub text: String,
    /// What the layout model calls the area, such as `title` or `plain text`.
    pub layout_label: String,
}

/// The paragraphs of a page that BabelDOC may translate, in its order.
#[derive(Clone, Debug)]
pub struct SourcePage {
    /// From 0.
    pub number: u32,
    pub paragraphs: Vec<SourceParagraph>,
}

/// The place of a box in points from the bottom left corner. `None` on a page without an area.
fn place(found: &BoundingBox, crop: &BoundingBox) -> Option<[f64; 4]> {
    let (width, height) = (crop.x2 - crop.x, crop.y2 - crop.y);
    let part = |v: f64| round(v.clamp(0.0, 1.0), 5);
    (width > 0.0 && height > 0.0).then(|| {
        [
            part((found.x - crop.x) / width),
            part((crop.y2 - found.y2) / height),
            part((found.x2 - crop.x) / width),
            part((crop.y2 - found.y) / height),
        ]
    })
}

fn debug_id(origin: &ParagraphOrigin) -> Option<(&str, &str)> {
    match origin {
        ParagraphOrigin::DocumentText { debug_id, raw_layout_label, .. } if !debug_id.0.is_empty() => Some((&debug_id.0, raw_layout_label)),
        _ => None,
    }
}

/// The paragraphs of the document before its translation.
pub fn source_pages(document: &StylesAndFormulasIrDocument) -> Vec<SourcePage> {
    let pages = document.pages().iter().map(|page| {
        let paragraphs = page.paragraphs().iter().filter_map(|paragraph| {
            let (id, label) = debug_id(paragraph.origin())?;
            Some(SourceParagraph {
                id: id.to_owned(),
                place: place(paragraph.bounding_box().as_ref()?, page.cropbox())?,
                text: paragraph.unicode().clone()?,
                layout_label: label.to_owned(),
            })
        });
        SourcePage { number: page.page_number().0, paragraphs: paragraphs.collect() }
    });
    pages.collect()
}

/// The area of the characters that were put on the page for a paragraph.
pub fn written_area(paragraph: &TypesettingParagraph, styles: &StylePool) -> Option<BoundingBox> {
    let letters = paragraph.content().iter().filter_map(|part| {
        let TypesettingParagraphContent::RenderedCharacter { value: character } = part else { return None };
        let size = styles.get(*character.style()).font_size?;
        // from the baseline up by the font size: how high a glyph is depends on the font
        let BoundingBox { x, y, x2, .. } = *character.bounding_box();
        Some(BoundingBox { x, y: y - DESCENT * size, x2, y2: y + size })
    });
    letters.reduce(|all, one| BoundingBox { x: all.x.min(one.x), y: all.y.min(one.y), x2: all.x2.max(one.x2), y2: all.y2.max(one.y2) })
}

/// Where the characters of each paragraph were put, by BabelDOC's name for it. A paragraph that stayed as it was is not in it.
pub fn drawn_boxes(document: &TypesettingIrDocument) -> HashMap<String, [f64; 4]> {
    let mut found = HashMap::new();
    for page in document.pages() {
        for paragraph in page.paragraphs() {
            let Some((id, _)) = debug_id(paragraph.origin()) else { continue };
            // only a paragraph that stayed still has its formulas: without them the box would be too small
            if paragraph.content().iter().any(|part| matches!(part, TypesettingParagraphContent::Formula { .. })) {
                continue;
            }
            let area = written_area(paragraph, page.styles());
            if let Some(place) = area.and_then(|area| place(&area, page.cropbox())) {
                found.insert(id.to_owned(), place);
            }
        }
    }
    found
}

/// What BabelDOC asked for a paragraph, and the answer it used.
#[derive(Clone, Debug, Default)]
pub struct Translation {
    /// The place of its page, or of its pair of paragraphs across a page or column break, in BabelDOC's list.
    pub group: usize,
    pub source: String,
    /// With placeholders, as [`Self::source`] has them; it is the source text where no model answered.
    pub output: String,
    /// The text on the page.
    pub page_text: String,
    /// The characters of each formula, by the number of its placeholder.
    pub formulas: HashMap<String, String>,
}

/// Every paragraph that was asked for and answered.
pub fn translations(tracking: &DocumentTracking) -> Vec<Translation> {
    let groups = [&tracking.page, &tracking.cross_page, &tracking.cross_column];
    let all = groups.into_iter().flat_map(|groups| groups.iter().enumerate());
    let items = all.flat_map(|(group, page)| page.paragraph.iter().map(move |item| (group, item)));
    let read = items.filter_map(|(group, item)| {
        let formulas = item.placeholders.iter().filter_map(|placeholder| match placeholder {
            PlaceholderRecord::Formula { id, chars, .. } => Some((id.to_string(), chars.clone().unwrap_or_default())),
            PlaceholderRecord::RichText { .. } => None,
        });
        Some(Translation {
            group,
            source: item.input.clone()?,
            output: item.output.clone()?,
            page_text: item.pdf_unicode.clone()?,
            formulas: formulas.collect(),
        })
    });
    read.collect()
}

/// The translation as one reads it: without style tags, and with the characters of the formulas.
fn readable(translation: &Translation) -> String {
    let text = STYLE_TAG.replace_all(&translation.output, "");
    let text = FORMULA.replace_all(&text, |found: &Captures<'_>| translation.formulas.get(&found[1]).cloned().unwrap_or_default());
    strip(&BLANKS.replace_all(&text, " ")).to_owned()
}

/// The characters of a text in a fixed order.
fn characters(text: &str) -> String {
    let mut found: Vec<char> = text.chars().filter(|c| !crate::text::is_space(*c)).collect();
    found.sort_unstable();
    found.into_iter().collect()
}

/// For each page its translated paragraphs in BabelDOC's order, each with its translation. Paragraphs that were not translated (a label
/// inside a figure, a number) are left out.
fn join<'a>(pages: &'a [SourcePage], all: &'a [Translation]) -> Vec<Vec<(&'a SourceParagraph, &'a Translation)>> {
    let mut by_text: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (i, translation) in all.iter().enumerate() {
        by_text.entry(&translation.page_text).or_default().push_back(i);
    }
    let mut chosen: HashMap<(usize, usize), usize> = HashMap::new();
    for (page_index, page) in pages.iter().enumerate() {
        for (n, paragraph) in page.paragraphs.iter().enumerate() {
            let Some(candidates) = by_text.get_mut(&paragraph.text[..]) else { continue };
            // the same page first, then in order
            let at = candidates.iter().position(|i| all[*i].group == page_index).unwrap_or(0);
            if let Some(i) = candidates.remove(at) {
                chosen.insert((page_index, n), i);
            }
        }
    }
    // BabelDOC changes the order of the characters in some paragraphs with superscripts just before it translates them
    let left = by_text.into_values().flatten();
    let mut by_characters: HashMap<(usize, String), usize> = left.map(|i| ((all[i].group, characters(&all[i].page_text)), i)).collect();
    for (page_index, page) in pages.iter().enumerate() {
        for (n, paragraph) in page.paragraphs.iter().enumerate().filter(|(n, _)| !chosen.contains_key(&(page_index, *n))).collect::<Vec<_>>() {
            if let Some(i) = by_characters.remove(&(page_index, characters(&paragraph.text))) {
                chosen.insert((page_index, n), i);
            }
        }
    }
    let of_page = |(page_index, page): (usize, &'a SourcePage)| {
        let found = page.paragraphs.iter().enumerate().filter_map(|(n, paragraph)| Some((paragraph, &all[*chosen.get(&(page_index, n))?])));
        found.collect()
    };
    pages.iter().enumerate().map(of_page).collect()
}

/// The page, the place on it and a part of the text's hash: the same text can be on one page twice.
fn paragraph_id(page: u32, index: usize, text: &str) -> String {
    format!("p{page}-{index:02}-{}", &sha1_hex(text)[..6])
}

/// The paragraphs of the map. `drawn` are the places of [`drawn_boxes`]; without one, the translation lies where its source was.
pub fn records(pages: &[SourcePage], translations: &[Translation], drawn: &HashMap<String, [f64; 4]>) -> Vec<Value> {
    let mut records = Vec::new();
    for (page, found) in pages.iter().zip(join(pages, translations)) {
        let number = page.number + 1;
        for (index, (paragraph, translation)) in found.into_iter().enumerate() {
            let text = strip_cjk_spaces(&one_line(&translation.page_text)); // Japanese: spaces at line breaks are not part of the text
            records.push(json!({
                "id": paragraph_id(number, index + 1, &text),
                "page": number,
                "kind": "body",
                "layout_label": paragraph.layout_label,
                "src_box": paragraph.place,
                "dst_boxes": [drawn.get(&paragraph.id).unwrap_or(&paragraph.place)],
                "src_text": text,
                "dst_text": readable(translation),
                "source_key": source_key(&translation.source),
                // as the model got it, with placeholders, for edits by hand and the checks of the guard
                "src_raw": strip(&translation.source),
                "dst_raw": strip(&translation.output),
            }));
        }
    }
    records
}

/// A text that was translated and drawn outside of BabelDOC: a title of a contents page, a label in an image.
#[derive(Clone, Debug)]
pub struct DrawnText {
    /// From 0.
    pub page: usize,
    /// The place of the source and of its translation, which is drawn over it.
    pub place: [f64; 4],
    pub source: String,
    pub translation: String,
    /// What the model got and answered, without what was put around it.
    pub raw_source: String,
    pub raw_translation: String,
}

/// The paragraphs of the map for `texts`, `kind` being `toc` or `image`. On each page they are counted on from those of `others`, so that no
/// two have the same id.
pub fn drawn_records(kind: &str, mut texts: Vec<DrawnText>, others: &[Value]) -> Vec<Value> {
    let mut counts: HashMap<u64, usize> = HashMap::new();
    for record in others {
        let (page, number) = (record["page"].as_u64().unwrap_or(0), number_on_page(record));
        let count = counts.entry(page).or_default();
        *count = number.max(*count);
    }
    texts.sort_by(|a, b| a.page.cmp(&b.page).then(a.place[1].total_cmp(&b.place[1])).then(a.place[0].total_cmp(&b.place[0])));
    let record = |text: DrawnText| {
        let (page, source) = (text.page as u32 + 1, one_line(&text.source));
        let count = counts.entry(page.into()).or_default();
        *count += 1;
        json!({
            "id": paragraph_id(page, *count, &source),
            "page": page,
            "kind": kind,
            "layout_label": null,
            "src_box": text.place,
            "dst_boxes": [text.place],
            "src_text": source,
            "dst_text": one_line(&text.translation.replace("<b>", "").replace("</b>", "")),
            "source_key": source_key(&text.raw_source),
            "src_raw": strip(&text.raw_source),
            "dst_raw": strip(&text.raw_translation),
        })
    };
    texts.into_iter().map(record).collect()
}

/// Where the source of a record lies.
pub fn place_in(record: &Value) -> Option<[f64; 4]> {
    let side = |n: usize| record["src_box"][n].as_f64();
    Some([side(0)?, side(1)?, side(2)?, side(3)?])
}

/// The place of a paragraph in the order of its page, which its id tells.
fn number_on_page(record: &Value) -> usize {
    record["id"].as_str().and_then(|id| id.split('-').nth(1)?.parse().ok()).unwrap_or(0)
}

/// The order of the map: by page, and as the paragraphs follow each other there.
pub fn sort(records: &mut [Value]) {
    records.sort_by_key(|record| (record["page"].as_u64(), number_on_page(record)));
}

/// The title of the document and its translation: the first titles on page 1 that follow each other, because a title over two lines often
/// becomes two paragraphs. The largest text of the page is no guide: it is usually the arXiv stamp in the margin.
pub fn title(records: &[Value]) -> Option<(String, String)> {
    let first_page = records.iter().filter(|record| record["page"] == 1 && record["kind"] == "body");
    let titles = first_page.skip_while(|record| record["layout_label"] != "title").take_while(|record| record["layout_label"] == "title");
    let titles: Vec<&Value> = titles.collect();
    let text = |name: &'static str| titles.iter().map(move |record| record[name].as_str().unwrap_or_default());
    let source = join_cjk(text("src_text")); // a Japanese title over two lines has no space in between
    (!source.is_empty()).then(|| (source, one_line(&text("dst_text").collect::<Vec<_>>().join(" "))))
}

/// Writes the map of `records`, which are in order already.
pub fn write(out_dir: &Path, source_pdf: &str, records: &[Value], started: DateTime<Local>, generator: Generator) -> io::Result<PathBuf> {
    let map = json!({
        "version": VERSION,
        "source_pdf": source_pdf,
        "run_started_at": started.format("%Y-%m-%dT%H:%M:%S%:z").to_string(),
        "generator": generator.text(),
        "paragraphs": records,
    });
    write_map(out_dir, &map)
}

pub fn write_map(out_dir: &Path, map: &Value) -> io::Result<PathBuf> {
    let path = out_dir.join(FILE_NAME);
    write_atomic(&path, &indented(map, 1))?;
    Ok(path)
}

#[cfg(test)]
pub fn place_of(found: [f64; 4], crop: [f64; 4]) -> Option<[f64; 4]> {
    let bounds = |[x, y, x2, y2]: [f64; 4]| BoundingBox { x, y, x2, y2 };
    place(&bounds(found), &bounds(crop))
}
