//! What the search needs to know of the translation of a book: which pages are translated, and their paragraphs.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value};

use crate::json::text;
use crate::out_dir::{read_map, read_result};
use crate::pages::covered;

/// Corners from the top left of the page without its rotation, 0 to 1, as in `paragraphs.json`.
pub type Box4 = [f64; 4];

pub struct Paragraph {
    pub id: String,
    pub page: u32,
    pub src_box: Box4,
    pub src_text: String,
    pub dst_text: String,
}

/// A missing file means that nothing is translated yet.
pub struct BookState {
    /// Changes with every append and rebuild.
    pub book_rev: i64,
    /// Page numbers, from 1.
    pub translated: BTreeSet<u32>,
    /// Those with a page and a box.
    pub paragraphs: Vec<Paragraph>,
}

pub fn read_box(value: &Value) -> Option<Box4> {
    let corners: Vec<f64> = value.as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
    corners.try_into().ok()
}

fn paragraph(value: &Value) -> Option<Paragraph> {
    let field = |name| value.get(name).filter(|field| !field.is_null()).map(text).unwrap_or_default();
    Some(Paragraph {
        id: field("id"),
        page: value.get("page")?.as_u64()?.try_into().ok()?,
        src_box: read_box(value.get("src_box")?)?,
        src_text: field("src_text"),
        dst_text: field("dst_text"),
    })
}

pub fn book_rev(result: &Map<String, Value>) -> i64 {
    result.get("book_rev").and_then(Value::as_i64).unwrap_or(0)
}

impl BookState {
    pub fn read(out_dir: &Path) -> Self {
        let result = read_result(out_dir);
        let total = result.get("total_pages").and_then(Value::as_u64).and_then(|total| usize::try_from(total).ok()).unwrap_or(0);
        let pages = covered(result.get("pages").and_then(Value::as_str), total).unwrap_or_default();
        let map = read_map(out_dir).unwrap_or_default();
        Self {
            book_rev: book_rev(&result),
            translated: pages.into_iter().filter_map(|index| u32::try_from(index + 1).ok()).collect(),
            paragraphs: map.get("paragraphs").and_then(Value::as_array).into_iter().flatten().filter_map(paragraph).collect(),
        }
    }
}
