//! Reading pictures with the real engines: Apple Vision on a Mac, and everywhere the models that are downloaded when they are not there yet.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use mupdf::pdf::PdfDocument;
use mupdf::{Point, Rect, Size};

use super::support::{TEXT_PDF, reopened};
use crate::blocking::Blocking;
use crate::cancel::CancellationToken;
use crate::downloads::OCR_MODELS;
use crate::drawing::save::save_over;
use crate::drawing::{Canvas, Face, Faces, PageText, Run};
use crate::file_errors::open_pdf;
use crate::image_page::read::{Engine, Reader};
use crate::image_page::slanted;
use crate::ocr::{Line, Reading};
use crate::page_text;
use crate::picture::Picture;
use crate::picture::page::{PagePicture, draw_at, to_image};
use crate::picture::warp::{affine, rotation};
use crate::source_lang::{Detection, JAPANESE, detect_pictures};
use crate::{downloads, scan};

const JAPANESE_PDF: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/golden/fixtures/ja.pdf");
const SANS: Face = Face { is_serif: false, is_bold: false };

fn engines() -> Vec<Engine> {
    if cfg!(target_os = "macos") { vec![Engine::Vision, Engine::Rapid] } else { vec![Engine::Rapid] }
}

/// The user's home, with the models in it.
fn home() -> PathBuf {
    static HOME: LazyLock<PathBuf> = LazyLock::new(|| {
        let home = downloads::home().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(downloads::ensure(&OCR_MODELS, &home, &mut |_, _| {}, &CancellationToken::new())).unwrap();
        home
    });
    HOME.clone()
}

fn read(engine: Engine, image: &Picture) -> Vec<Line> {
    Reader::open(engine, &home()).unwrap().read(image, Reading::English).unwrap()
}

/// A picture of `runs`, a pixel for each point.
fn drawn(size: Size, runs: &[Run]) -> Picture {
    let (mut document, faces) = (PdfDocument::new(), Faces::load().unwrap());
    document.new_page(size).unwrap();
    let mut page = document.load_pdf_page(0).unwrap();
    let mut canvas = Canvas::new(&mut document, &mut page, &faces).unwrap();
    canvas.fill(&Rect::new(0.0, 0.0, size.width, size.height), [0.96, 0.96, 0.92]);
    runs.iter().for_each(|run| canvas.text(run).unwrap());
    canvas.commit().unwrap();
    draw_at(&reopened(&document).load_page(0).unwrap(), 72.0).unwrap()
}

#[test]
fn a_slide_is_read_line_by_line() {
    let texts = ["Quarterly revenue report", "Growth exceeded expectations", "Customers renewed early this year"];
    let run = |(n, text): (usize, &&str)| Run::new(*text, Point::new(80.0, 160.0 + 150.0 * n as f32), 52.0, SANS, [0.1, 0.1, 0.2]);
    let image = drawn(Size::new(1280.0, 720.0), &texts.iter().enumerate().map(run).collect::<Vec<_>>());
    for engine in engines() {
        let lines = read(engine, &image);
        assert_eq!(lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), texts, "{engine:?}");
        for line in &lines {
            let [x0, y0, x1, y1] = line.bounds;
            assert!(x0 >= 0.0 && y0 >= 0.0 && x1 <= 1280.0 && y1 <= 720.0 && y1 - y0 < 0.9 * 52.0 * 1.6, "{engine:?}: {line:?}");
            assert_eq!(line.words.len(), line.text.split(' ').count());
            assert!(line.words.iter().all(|word| word.bounds[0] >= x0 - 0.01 && word.bounds[2] <= x1 + 0.01), "{engine:?}: {line:?}");
        }
    }
}

/// A page whose lines all slope alike is a crooked scan, and not a set of slanted labels.
#[test]
fn lines_that_all_slope_alike_are_no_labels() {
    let text = "the system comprises three main components here";
    let run = |n: i32| Run::new(text, Point::new(200.0, 240.0 + 70.0 * n as f32), 40.0, SANS, [0.0; 3]);
    let image = drawn(Size::new(1600.0, 900.0), &(0..5).map(run).collect::<Vec<_>>());
    let image = affine(&image, &rotation((800.0, 450.0), 3.0), 1600, 900);
    for engine in engines() {
        let lines = read(engine, &image);
        assert!(lines.len() == 5 && lines.iter().all(|line| line.corners.is_some()), "{engine:?}: {lines:?}");
        let picture = PagePicture { image: image.clone(), page: (480.0, 270.0), origin: (0.0, 0.0), pixel: (0.3, 0.3) };
        let texts = slanted::texts(&picture, &lines).unwrap();
        assert!(texts.labels.is_empty(), "{engine:?}");
        assert!(texts.blocks().count() > 0, "{engine:?}");
    }
}

/// Writes a scan of the pages of `pdf`, turned by `degrees` to the left.
fn scanned(pdf: &str, degrees: f64, to: &Path) {
    let source = open_pdf(Path::new(pdf)).unwrap();
    let (mut document, faces) = (PdfDocument::new(), Faces::load().unwrap());
    for number in 0..source.page_count().unwrap() {
        let page = source.load_page(number).unwrap();
        let (image, whole) = (draw_at(&page, 200.0).unwrap(), page.bounds().unwrap());
        let (width, height) = (image.width, image.height);
        let image = affine(&image, &rotation((width as f64 / 2.0, height as f64 / 2.0), degrees), width, height);
        document.new_page(Size::new(whole.width(), whole.height())).unwrap();
        let mut page = document.load_pdf_page(number).unwrap();
        let mut canvas = Canvas::new(&mut document, &mut page, &faces).unwrap();
        canvas.image(&to_image(&image).unwrap(), &whole).unwrap();
        canvas.commit().unwrap();
    }
    save_over(document, to).unwrap();
}

/// How many of the characters of `want` (without blanks) are also in `got`, in any order.
fn found(want: &str, got: &str) -> f64 {
    let count = |text: &str| {
        let mut counts = std::collections::HashMap::<char, usize>::new();
        text.chars().filter(|c| !c.is_whitespace()).for_each(|c| *counts.entry(c).or_default() += 1);
        counts
    };
    let (want, got) = (count(want), count(got));
    want.iter().map(|(c, n)| *n.min(got.get(c).unwrap_or(&0))).sum::<usize>() as f64 / want.values().sum::<usize>() as f64
}

fn with_text(source: &Path, target: &Path, reading: Reading) -> f64 {
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    let _entered = runtime.enter();
    let blocking = Blocking::new(CancellationToken::new());
    let home = home();
    scan::add_text(source, target, &[scan::ToRead { index: 0, is_scan: true }], reading, &scan::Readers::for_pages(&home, 1), &blocking, |_, _| {}).unwrap()[&0]
}

#[test]
fn a_tilted_scan_is_made_level_and_gets_text() {
    let folder = tempfile::tempdir().unwrap();
    let (source, target) = (folder.path().join("scan.pdf"), folder.path().join("text.pdf"));
    let truth = open_pdf(Path::new(TEXT_PDF)).unwrap();
    for degrees in [0.0, 1.0, -1.0] {
        scanned(TEXT_PDF, degrees, &source);
        let angle = with_text(&source, &target, Reading::English);
        assert!((angle + degrees).abs() < 0.2, "{degrees}: {angle}");
        let text = page_text::read(&target).unwrap().remove(0);
        let part = found(&page_text::read(Path::new(TEXT_PDF)).unwrap()[0], &text);
        assert!(part > 0.95, "{degrees}: {part}");
        assert!(text.find("large model").unwrap() < text.find("Our approach").unwrap(), "the left column comes first");
        let page = open_pdf(&target).unwrap().load_page(0).unwrap();
        let read = PageText::read(&page).unwrap();
        assert!(read.lines.iter().all(|line| line.direction.y.atan2(line.direction.x).abs() < 0.006), "{degrees}: level");
        // a word lies where the page without a tilt has it
        let place = |text: &PageText| text.words().into_iter().find(|word| word.text.starts_with("Anonymous")).unwrap().bounds;
        let (got, want) = (place(&read), place(&PageText::read(&truth.load_page(0).unwrap()).unwrap()));
        assert!((got.x0 - want.x0).abs() < 2.5 && (got.y1 - want.y1).abs() < 5.0, "{degrees}: {got:?} {want:?}");
    }
}

#[test]
fn a_japanese_scan_is_known_and_read() {
    let folder = tempfile::tempdir().unwrap();
    let (source, target) = (folder.path().join("scan.pdf"), folder.path().join("text.pdf"));
    scanned(JAPANESE_PDF, 0.0, &source);
    let home = home();
    let readers = scan::Readers::new(&home, 1);
    let detected = detect_pictures(&[0, 1], |page| scan::quick_text(&source, page, &readers)).unwrap();
    assert_eq!(detected, Detection::Language(JAPANESE));
    let truth = page_text::read(Path::new(JAPANESE_PDF)).unwrap().remove(0);
    with_text(&source, &target, Reading::Japanese);
    let text = page_text::read(&target).unwrap().remove(0);
    assert!(found(&truth, &text) > 0.95, "{text}");
    with_text(&source, &target, Reading::English);
    let text = page_text::read(&target).unwrap().remove(0);
    assert!(!text.chars().any(twinlex_contracts::cjk::is_cjk), "an English reading has no Japanese: {text}");
}
