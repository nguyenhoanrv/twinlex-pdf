//! Saving a PDF that was drawn on.

use std::path::Path;

use babeldoc_engine::mupdf::subset_fonts;
use mupdf::pdf::{PdfDocument, PdfWriteOptions};

use crate::file_errors::open_pdf;

/// Saves `document` in place of the file `path`, which it may have been read from. Of the fonts only the glyphs that are used stay, and
/// equal parts are kept once: copied pages bring their fonts along, each its own.
pub fn save_over(document: PdfDocument, path: &Path) -> anyhow::Result<()> {
    let name = |ending: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(ending);
        std::path::PathBuf::from(name)
    };
    let (whole, small, last) = (name(".whole"), name(".small"), name(".last"));
    let saved = (|| {
        let mut plain = PdfWriteOptions::default();
        plain.set_garbage_level(1);
        document.save_with_options(whole.to_string_lossy().as_ref(), plain)?;
        drop(document); // on Windows an open file cannot be replaced
        subset_fonts(&whole, &small)?;
        let mut compressed = PdfWriteOptions::default();
        compressed.set_garbage_level(4).set_compress(true).set_compress_fonts(true);
        open_pdf(&small)?.save_with_options(last.to_string_lossy().as_ref(), compressed)?;
        anyhow::Ok(std::fs::rename(&last, path)?)
    })();
    for file in [whole, small, last] {
        let _ = std::fs::remove_file(file); // gone already where all went well
    }
    saved
}
