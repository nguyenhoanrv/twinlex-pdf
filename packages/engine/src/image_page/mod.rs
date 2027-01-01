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

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::Regex;

fn without_tags(text: &str) -> Cow<'_, str> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").expect("a valid pattern"));
    TAG.replace_all(text, "")
}
