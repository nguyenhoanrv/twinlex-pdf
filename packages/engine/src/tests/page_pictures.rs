//! Pictures of pages that are far larger than what their text needs.

use mupdf::pdf::PdfDocument;
use mupdf::{Colorspace, Image, Pixmap, Rect, Size};

use super::support::reopened;
use crate::drawing::{Canvas, Faces};
use crate::picture::page::{page_picture, part_at, pixels_of};

/// The left half is dark and the right half light.
fn wide(space: &Colorspace, width: i32, height: i32) -> Image {
    let mut pixmap = Pixmap::new_with_w_h(space, width, height, false).unwrap();
    let (row, n) = (pixmap.stride() as usize, usize::from(pixmap.n()));
    for (at, value) in pixmap.samples_mut().iter_mut().enumerate() {
        *value = if at % row / n < width as usize / 2 { 20 } else { 230 };
    }
    Image::from_pixmap(&pixmap).unwrap()
}

#[test]
fn a_huge_picture_is_read_smaller() {
    for space in [Colorspace::device_rgb(), Colorspace::device_gray()] {
        let picture = pixels_of(&wide(&space, 24_000, 400)).unwrap();
        assert_eq!((picture.width, picture.height), (6000, 100));
        assert!(picture.at(1000, 50)[0].abs_diff(20) < 3 && picture.at(5000, 50)[0].abs_diff(230) < 3);
        let usual = pixels_of(&wide(&space, 6000, 40)).unwrap();
        assert_eq!((usual.width, usual.height), (6000, 40), "its own pixels");
    }
}

/// A poster: 300 pixels an inch would be 41 thousand pixels a side.
#[test]
fn places_on_a_huge_page_stay_right() {
    let (mut document, size) = (PdfDocument::new(), Size::new(10_000.0, 2_000.0));
    document.new_page(size).unwrap();
    let mut page = document.load_pdf_page(0).unwrap();
    let faces = Faces::load().unwrap();
    let mut canvas = Canvas::new(&mut document, &mut page, &faces).unwrap();
    canvas.image(&wide(&Colorspace::device_rgb(), 24_000, 400), &Rect::new(0.0, 0.0, size.width, size.height)).unwrap();
    canvas.commit().unwrap();
    let document = reopened(&document);
    let area = Rect::new(4_000.0, 100.0, 9_000.0, 1_100.0);
    for picture in [page_picture(&document, 0).unwrap(), part_at(&document.load_page(0).unwrap(), &area, 300.0).unwrap()] {
        let image = &picture.image;
        assert!(image.width.max(image.height) <= 6000, "{} x {}", image.width, image.height);
        let edge = (0..image.width).find(|x| image.at(*x, image.height / 2)[0] > 128).unwrap();
        let [x, ..] = picture.to_points([edge as f64, 0.0, 0.0, 0.0]);
        assert!((x - 5_000.0).abs() < 5.0, "the edge in the middle of the page is at {x}");
    }
}
