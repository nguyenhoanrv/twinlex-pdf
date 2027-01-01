//! Taking text or lines out of a page, not covering them: covered text would still be found by a search, and read aloud.

use mupdf::Rect;
use mupdf::pdf::{PdfPage, PdfRedactImageMethod, PdfRedactLineArtMethod, PdfRedactOptions, PdfRedactTextMethod};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The characters that touch an area; drawings stay.
    Text,
    /// The drawings that lie in an area as a whole, with the width of their lines; text stays. Larger rules and backgrounds stay too.
    LineArt,
    /// Both.
    TextAndLineArt,
}

/// Takes `what` out of `areas`. Images always stay. The page has to be loaded again before it is read.
pub fn erase(page: &mut PdfPage, areas: impl IntoIterator<Item = Rect>, what: What) -> Result<(), mupdf::Error> {
    let mut is_empty = true;
    for area in areas {
        page.add_redact_annotation(area)?;
        is_empty = false;
    }
    if is_empty {
        return Ok(());
    }
    let options = PdfRedactOptions {
        black_boxes: false,
        image_method: PdfRedactImageMethod::None,
        line_art: if what == What::Text { PdfRedactLineArtMethod::None } else { PdfRedactLineArtMethod::RemoveIfCovered },
        text: if what == What::LineArt { PdfRedactTextMethod::None } else { PdfRedactTextMethod::Remove },
    };
    page.redact_with_options(options)?;
    Ok(())
}
