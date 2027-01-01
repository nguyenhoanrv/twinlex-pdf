//! The text layer of pages, for everything that reads a document without BabelDOC: counting characters, the language, the glossary.

use std::path::Path;

use mupdf::TextPageFlags;

use crate::file_errors::open_pdf;

/// A page with fewer characters is a picture.
pub const MIN_CHARS: usize = 50;

/// The text of each page, line by line.
pub fn read(pdf: &Path) -> Result<Vec<String>, mupdf::Error> {
    let document = open_pdf(pdf)?;
    (0..document.page_count()?)
        .map(|number| {
            let text = document.load_page(number)?.to_text_page(TextPageFlags::empty())?.to_text()?;
            Ok(text.lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n"))
        })
        .collect()
}

/// How many characters each page has.
pub fn count_chars(pages: &[String]) -> Vec<usize> {
    pages.iter().map(|page| page.trim().chars().count()).collect()
}
