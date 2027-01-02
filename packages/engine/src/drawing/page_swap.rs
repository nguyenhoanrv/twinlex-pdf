//! Changing what a page shows without changing the page object.
//!
//! When a page is deleted and another one is put in its place, outline entries and links on other pages that lead to it are lost. So a new
//! page is made elsewhere, and only its contents move into the page that is there.

use mupdf::Rect;
use mupdf::pdf::{InsertPdfOptions, InsertPosition, PageRange, PageSelection, PdfDestination, PdfDocument, PdfLink, PdfPage};

use crate::pdf_store;

/// What makes up the look of a page.
const KEYS: [&str; 5] = ["Contents", "Resources", "MediaBox", "CropBox", "Rotate"];

pub(super) fn append(document: &mut PdfDocument, from: &PdfDocument, page: usize) -> Result<(), mupdf::Error> {
    let source_pages = PageSelection::Range(PageRange::new(page, page + 1));
    document.insert_pdf(from, InsertPdfOptions { source_pages, target: InsertPosition::Append, ..InsertPdfOptions::default() })?;
    Ok(())
}

/// A document of its own with the given pages, without their links and annotations.
pub fn copy_pages(document: &PdfDocument, pages: impl IntoIterator<Item = usize>) -> Result<PdfDocument, mupdf::Error> {
    let mut copy = pdf_store::new();
    for page in pages {
        append(&mut copy, document, page)?;
    }
    Ok(copy)
}

/// Gives page `page` of `document` the look of page `donor_page` of `donor`. Outline entries and links that lead to the page stay, and so do
/// its own links and annotations.
pub fn swap_in(document: &mut PdfDocument, page: usize, donor: &PdfDocument, donor_page: usize) -> Result<(), mupdf::Error> {
    append(document, donor, donor_page)?;
    let last = document.page_count()? - 1;
    take_over(document, last, page)
}

/// As [`swap_in`], for the same `pages` of both documents. What they share, such as fonts, is copied once.
pub fn swap_pages(document: &mut PdfDocument, donor: &PdfDocument, pages: &[usize]) -> Result<(), mupdf::Error> {
    let first = document.page_count()?;
    let source_pages = PageSelection::Pages(pages.to_vec());
    document.insert_pdf(donor, InsertPdfOptions { source_pages, target: InsertPosition::Append, ..InsertPdfOptions::default() })?;
    pages.iter().enumerate().rev().try_for_each(|(n, page)| take_over(document, first + n as i32, *page))
}

/// Moves what page `from` shows to page `to`, and deletes `from`, the last page.
fn take_over(document: &mut PdfDocument, from: i32, to: usize) -> Result<(), mupdf::Error> {
    let (new, mut old) = (document.find_page(from)?, document.find_page(to as i32)?);
    for key in KEYS {
        match new.get_dict_inheritable(key)?.filter(|value| !value.is_null().unwrap_or(true)) {
            Some(value) => old.dict_put(key, value)?,
            None => old.dict_delete(key)?,
        }
    }
    document.delete_page(from)
}

/// The links of a page. One that leads to a name is given the page of that name where there is one, so it also works in another document
/// with the same pages.
pub fn links(page: &PdfPage) -> Result<Vec<PdfLink>, mupdf::Error> {
    let mut links = page.links_from_annotations_lossy()?;
    let is_named = |link: &PdfLink| matches!(link.action.destination(), Some(PdfDestination::Named(_)));
    if links.iter().any(is_named) {
        let resolved: Vec<PdfLink> = page.resolved_links()?.flatten().collect();
        let near = |a: &Rect, b: &Rect| {
            [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].iter().all(|difference| difference.abs() < 0.1)
        };
        for link in links.iter_mut().filter(|link| is_named(link)) {
            if let Some(found) = resolved.iter().find(|other| near(&other.bounds, &link.bounds)) {
                link.action = found.action.clone();
            }
        }
    }
    Ok(links)
}

/// Takes the links out whose area `is_gone` picks. Other annotations stay.
pub fn remove_links(document: &PdfDocument, page: &mut PdfPage, is_gone: impl Fn(&Rect) -> bool) -> Result<(), mupdf::Error> {
    let Some(annotations) = page.object().get_dict("Annots")? else { return Ok(()) };
    let ctm = page.ctm()?;
    let mut kept = document.new_array()?;
    for index in 0..annotations.len()? as i32 {
        let Some(annotation) = annotations.get_array(index)? else { continue };
        let is_link = annotation.get_dict("Subtype")?.and_then(|kind| kind.as_name().ok()).is_some_and(|kind| kind == b"Link");
        let corner = |index| annotation.get_dict("Rect").ok()??.get_array(index).ok()??.as_float().ok();
        let bounds = (|| Some(Rect::new(corner(0)?, corner(1)?, corner(2)?, corner(3)?).transform(&ctm)))();
        if !(is_link && bounds.is_some_and(|bounds| is_gone(&bounds))) {
            kept.array_push(annotation)?;
        }
    }
    page.object().dict_put("Annots", kept)
}

/// Adds `links` one by one, and returns how many could not be added: an odd one must not stop a page.
pub fn add_links(document: &mut PdfDocument, page: &mut PdfPage, links: &[PdfLink]) -> usize {
    links.iter().filter(|link| page.add_links(document, std::slice::from_ref(*link)).is_err()).count()
}
