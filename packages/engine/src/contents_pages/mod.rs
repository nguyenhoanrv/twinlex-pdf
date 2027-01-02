//! Contents pages. BabelDOC makes one paragraph out of the lines of a block and lays it out again as prose, and the columns for section
//! numbers, titles and page numbers are gone. So contents pages are found in the source ([`entries`]), their titles are translated one by one
//! ([`translate`]), and the pages are drawn again with the columns of the source ([`redraw`]) and put into the translated PDF.

pub mod cells;
pub mod entries;
pub mod frame;
mod leaders;
pub mod redraw;
pub mod scan;
pub mod translate;

use std::collections::BTreeMap;

use mupdf::pdf::PdfDocument;

pub use entries::{ContentsPage, Part};
use entries::{NEIGHBOR_ENTRIES, parse_page};

use crate::drawing::PageText;

/// The middle value; of an even number of values, the mean of the two in the middle.
fn median(mut values: Vec<f32>) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    let half = values.len() / 2;
    match values.len() {
        0 => None,
        count if count % 2 == 1 => Some(values[half]),
        _ => Some((values[half - 1] + values[half]) / 2.0),
    }
}

/// The contents pages among `pages` (from 0). `is_scan`: the text of this page is the layer an OCR put there, and may be tilted.
pub fn find(document: &PdfDocument, pages: impl IntoIterator<Item = usize>, is_scan: impl Fn(usize) -> bool) -> Result<Vec<ContentsPage>, mupdf::Error> {
    let parse = |index: usize, least| {
        let page = document.load_pdf_page(index as i32)?;
        parse_page(&PageText::read(&page)?, index, &page.bounds()?, least, is_scan(index), || page.drawings())
    };
    let pages: Vec<usize> = pages.into_iter().collect();
    let mut found: BTreeMap<usize, ContentsPage> = BTreeMap::new();
    for &index in &pages {
        if let Some(page) = parse(index, None)? {
            found.insert(index, page);
        }
    }
    // the page after a contents page, and the one before, need fewer entries
    let forward = pages.iter().map(|&index| (index, index.checked_sub(1)));
    let back = pages.iter().rev().map(|&index| (index, Some(index + 1)));
    for (index, neighbor) in forward.chain(back) {
        if !found.contains_key(&index) && neighbor.is_some_and(|neighbor| found.contains_key(&neighbor))
            && let Some(page) = parse(index, Some(NEIGHBOR_ENTRIES))?
        {
            found.insert(index, page);
        }
    }
    Ok(found.into_values().collect())
}
