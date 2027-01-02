//! The mark that says in a PDF that a model translated it, so that nobody pays for translating the translation.

use std::path::Path;

use mupdf::MetadataName;
use mupdf::pdf::{PdfDocument, PdfWriteOptions};

use crate::file_errors::open_pdf;
use crate::files::patiently;

/// Ends the `Producer` of every translated PDF. BabelDOC's Python program writes the same.
pub const AI_MARK: &str = "Translation_generated_by_AI,please_carefully_discern";

pub fn is_marked(document: &PdfDocument) -> bool {
    document.metadata(MetadataName::Producer).is_ok_and(|producer| producer.contains(AI_MARK))
}

/// Puts the mark into a document. The program that made the document before is named in `Creator`, after what stands there.
pub fn mark(document: &PdfDocument) -> Result<(), mupdf::Error> {
    if is_marked(document) {
        return Ok(());
    }
    let text = |name| document.metadata(name).unwrap_or_default();
    let made_by = [text(MetadataName::Creator), text(MetadataName::Producer)].into_iter().filter(|name| !name.is_empty()).collect::<Vec<_>>();
    let mut trailer = document.trailer()?;
    if !trailer.get_dict("Info")?.is_some_and(|info| info.is_dict().unwrap_or(false)) {
        trailer.dict_put("Info", document.new_dict()?)?;
    }
    let Some(mut info) = trailer.get_dict("Info")? else { return Ok(()) };
    if !made_by.is_empty() {
        info.dict_put("Creator", document.new_string(&made_by.join(", "))?)?;
    }
    info.dict_put("Producer", document.new_string(&format!("Twinlex_{AI_MARK}"))?)
}

/// Puts the mark into a file that is finished but for it: everything else stays as it is stored.
pub fn mark_file(pdf: &Path) -> anyhow::Result<()> {
    let document = open_pdf(pdf)?;
    if is_marked(&document) {
        return Ok(());
    }
    mark(&document)?;
    let marked = pdf.with_extension("marked");
    let saved = (|| {
        document.save_with_options(marked.to_string_lossy().as_ref(), PdfWriteOptions::default())?;
        drop(document); // on Windows an open file cannot be replaced
        anyhow::Ok(patiently(|| std::fs::rename(&marked, pdf))?)
    })();
    if saved.is_err() {
        let _ = std::fs::remove_file(&marked); // the error says more
    }
    saved
}

#[cfg(test)]
mod tests {
    use mupdf::Size;

    use super::*;
    use crate::pdf_store;

    #[test]
    fn the_programs_of_before_are_still_named() {
        let folder = tempfile::tempdir().unwrap();
        for (before, creator) in [(vec![], ""), (vec![("Producer", "pdfTeX")], "pdfTeX"), (vec![("Creator", "TeX"), ("Producer", "pdfTeX")], "TeX, pdfTeX")] {
            let mut document = pdf_store::new();
            document.new_page(Size::new(200.0, 200.0)).unwrap();
            if !before.is_empty() {
                let mut info = document.new_dict().unwrap();
                before.iter().for_each(|(key, value)| info.dict_put(*key, document.new_string(value).unwrap()).unwrap());
                document.trailer().unwrap().dict_put("Info", info).unwrap();
            }
            let path = folder.path().join(format!("{}.pdf", before.len()));
            document.save(path.to_str().unwrap()).unwrap();
            for _ in 0..2 {
                mark_file(&path).unwrap(); // the second time nothing changes
                let marked = open_pdf(&path).unwrap();
                assert!(is_marked(&marked) && marked.page_count().unwrap() == 1);
                assert_eq!(marked.metadata(MetadataName::Creator).unwrap_or_default(), creator);
            }
        }
    }
}
