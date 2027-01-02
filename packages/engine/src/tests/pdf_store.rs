//! Documents open on several threads.

use std::sync::Barrier;
use std::sync::mpsc::channel;

use mupdf::pdf::PdfDocument;
use mupdf::{Colorspace, Matrix};

use crate::drawing::PageText;
use crate::pdf_store::from_bytes;

const FONTS: [&str; 6] = ["Helvetica", "Helvetica-Bold", "Times-Roman", "Times-Bold", "Courier", "Symbol"];

/// A page with "AB" in each font. The fonts stand in the page itself, and the width of "A" in object 5.
fn page_with_fonts_inside(width: u32) -> Vec<u8> {
    let fonts = FONTS.map(|name| {
        format!("/{name} << /Type /Font /Subtype /Type1 /BaseFont /{name} /FirstChar 65 /LastChar 66 /Widths 5 0 R /FontDescriptor 6 0 R >>")
    });
    let lines: String = FONTS.iter().enumerate().map(|(n, name)| format!("BT /{name} 10 Tf 20 {} Td (AB) Tj ET\n", 40 + n * 30)).collect();
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << {} >> >> >>", fonts.concat()),
        format!("<< /Length {} >>\nstream\n{lines}endstream", lines.len()),
        format!("[{width} 500]"),
        "<< /Type /FontDescriptor /FontName /Helvetica /Flags 32 /Ascent 700 /Descent -200 /FontBBox [0 0 1000 1000] >>".into(),
    ];
    let objects: String = objects.iter().enumerate().map(|(n, object)| format!("{} 0 obj\n{object}\nendobj\n", n + 1)).collect();
    format!("%PDF-1.4\n{objects}trailer\n<< /Root 1 0 R >>\n").into_bytes()
}

/// Where the longest line ends.
fn end_of_text(document: &PdfDocument) -> f32 {
    let text = PageText::read(&document.load_page(0).unwrap()).unwrap();
    text.lines.iter().map(|line| line.bounds.x1).fold(0.0, f32::max)
}

#[test]
fn a_document_does_not_get_the_fonts_of_one_on_another_thread() {
    let (read, is_read) = channel();
    let (finish, finished) = channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let wide = from_bytes(&page_with_fonts_inside(3000)).unwrap();
            read.send(end_of_text(&wide)).unwrap();
            finished.recv().unwrap(); // the document stays open
        });
        let wide = is_read.recv().unwrap();
        let narrow = end_of_text(&from_bytes(&page_with_fonts_inside(500)).unwrap());
        finish.send(()).unwrap();
        assert!((wide - narrow - 25.0).abs() < 0.1, "{wide} {narrow}");
    });
}

/// Sharing a store, this crashed: one thread looked for its fonts among those of a document that another thread was closing.
#[test]
fn many_threads_open_and_close_documents_with_equal_fonts() {
    const THREADS: usize = 8;
    let (pdf, start) = (page_with_fonts_inside(500), Barrier::new(THREADS));
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                start.wait();
                for _ in 0..40 {
                    let page = from_bytes(&pdf).unwrap().load_page(0).unwrap();
                    let picture = page.to_pixmap(&Matrix::IDENTITY, &Colorspace::device_rgb(), false, false).unwrap();
                    assert!(picture.samples().iter().any(|sample| *sample < 128));
                }
            });
        }
    });
}
