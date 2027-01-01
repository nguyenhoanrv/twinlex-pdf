//! Translating some pages of a long PDF without working through the others: BabelDOC gets a light copy, and its pages are put into the book.

use std::collections::BTreeSet;
use std::path::Path;

use mupdf::Buffer;
use mupdf::pdf::PdfWriteOptions;

use crate::ai_mark::mark;
use crate::drawing::page_swap::{add_links, links, swap_pages};
use crate::drawing::save::save_over;
use crate::file_errors::open_pdf;

/// Parts of the document that lead to every page. BabelDOC does not need them, and the book's own file keeps them.
const WHOLE_DOCUMENT: [&str; 8] = ["StructTreeRoot", "Outlines", "Names", "Dests", "OpenAction", "PageLabels", "AcroForm", "Metadata"];
const PAGE_EXTRAS: [&str; 6] = ["Annots", "Thumb", "B", "StructParents", "Metadata", "PieceInfo"];

/// Writes `source` to `out` with every page outside of `pages` emptied. BabelDOC reads, draws and saves every page of its input, also those
/// it does not translate, so the time for one page would grow with the book. The sizes of the pages and their numbers stay.
pub fn light_copy(source: &Path, pages: &BTreeSet<usize>, out: &Path) -> anyhow::Result<()> {
    let mut document = open_pdf(source)?;
    let empty = document.add_stream(&Buffer::from_bytes(b"")?, None, false)?;
    for index in (0..document.page_count()? as usize).filter(|index| !pages.contains(index)) {
        let mut page = document.find_page(index as i32)?;
        page.dict_put("Contents", empty.try_clone()?)?;
        page.dict_put("Resources", document.new_dict()?)?;
        PAGE_EXTRAS.iter().try_for_each(|key| page.dict_delete(*key))?;
    }
    let mut catalog = document.catalog()?;
    WHOLE_DOCUMENT.iter().try_for_each(|key| catalog.dict_delete(*key))?;
    let mut options = PdfWriteOptions::default();
    options.set_garbage_level(1);
    Ok(document.save_with_options(out.to_string_lossy().as_ref(), options)?)
}

/// Puts `pages` of the PDF `new` in place of the same pages of the book `base`, and writes the whole to `new`. Only what the pages show is
/// replaced: the outline and the links that lead to them stay. The old links of a replaced page go, as they belong to its old text.
pub fn splice_pages(base: &Path, new: &Path, pages: &BTreeSet<usize>, total: usize) -> anyhow::Result<()> {
    let (mut book, fresh) = (open_pdf(base)?, open_pdf(new)?);
    let (in_book, in_new) = (book.page_count()? as usize, fresh.page_count()? as usize);
    anyhow::ensure!(
        in_book == total && in_new == total && pages.iter().all(|page| *page < total),
        "số trang không khớp: cuốn sách {in_book}, bản mới {in_new}, bản gốc {total}"
    );
    let pages: Vec<usize> = pages.iter().copied().collect();
    swap_pages(&mut book, &fresh, &pages)?;
    for &index in &pages {
        let links = links(&fresh.load_pdf_page(index as i32)?)?;
        let mut page = book.load_pdf_page(index as i32)?;
        page.object().dict_delete("Annots")?;
        add_links(&mut book, &mut page, &links);
    }
    drop(fresh); // on Windows an open file cannot be replaced
    mark(&book)?; // a book of an older program may have none
    save_over(book, new)
}
