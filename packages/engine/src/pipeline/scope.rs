//! Which documents are translated by this engine unless the user chooses one. The Python core does the rest.

use std::collections::BTreeSet;
use std::path::Path;

use mupdf::Rect;
use serde_json::Value;

use super::{Options, Work};
use crate::drawing::{PageText, overlap};
use crate::file_errors::{check_input, open_pdf};
use crate::out_dir::{self, read_map, read_result};
use crate::page_text::{self, count_chars};
use crate::source_lang::{Detection, ENGLISH, JAPANESE, detect_pages};
use crate::{image_pages, pages};

/// A picture whose shorter side is below this is a logo or an icon. Points.
const MIN_SIDE: f32 = 80.0;
/// A picture with more characters of the page's own text over it is no picture of text.
const MAX_TEXT: usize = 20;

/// The pages a run works on, with the text of every page. `None` for a PDF or pages that nobody can translate.
fn text_and_pages(options: &Options) -> Option<(Vec<String>, BTreeSet<usize>)> {
    let source = options.source();
    check_input(&source).ok()?;
    let text = page_text::read(&source).ok()?;
    let old = read_result(&options.out_dir());
    let spec = if options.work == Work::Rebuild { old.get("pages").and_then(Value::as_str) } else { options.pages.as_deref() };
    let pages = pages::covered(spec, text.len()).ok()?;
    Some((text, pages))
}

/// English PDFs with a text layer. Scans, pages that are only a picture and Japanese are for the Python core, and so is a translation with
/// text drawn on pictures, which a new layout of its pages would lose. A PDF that nobody can translate is for this engine, which says so.
pub fn is_covered(options: &Options) -> bool {
    let Some((text, pages)) = text_and_pages(options) else { return true };
    let counts = count_chars(&text);
    let has_pictures = || image_pages::find(&options.source(), &counts).map_or(true, |found| found.iter().any(|page| pages.contains(&page.index)));
    let is_english = match (options.work, options.source_lang) {
        (Work::Append { .. } | Work::Rebuild, _) => out_dir::source_lang(&options.out_dir()) == ENGLISH,
        (Work::Translate, Some(lang)) => lang == ENGLISH,
        (Work::Translate, None) => detect_pages(&text, Some(&pages)) != Detection::Language(JAPANESE),
    };
    is_english && !image_pages::is_scan(&counts) && !has_pictures() && (options.work == Work::Translate || !has_drawn_pictures(&options.out_dir()))
}

/// Whether the translation in `out_dir` has text that was drawn on pictures.
fn has_drawn_pictures(out_dir: &Path) -> bool {
    let map = read_map(out_dir).unwrap_or_default();
    map.get("paragraphs").and_then(Value::as_array).into_iter().flatten().any(|record| record["kind"] == "image")
}

/// Whether a page to translate has a picture that may have text in it, which the Python core translates.
pub fn has_figures(options: &Options) -> bool {
    let Some((_, pages)) = text_and_pages(options).filter(|_| options.figure_labels) else { return false };
    let is_found = || -> anyhow::Result<bool> {
        let document = open_pdf(&options.source())?;
        for page in pages {
            let page = document.load_pdf_page(page as i32)?;
            if page.rotation()? == 0 && is_figure_on(&PageText::read(&page)?, &page.bounds()?) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    is_found().unwrap_or(true)
}

fn is_figure_on(text: &PageText, page: &Rect) -> bool {
    let words = text.words();
    text.images.iter().map(|image| image.intersect(page)).any(|image| {
        let covered = words.iter().filter(|word| overlap(&word.bounds, &image)).map(|word| word.text.chars().count()).sum::<usize>();
        (image.x1 - image.x0).min(image.y1 - image.y0) >= MIN_SIDE && covered <= MAX_TEXT
    })
}
