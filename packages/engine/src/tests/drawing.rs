//! Reading and drawing pages, on documents made here.

use mupdf::pdf::{LinkAction, PdfAction, PdfDestination, PdfDocument, PdfLink};
use mupdf::{DestinationKind, Outline, Point, Rect, Size};

use super::support::{put, reopened, text_of};
use crate::drawing::erase::{What, erase};
use crate::drawing::page_swap::{add_links, copy_pages, links, remove_links, swap_in};
use crate::drawing::page_text::dominant;
use crate::drawing::{Canvas, Face, Faces, PageText, Run};

const SERIF: Face = Face { is_serif: true, is_bold: false };
const BLACK: [f32; 3] = [0.0; 3];

fn document(pages: usize) -> PdfDocument {
    let mut document = PdfDocument::new();
    for _ in 0..pages {
        document.new_page(Size::new(400.0, 300.0)).unwrap();
    }
    document
}

fn read(document: &PdfDocument, page: i32) -> PageText {
    PageText::read(&reopened(document).load_page(page).unwrap()).unwrap()
}

fn goto(page: u32, bounds: Rect) -> PdfLink {
    PdfLink { bounds, action: LinkAction::Dest(PdfDestination::Page { page, kind: DestinationKind::Fit }) }
}

#[test]
fn text_is_drawn_where_it_was_asked_for() {
    let (mut pdf, faces) = (document(1), Faces::load().unwrap());
    for turn in [0, 90, 180, 270] {
        let mut page = pdf.load_pdf_page(0).unwrap();
        page.set_rotation(turn).unwrap();
        let mut page = pdf.load_pdf_page(0).unwrap();
        let mut canvas = Canvas::new(&mut pdf, &mut page, &faces).unwrap();
        let run = Run::new(format!("Kiến trúc {turn}"), Point::new(50.0, 60.0 + turn as f32 / 4.0), 12.0, SERIF, [1.0, 0.0, 0.0]);
        canvas.text(&run).unwrap();
        canvas.commit().unwrap();
        let spans: Vec<_> = read(&pdf, 0).spans().filter(|span| span.text == run.text).cloned().collect();
        let [span] = &spans[..] else { panic!("{turn}: {spans:?}") };
        assert!((span.origin.x - 50.0).abs() < 0.01 && (span.origin.y - run.at.y).abs() < 0.01, "{turn}: {:?}", span.origin);
        assert!((span.size - 12.0).abs() < 0.01 && span.color == [1.0, 0.0, 0.0]);
        let width = span.bounds.x1 - span.bounds.x0;
        assert!((width - faces.width(SERIF, &run.text, 12.0)).abs() < 0.1, "{width}");
    }
}

#[test]
fn slanted_and_italic_text_keeps_its_line() {
    let (mut pdf, faces) = (document(1), Faces::load().unwrap());
    let mut page = pdf.load_pdf_page(0).unwrap();
    let mut canvas = Canvas::new(&mut pdf, &mut page, &faces).unwrap();
    let angle = 30_f32.to_radians();
    canvas.text(&Run { angle, ..Run::new("đi xuống", Point::new(50.0, 50.0), 10.0, SERIF, BLACK) }).unwrap();
    canvas.text(&Run { is_italic: true, ..Run::new("nghiêng", Point::new(50.0, 250.0), 10.0, SERIF, BLACK) }).unwrap();
    canvas.commit().unwrap();
    let text = read(&pdf, 0);
    let down = text.lines.iter().find(|line| line.text().starts_with("đi")).unwrap();
    assert!((down.direction.x - angle.cos()).abs() < 1e-3 && (down.direction.y - angle.sin()).abs() < 1e-3, "{:?}", down.direction);
    assert!(text.lines.iter().any(|line| line.text() == "nghiêng" && line.is_level()));
}

#[test]
fn erased_text_is_gone_and_its_neighbours_stay() {
    let mut pdf = document(1);
    put(&mut pdf, 0, &[(50.0, 50.0, 12.0, "first line"), (50.0, 80.0, 12.0, "second line"), (200.0, 50.0, 12.0, "beside")]);
    let mut page = pdf.load_pdf_page(0).unwrap();
    erase(&mut page, [Rect::new(45.0, 40.0, 150.0, 55.0)], What::Text).unwrap();
    assert_eq!(text_of(&pdf, 0), ["beside", "second line"]);
}

#[test]
fn only_drawings_that_lie_inside_are_erased() {
    let (mut pdf, faces) = (document(1), Faces::load().unwrap());
    let mut page = pdf.load_pdf_page(0).unwrap();
    let mut canvas = Canvas::new(&mut pdf, &mut page, &faces).unwrap();
    canvas.fill(&Rect::new(50.0, 52.0, 120.0, 53.0), BLACK);
    canvas.fill(&Rect::new(10.0, 10.0, 390.0, 290.0), [0.9, 0.9, 0.9]);
    canvas.dots(&[Point::new(60.0, 100.0), Point::new(66.0, 100.0)], 1.0, BLACK);
    canvas.commit().unwrap();
    put(&mut pdf, 0, &[(50.0, 50.0, 12.0, "underlined")]);
    assert_eq!(pdf.load_pdf_page(0).unwrap().drawings().unwrap().len(), 3, "the dots are one drawing");
    let mut page = pdf.load_pdf_page(0).unwrap();
    erase(&mut page, [Rect::new(48.0, 40.0, 122.0, 55.0)], What::LineArt).unwrap();
    assert_eq!(reopened(&pdf).load_pdf_page(0).unwrap().drawings().unwrap().len(), 2);
    assert_eq!(text_of(&pdf, 0), ["underlined"]);
}

#[test]
fn a_swapped_page_keeps_what_leads_to_it() {
    let mut pdf = document(3);
    put(&mut pdf, 1, &[(50.0, 50.0, 12.0, "old")]);
    let to_second = Outline { title: "two".into(), uri: None, dest: Some(at(1)), down: Vec::new() };
    pdf.set_outlines(&[to_second]).unwrap();
    let mut page = pdf.load_pdf_page(0).unwrap();
    assert_eq!(add_links(&mut pdf, &mut page, &[goto(1, Rect::new(10.0, 10.0, 60.0, 20.0))]), 0);

    let mut donor = document(2);
    put(&mut donor, 1, &[(70.0, 90.0, 12.0, "new")]);
    swap_in(&mut pdf, 1, &donor, 1).unwrap();
    let pdf = reopened(&pdf);
    assert_eq!((pdf.page_count().unwrap(), text_of(&pdf, 1)), (3, vec!["new".to_owned()]));
    assert_eq!(pdf.outlines().unwrap()[0].dest.unwrap().loc.page_number, 1);
    let found = links(&pdf.load_pdf_page(0).unwrap()).unwrap();
    assert!(matches!(found[0].action.destination(), Some(PdfDestination::Page { page: 1, .. })), "{found:?}");
    assert_eq!(text_of(&copy_pages(&pdf, [1]).unwrap(), 0), ["new"]);
}

fn at(page: u32) -> mupdf::link::LinkDestination {
    let loc = mupdf::document::Location { chapter: 0, page_in_chapter: page, page_number: page };
    mupdf::link::LinkDestination { loc, kind: DestinationKind::Fit }
}

#[test]
fn links_in_an_area_are_replaced() {
    let mut pdf = document(2);
    let web = |y: f32| PdfLink {
        bounds: Rect::new(50.0, y, 90.0, y + 10.0),
        action: LinkAction::Action(PdfAction::Uri(format!("https://example.com/{y}"))),
    };
    let mut page = pdf.load_pdf_page(0).unwrap();
    assert_eq!(add_links(&mut pdf, &mut page, &[web(20.0), web(100.0)]), 0);
    let mut page = pdf.load_pdf_page(0).unwrap();
    remove_links(&pdf, &mut page, |bounds| bounds.y0 < 50.0).unwrap();
    let uris = |pdf: &PdfDocument| {
        let found = links(&reopened(pdf).load_pdf_page(0).unwrap()).unwrap();
        found.iter().map(|link| link.action.to_uri()).collect::<Vec<_>>()
    };
    assert_eq!(uris(&pdf), ["https://example.com/100"]);
}

#[test]
fn a_page_has_one_main_style() {
    let mut pdf = document(1);
    put(&mut pdf, 0, &[(50.0, 50.0, 20.0, "Title"), (50.0, 80.0, 10.0, "body text of"), (50.0, 95.0, 10.0, "the page")]);
    let text = read(&pdf, 0);
    assert_eq!(dominant(text.spans()).unwrap().text, "body text of");
    assert_eq!(text.words().iter().map(|word| &word.text[..]).collect::<Vec<_>>(), ["Title", "body", "text", "of", "the", "page"]);
    let part = text.spans_in(&Rect::new(75.0, 75.0, 400.0, 82.0));
    assert_eq!(part.iter().map(|span| &span.text[..]).collect::<Vec<_>>(), ["text of"], "{part:?}");
}
