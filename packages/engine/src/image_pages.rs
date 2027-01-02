//! Pages that are only a picture, such as scans and slides saved as images.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use mupdf::{ColorParams, Colorspace, Device, Error, Image, Matrix, NativeDevice, Rect};

use crate::file_errors::open_pdf;
use crate::page_text::{MIN_CHARS, count_chars};

/// Of the page's area.
const MIN_COVERAGE: f64 = 0.6;
/// The area is measured on a grid of so many cells a side.
const CELLS: usize = 100;
/// Of the document's pages.
const SCAN_SHARE: f64 = 0.8;

/// Whether the document is a scan: most of its pages have almost no text. `counts` are the characters of each page.
pub fn is_scan(counts: &[usize]) -> bool {
    let empty = counts.iter().filter(|count| **count < MIN_CHARS).count();
    empty > 0 && empty as f64 >= SCAN_SHARE * counts.len() as f64
}

struct Pictures(Arc<Mutex<Vec<Rect>>>);

impl Pictures {
    fn add(&self, place: &Matrix) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).push(Rect::new(0.0, 0.0, 1.0, 1.0).transform(place));
    }
}

impl NativeDevice for Pictures {
    fn fill_image(&mut self, _: &Image, place: Matrix, _: f32, _: ColorParams) {
        self.add(&place);
    }
    fn fill_image_mask(&mut self, _: &Image, place: Matrix, _: &Colorspace, _: &[f32], _: f32, _: ColorParams) {
        self.add(&place);
    }
}

/// The share of `page` that lies under pictures.
fn coverage(page: &Rect, pictures: &[Rect]) -> f64 {
    let mut grid = vec![false; CELLS * CELLS];
    let cells = |from: f32, to: f32, start: f32, size: f32| {
        let at = |v: f32| f64::from(v - start) / f64::from(size) * CELLS as f64;
        at(from) as usize..(at(to).ceil() as usize).min(CELLS)
    };
    for picture in pictures.iter().map(|picture| picture.intersect(page)).filter(|seen| !seen.is_empty()) {
        for y in cells(picture.y0, picture.y1, page.y0, page.height()) {
            for x in cells(picture.x0, picture.x1, page.x0, page.width()) {
                grid[y * CELLS + x] = true;
            }
        }
    }
    grid.iter().filter(|cell| **cell).count() as f64 / grid.len() as f64
}

/// A page with almost no text and pictures over most of its area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImagePage {
    /// From 0.
    pub index: usize,
    /// It is stored on its side. Such a page cannot be drawn over, only read like a scan.
    pub is_turned: bool,
}

/// Finds the pages that are pictures. `counts` are the characters of each page.
pub fn find(pdf: &Path, counts: &[usize]) -> Result<Vec<ImagePage>, Error> {
    let document = open_pdf(pdf)?;
    let mut found = Vec::new();
    for (index, _) in counts.iter().enumerate().filter(|(_, count)| **count < MIN_CHARS) {
        let page = document.load_pdf_page(index as i32)?;
        let pictures = Arc::<Mutex<Vec<Rect>>>::default();
        page.run(&Device::from_native(Pictures(pictures.clone()))?, &Matrix::IDENTITY)?;
        if coverage(&page.bounds()?, &pictures.lock().unwrap_or_else(PoisonError::into_inner)) >= MIN_COVERAGE {
            found.push(ImagePage { index, is_turned: page.rotation()? != 0 });
        }
    }
    Ok(found)
}

/// Which of `pages`, which have almost no text, to read for the language of the document. An empty page has nothing to read; in a document
/// without any text the letters may be drawn as shapes, so there all of them count.
pub fn to_read_for_language(pdf: &Path, text: &[String], pages: &[usize], others_have_text: bool) -> Result<Vec<usize>, Error> {
    let mut pages = pages.to_vec();
    if others_have_text {
        let pictures = find(pdf, &count_chars(text))?;
        pages.retain(|page| pictures.iter().any(|picture| picture.index == *page));
    }
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_pictures_count_once() {
        let page = Rect::new(0.0, 0.0, 200.0, 100.0);
        assert_eq!(coverage(&page, &[]), 0.0);
        assert_eq!(coverage(&page, &[Rect::new(-50.0, 0.0, 100.0, 100.0), Rect::new(50.0, 0.0, 100.0, 50.0)]), 0.5);
        assert_eq!(coverage(&page, &[Rect::new(300.0, 0.0, 400.0, 100.0)]), 0.0, "a picture beside the page");
    }

    #[test]
    fn a_scan_has_text_on_few_pages() {
        assert!(is_scan(&[0, 0, 0, 0, 900]) && is_scan(&[49]));
        assert!(!is_scan(&[0, 0, 0, 900]) && !is_scan(&[50]) && !is_scan(&[]));
    }

    #[test]
    fn pictures_over_a_page_are_found() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/golden/fixtures");
        for (name, counts, expected) in [("scan.pdf", [0], vec![ImagePage { index: 0, is_turned: false }]), ("text.pdf", [0], vec![])] {
            assert_eq!(find(&fixtures.join(name), &counts).unwrap(), expected, "{name}");
        }
        assert!(find(&fixtures.join("scan.pdf"), &[MIN_CHARS]).unwrap().is_empty(), "a page with text");
    }
}
