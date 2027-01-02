//! Reading PDFs.

use std::sync::atomic::AtomicBool;

use super::pdf::{Files, Page};
use desktop_core::library_search::Query;

use crate::reader::document::{Document, MAX_PIXELS, TILE};
use crate::reader::geometry::Rotation;
use crate::reader::layout::PagePoint;
use crate::reader::page_cache::Tile;

fn open(pages: &[Page]) -> Document {
    Document::open(&Files::new().pdf("a.pdf", pages)).unwrap()
}

fn at(page: usize, x: f32, y: f32) -> PagePoint {
    PagePoint { page, x, y }
}

/// Lines 20 pt apart from 100 pt below the top of the page.
fn lines() -> Page {
    Page::new(&[(100, 700, "first line of words"), (100, 680, "second line of words"), (100, 660, "third line of words")])
}

#[test]
fn a_page_has_its_size_and_rotation() {
    let turned = Page { rotate: 90, ..lines() };
    let document = open(&[lines(), turned]);
    let [a, b] = document.pages() else { panic!() };
    assert_eq!((a.size.width, a.size.height, a.rotation), (600.0, 800.0, Rotation::None));
    assert_eq!((b.size.width, b.size.height, b.rotation), (800.0, 600.0, Rotation::Quarter));
}

#[test]
fn a_picture_has_ink_where_the_text_is() {
    let document = open(&[lines()]);
    let image = document.picture(0, 2.0, &AtomicBool::new(false)).unwrap().unwrap();
    let size = image.size(0);
    assert_eq!((size.width.0, size.height.0), (1200, 1600));
    let pixels = image.as_bytes(0).unwrap();
    let dark = |rows: std::ops::Range<usize>| rows.flat_map(|y| (0..1200).map(move |x| (y * 1200 + x) * 4)).any(|i| pixels[i] < 100);
    assert!(dark(180..205));
    assert!(!dark(0..150));
}

#[test]
fn a_picture_is_capped_and_a_cancelled_one_is_not_drawn() {
    let document = open(&[lines()]);
    let image = document.picture(0, 40.0, &AtomicBool::new(false)).unwrap().unwrap();
    let size = image.size(0);
    assert!((size.width.0 * size.height.0) as f32 <= MAX_PIXELS * 1.01);
    assert!(document.picture(0, 1.0, &AtomicBool::new(true)).unwrap().is_none());
    assert!(document.picture(7, 1.0, &AtomicBool::new(false)).is_err());
}

#[test]
fn text_between_two_points_reads_in_order() {
    let document = open(&[lines()]);
    let selection = document.select(at(0, 99.0, 96.0), at(0, 138.0, 116.0)).unwrap();
    assert_eq!(selection.text(), "first line of words\nsecond");
    assert_eq!(selection.parts.len(), 1);
    assert_eq!(selection.parts[0].boxes.len(), 2);
}

#[test]
fn text_across_pages() {
    let document = open(&[lines(), lines(), lines()]);
    // From below to above works the same.
    let selection = document.select(at(2, 130.0, 96.0), at(0, 99.0, 136.0)).unwrap();
    let pages: Vec<_> = selection.parts.iter().map(|part| part.page).collect();
    assert_eq!(pages, [0, 1, 2]);
    assert!(selection.text().starts_with("third line of words\nfirst line"), "{}", selection.text());
}

#[test]
fn no_text_gives_an_empty_selection() {
    let document = open(&[Page::new(&[])]);
    assert!(document.select(at(0, 10.0, 10.0), at(0, 300.0, 300.0)).unwrap().is_empty());
    assert!(document.word(at(0, 10.0, 10.0)).unwrap().is_empty());
}

#[test]
fn the_word_at_a_point() {
    let document = open(&[lines()]);
    let word = document.word(at(0, 110.0, 97.0)).unwrap();
    assert_eq!(word.text(), "first");
    assert_eq!(word.parts[0].boxes.len(), 1);
}

#[test]
fn only_lines_inside_the_boxes() {
    let document = open(&[lines()]);
    let selection = document.lines_in(0, &[[0.1, 0.11, 0.9, 0.16]]).unwrap();
    assert_eq!(selection.text(), "first line of words\nsecond line of words\n");
    assert_eq!(selection.parts[0].boxes.len(), 2);
}

#[test]
fn boxes_of_text_on_a_turned_page_are_where_it_is_shown() {
    let document = open(&[Page { rotate: 90, ..lines() }]);
    let turned = document.lines_in(0, &[[0.0, 0.0, 1.0, 1.0]]).unwrap();
    let b = turned.parts[0].boxes[0];
    // The top line of the page stands along its right edge, top to bottom.
    let shown = Rotation::Quarter.show([100.0 / 600.0, 90.0 / 800.0, 200.0 / 600.0, 103.0 / 800.0]);
    assert!((b[0] - shown[0]).abs() < 0.01 && (b[1] - shown[1]).abs() < 0.01, "{b:?} {shown:?}");
}

#[test]
fn an_open_translation_can_be_replaced_and_is_read_on() {
    let files = Files::new();
    let path = files.pdf("a.vi.mono.pdf", &[lines(), lines()]);
    for document in [Document::open(&path).unwrap(), Document::read_whole(&path).unwrap()] {
        let newer = files.pdf("newer.pdf", &[lines()]);
        std::fs::rename(&newer, &path).unwrap();
        assert_eq!(document.pages().len(), 2);
        assert!(!document.find(1, &Query::new("line of").unwrap()).unwrap().is_empty());
        files.pdf("a.vi.mono.pdf", &[lines(), lines()]);
    }
}

/// The app crashed when one thread read a page while another closed a document whose pages name the same fonts.
#[test]
fn documents_with_equal_fonts_are_read_and_closed_on_several_threads() {
    const THREADS: usize = 8;
    let files = Files::new();
    // The font stands in the page itself, not in an object of its own.
    let fonts: String = ["Helvetica", "Times-Roman", "Courier", "Symbol", "Times-Bold", "Helvetica-Bold"]
        .map(|name| format!("/{name} << /Type /Font /Subtype /Type1 /BaseFont /{name} >>"))
        .concat();
    let text = "BT /Helvetica 12 Tf 20 20 Td (one) Tj /Times-Roman 12 Tf (two) Tj /Courier 12 Tf (three) Tj /Times-Bold 12 Tf (four) Tj ET";
    let path = files.write(
        "a.pdf",
        format!(
            "%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << {fonts} >> >> >>\nendobj\n\
             4 0 obj\n<< /Length {} >>\nstream\n{text}\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n",
            text.len()
        ),
    );
    let start = std::sync::Barrier::new(THREADS);
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                start.wait();
                for _ in 0..40 {
                    assert_eq!(Document::open(&path).unwrap().page_text(0).unwrap(), "onetwothreefour");
                }
            });
        }
    });
}

/// The font stands in the page itself and refers to object 5, which holds other widths in each file. Sharing a store, the second document got the
/// font of the first.
#[test]
fn a_document_does_not_get_the_font_of_another_open_one() {
    let files = Files::new();
    let text = "BT /F 10 Tf 20 20 Td (AB) Tj ET";
    let open = |width: u32| {
        let path = files.write(
            &format!("{width}.pdf"),
            format!(
                "%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
                 3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F << /Type /Font \
                 /Subtype /Type1 /BaseFont /Helvetica /FirstChar 65 /LastChar 66 /Widths 5 0 R /FontDescriptor 6 0 R >> >> >> >>\nendobj\n\
                 4 0 obj\n<< /Length {} >>\nstream\n{text}\nendstream\nendobj\n5 0 obj\n[{width} 500]\nendobj\n\
                 6 0 obj\n<< /Type /FontDescriptor /FontName /Helvetica /Flags 32 /Ascent 700 /Descent -200 /FontBBox [0 0 1000 1000] >>\n\
                 endobj\ntrailer\n<< /Root 1 0 R >>\n",
                text.len()
            ),
        );
        Document::open(&path).unwrap()
    };
    let (narrow, wide) = (open(500), open(3000));
    let end = |document: &Document| document.letters_in(0, &[[0.0, 0.0, 1.0, 1.0]]).unwrap().iter().filter_map(|(_, b)| *b).map(|b| b[2] * 300.0).fold(0.0, f32::max);
    let (narrow, wide) = (end(&narrow), end(&wide));
    assert!((wide - narrow - 25.0).abs() < 0.5, "{wide} {narrow}");
}

#[test]
fn files_that_cannot_be_read_are_errors() {
    let files = Files::new();
    let error = |path: &std::path::Path| format!("{:#}", Document::open(path).err().unwrap());
    let missing = files.write("x", "").with_file_name("missing.pdf");
    assert!(error(&missing).contains("không có file này"));
    assert!(error(&files.write("text.pdf", "hello")).contains("text.pdf"));
    assert!(error(&files.write("empty.pdf", "")).contains("empty.pdf"));
}

#[test]
fn finding_text_with_and_without_its_marks_and_over_a_line_break() {
    let document = open(&[lines(), lines()]);
    let find = |text: &str| document.find(1, &Query::new(text).unwrap()).unwrap();
    let found = find("LINE of");
    assert_eq!(found.len(), 3);
    let [x0, y0, x1, y1] = found[1].boxes[0];
    assert!(x0 > 0.2 && x1 < 0.4 && y0 < 120.0 / 800.0 && y1 > 116.0 / 800.0, "{:?}", found[1].boxes);
    assert_eq!((found[1].text.as_str(), found[1].page), ("line of", 1));
    assert!(found[1].before.ends_with("second ") && found[1].after.starts_with(" words"));
    let [across] = &find("words second")[..] else { panic!("one place over the line break") };
    assert_eq!(across.boxes.len(), 2);
    assert!(find("nothing").is_empty());
    // The page is known now; the answer stays the same.
    assert_eq!(find("line of"), found);
}

#[test]
fn a_tile_shows_its_part_of_the_page() {
    let document = open(&[lines()]);
    let scale = 4.0;
    let tile = |column, row| document.tile(0, Tile::new(scale, column, row), &AtomicBool::new(false)).unwrap().unwrap();
    let size = |image: &gpui_kit::RenderImage| (image.size(0).width.0 as u32, image.size(0).height.0 as u32);
    // The page is 2400 x 3200 pixels.
    assert_eq!(size(&tile(0, 0)), (TILE, TILE));
    let (column, row) = (2400 / TILE, 3200 / TILE);
    let (left, top) = (column * TILE, row * TILE);
    assert_eq!(size(&tile(column, row)), (2400 - left, 3200 - top));
    let whole = document.picture(0, scale, &AtomicBool::new(false)).unwrap().unwrap();
    let pixel = |image: &gpui_kit::RenderImage, x: u32, y: u32| {
        let at = ((y * image.size(0).width.0 as u32 + x) * 4) as usize;
        image.as_bytes(0).unwrap()[at..at + 4].to_vec()
    };
    let (first, last) = (tile(0, 0), tile(column, row));
    for (x, y) in (0..400).map(|i| (400 + i, 390 + i % 20)) {
        assert_eq!(pixel(&first, x, y), pixel(&whole, x, y));
    }
    assert_eq!(pixel(&last, 10, 10), pixel(&whole, left + 10, top + 10));
}

/// The font is not in the file, and its characters go through one of Adobe's tables.
#[test]
fn japanese_text_without_its_font_is_read() {
    let document = Document::open(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/tests/fixtures/cjk-cmap.pdf"))).unwrap();
    assert_eq!(document.find(0, &Query::new("日本語のテスト").unwrap()).unwrap().len(), 1);
}
