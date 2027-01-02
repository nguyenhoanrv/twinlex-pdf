//! Pages that are only a picture, such as slides exported as images, and figures: their text is read, painted over and written again in
//! Vietnamese.

pub mod areas;
pub mod figures;
pub mod fit;
pub mod glyphs;
pub mod ink;
pub mod layout;
pub mod place;
pub mod read;
pub mod render;
pub mod slanted;
pub mod translate;

use layout::Block;

/// The marks put around bold words for the model, which keeps them.
const BOLD: [&str; 2] = ["<b>", "</b>"];

/// Whether [`BOLD`] in a translation of the block means bold words. It is text when the source itself shows it, as a page about HTML does;
/// all other tags are text everywhere.
fn has_marks(block: &Block) -> bool {
    !BOLD.iter().any(|mark| block.text.contains(mark))
}

/// A translation of the block as it is read.
fn without_marks(block: &Block, translation: &str) -> String {
    if has_marks(block) { BOLD.iter().fold(translation.to_owned(), |text, mark| text.replace(mark, "")) } else { translation.to_owned() }
}
