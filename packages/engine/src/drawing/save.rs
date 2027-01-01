//! Saving a PDF that was drawn on.

use std::path::Path;

use babeldoc_engine::mupdf::subset_fonts;
use mupdf::pdf::{PdfDocument, PdfWriteOptions};

use crate::file_errors::open_pdf;
use crate::files::patiently;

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
        #[cfg(all(test, unix))]
        assert!(!is_open_here(path), "something still holds the document: Windows would not let it be replaced");
        subset_fonts(&whole, &small)?;
        let mut compressed = PdfWriteOptions::default();
        compressed.set_garbage_level(4).set_compress(true).set_compress_fonts(true);
        open_pdf(&small)?.save_with_options(last.to_string_lossy().as_ref(), compressed)?;
        anyhow::Ok(patiently(|| std::fs::rename(&last, path))?)
    })();
    for file in [whole, small, last] {
        let _ = std::fs::remove_file(file); // gone already where all went well
    }
    saved
}

/// Whether this process has the file open.
#[cfg(all(test, unix))]
fn is_open_here(file: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(wanted) = std::fs::metadata(file) else { return false };
    let open = std::fs::read_dir("/dev/fd").unwrap().flatten().filter_map(|fd| fd.file_name().to_str()?.parse::<i32>().ok());
    let found = |fd: i32| {
        // SAFETY: `fstat` only fills in `found`, which all zeros are a valid value of.
        let mut found: libc::stat = unsafe { std::mem::zeroed() };
        let is_there = unsafe { libc::fstat(fd, &mut found) } == 0;
        is_there && found.st_ino as u64 == wanted.ino() && found.st_dev as u64 == wanted.dev()
    };
    open.into_iter().any(found)
}
