//! Scans: each page is a picture without text. A page is turned level, read, and gets what was read as hidden text over its picture, so that
//! the steps after it find text where they look for it.

pub mod hidden_text;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use mupdf::{Matrix, Point, Rect};
use mupdf::pdf::{PdfDocument, PdfPage};

use crate::blocking::Blocking;
use crate::drawing::{PageText, middle, place_of};
use crate::drawing::save::save_over;
use crate::file_errors::open_pdf;
use crate::ocr::order::reading_order;
use crate::ocr::rapid::{Detection, PAGES, Rapid};
use crate::ocr::{Line, Reading, Word};
use crate::onnx::OnnxError;
use crate::parallel;
use crate::picture::page::{PagePicture, draw_at, own_resolution};
use hidden_text::HiddenText;

/// How many pages are read at once. The lines of only one of them are looked for at a time, see [`Detection`].
const READERS: usize = 4;

/// Lends readers of pictures to threads; loads one when all are in use.
pub struct Readers<'a> {
    home: &'a Path,
    threads: usize,
    detection: Mutex<Option<Detection>>,
    free: Mutex<Vec<Rapid>>,
}

impl<'a> Readers<'a> {
    /// For `count` threads that share the processor.
    pub fn new(home: &'a Path, count: usize) -> Self {
        let all = std::thread::available_parallelism().map_or(1, usize::from);
        Self { home, threads: (all / count.max(1)).max(1), detection: Mutex::default(), free: Mutex::default() }
    }

    /// For [`add_text`] and [`angles`] of `count` pages.
    pub fn for_pages(home: &'a Path, count: usize) -> Self {
        Self::new(home, READERS.min(count))
    }

    fn detection(&self) -> Result<Detection, OnnxError> {
        let mut shared = self.detection.lock().unwrap_or_else(PoisonError::into_inner);
        if shared.is_none() {
            *shared = Some(Detection::load(self.home)?);
        }
        Ok(shared.clone().expect("just set"))
    }

    pub fn with<T>(&self, work: impl FnOnce(&mut Rapid) -> Result<T, OnnxError>) -> Result<T, OnnxError> {
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner).pop();
        let mut reader = free.map_or_else(|| Rapid::load(self.home, self.detection()?, Some(self.threads)), Ok)?;
        let done = work(&mut reader);
        self.free.lock().unwrap_or_else(PoisonError::into_inner).push(reader);
        done
    }
}

/// Turns what the page shows to the left around its middle. The picture itself stays as it is.
fn turn(document: &mut PdfDocument, page: &mut PdfPage, degrees: f64) -> Result<(), mupdf::Error> {
    let Some(to_contents) = page.ctm()?.invert() else { return Ok(()) };
    let whole = page.bounds()?.transform(&to_contents);
    let (x, y) = (f64::from(whole.x0 + whole.x1) / 2.0, f64::from(whole.y0 + whole.y1) / 2.0);
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (e, f) = (x - cos * x + sin * y, y - sin * x - cos * y);
    page.insert_contents(document, format!("q {cos:.7} {sin:.7} {:.7} {cos:.7} {e:.4} {f:.4} cm\n", -sin).as_bytes(), false)?;
    page.insert_contents(document, b"\nQ\n", true)?;
    Ok(())
}

/// Stores a page that is stored on its side as it is shown: BabelDOC leaves text out that does not run to the right in the file.
fn stand_up(document: &mut PdfDocument, page: &mut PdfPage) -> Result<(), mupdf::Error> {
    if page.rotation()? == 0 {
        return Ok(());
    }
    let whole = page.bounds()?;
    let (width, height) = (whole.width(), whole.height());
    // from the old contents to the page as it is shown, and from there to new contents, whose places count up
    let Matrix { a, b, c, d, e, f } = page.ctm()? * &Matrix::new(1.0, 0.0, 0.0, -1.0, 0.0, height);
    page.insert_contents(document, format!("q {a:.6} {b:.6} {c:.6} {d:.6} {e:.4} {f:.4} cm\n").as_bytes(), false)?;
    page.insert_contents(document, b"\nQ\n", true)?;
    let mut object = page.object();
    for name in ["MediaBox", "CropBox"] {
        let mut area = document.new_array()?;
        for side in [0.0, 0.0, width, height] {
            area.array_push(document.new_real(side)?)?;
        }
        object.dict_put(name, area)?;
    }
    object.dict_put("Rotate", document.new_int(0)?)
}

/// Makes a page ready to be read: upright, and level after a turn of `degrees` to the left.
fn straighten(document: &mut PdfDocument, index: usize, degrees: f64) -> Result<PdfPage, mupdf::Error> {
    let mut page = document.load_pdf_page(index as i32)?;
    stand_up(document, &mut page)?;
    if degrees != 0.0 {
        page = document.load_pdf_page(index as i32)?;
        turn(document, &mut page, degrees)?;
    }
    document.load_pdf_page(index as i32)
}

/// Where a place of a page that was turned by `degrees` was before, both as the paragraph map has them: parts of the page from its top left
/// corner. `size` is that of the page.
fn before_turn(place: &[f64; 4], degrees: f64, (width, height): (f64, f64)) -> [f64; 4] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let corners = [(place[0], place[1]), (place[2], place[1]), (place[0], place[3]), (place[2], place[3])].map(|(x, y)| {
        let (x, y) = (x * width - width / 2.0, y * height - height / 2.0);
        ((x * cos - y * sin + width / 2.0) / width, (x * sin + y * cos + height / 2.0) / height)
    });
    crate::ocr::around(&corners).map(|v| crate::json::round(v.clamp(0.0, 1.0), 5))
}

/// [`before_turn`] for the page as the user's PDF has it, which may also be stored on its side. `place` lies on the upright page.
pub fn place_before(page: &PdfPage, place: [f64; 4], degrees: f64) -> Result<[f64; 4], mupdf::Error> {
    let bounds = page.bounds()?;
    let (width, height) = (f64::from(bounds.width()), f64::from(bounds.height()));
    let [x0, y0, x1, y1] = before_turn(&place, degrees, (width, height));
    place_of(page, &Rect::new((x0 * width) as f32, (y0 * height) as f32, (x1 * width) as f32, (y1 * height) as f32))
}

/// A page to read.
#[derive(Clone, Copy, Debug)]
pub struct ToRead {
    /// From 0.
    pub index: usize,
    /// The page is a picture, and may be turned. One that has text stays as it is.
    pub is_scan: bool,
}

/// A page that was read.
struct Read {
    page: ToRead,
    /// By how many degrees it has to be turned to the left.
    angle: f64,
    picture: PagePicture,
    lines: Vec<Line>,
}

/// The page's picture as it is shown, without its pixels.
fn picture_of(page: &PdfPage, image: crate::picture::Picture) -> Result<PagePicture, mupdf::Error> {
    let bounds = page.bounds()?;
    let size = (f64::from(bounds.width()), f64::from(bounds.height()));
    let pixel = (size.0 / image.width as f64, size.1 / image.height as f64);
    Ok(PagePicture { image, page: size, origin: (0.0, 0.0), pixel })
}

/// By how many degrees each of `pages` of a scan has to be turned to the left to be level.
pub fn angles(source: &Path, pages: &[usize], readers: &Readers<'_>, blocking: &Blocking) -> anyhow::Result<BTreeMap<usize, f64>> {
    let found = parallel::map(pages, READERS, |page| {
        blocking.check()?;
        let page_as_shown = straighten(&mut open_pdf(source)?, *page, 0.0)?;
        let image = draw_at(&page_as_shown, own_resolution(&page_as_shown)?)?;
        anyhow::Ok((*page, readers.with(|reader| reader.find(&image, PAGES))?.skew(&image)))
    })?;
    Ok(found.into_iter().collect())
}

/// Takes the words out that the page has already as text: a stamp over the picture, or all of a page with text.
fn leave_out_known(lines: Vec<Line>, text: &PageText, picture: &PagePicture) -> Vec<Line> {
    let known: Vec<Point> = text.letters().map(middle).collect();
    if known.is_empty() {
        return lines;
    }
    let is_known = |word: &Word| {
        let [x0, y0, x1, y1] = picture.to_points(word.bounds).map(|v| v as f32);
        let inside = known.iter().filter(|point| (x0..=x1).contains(&point.x) && (y0..=y1).contains(&point.y)).count();
        inside > 0 && 2 * inside >= word.text.chars().count()
    };
    let without = |mut line: Line| {
        line.words.retain(|word| !is_known(word));
        (!line.words.is_empty()).then_some(line)
    };
    lines.into_iter().filter_map(without).collect()
}

fn read_page(source: &Path, page: ToRead, reading: Reading, readers: &Readers<'_>) -> anyhow::Result<Read> {
    let (mut document, ToRead { index, is_scan }) = (open_pdf(source)?, page);
    let mut shown = if is_scan { straighten(&mut document, index, 0.0)? } else { document.load_pdf_page(index as i32)? };
    let dpi = own_resolution(&shown)?;
    let mut image = draw_at(&shown, dpi)?;
    let mut found = readers.with(|reader| reader.find(&image, PAGES))?;
    let angle = if is_scan { found.skew(&image) } else { 0.0 };
    if angle != 0.0 {
        shown = straighten(&mut document, index, angle)?;
        image = draw_at(&shown, dpi)?;
        found = readers.with(|reader| reader.find(&image, PAGES))?;
    }
    let lines: Vec<Line> = readers.with(|reader| reader.read_found(&image, &found, reading))?.into_iter().map(|(line, _)| line).collect();
    let order = reading_order(&lines.iter().map(|line| line.bounds).collect::<Vec<_>>());
    let mut lines: Vec<Option<Line>> = lines.into_iter().map(Some).collect();
    let lines = order.into_iter().filter_map(|n| lines[n].take()).collect();
    let mut picture = picture_of(&shown, image)?;
    picture.image = crate::picture::Raster::new(0, 0, 3); // no longer needed, and large
    let lines = leave_out_known(lines, &PageText::read(&shown)?, &picture);
    Ok(Read { page, angle, picture, lines })
}

/// The text of one page, read quickly to find its language.
pub fn quick_text(source: &Path, page: usize, readers: &Readers<'_>) -> anyhow::Result<String> {
    let image = draw_at(&open_pdf(source)?.load_page(page as i32)?, 150.0)?;
    let lines = readers.with(|reader| reader.read(&image, PAGES, Reading::Japanese))?; // which also reads Latin letters
    Ok(lines.into_iter().map(|line| line.text).collect::<Vec<_>>().join("\n"))
}

/// Writes a copy of `source` to `target` in which `pages` have hidden text where they had none. Those that are scans are also level; the
/// degrees each of them was turned by to the left are returned. `progress` gets the number of finished pages.
pub fn add_text(
    source: &Path,
    target: &Path,
    pages: &[ToRead],
    reading: Reading,
    readers: &Readers<'_>,
    blocking: &Blocking,
    progress: impl Fn(u64, u64) + Sync,
) -> anyhow::Result<BTreeMap<usize, f64>> {
    let done = AtomicU64::new(0);
    let read = parallel::map(pages, READERS, |page| {
        blocking.check()?;
        let read = read_page(source, *page, reading, readers)?;
        progress(done.fetch_add(1, Ordering::Relaxed) + 1, pages.len() as u64);
        anyhow::Ok(read)
    })?;
    blocking.check()?;
    let mut document = open_pdf(source)?;
    let mut text = HiddenText::load(readers.home)?;
    for Read { page: ToRead { index, is_scan }, angle, picture, lines } in &read {
        let mut page = if *is_scan { straighten(&mut document, *index, *angle)? } else { document.load_pdf_page(*index as i32)? };
        text.write_words(&mut document, &mut page, picture, lines)?;
    }
    save_over(document, target)?;
    Ok(read.into_iter().filter(|read| read.page.is_scan).map(|read| (read.page.index, read.angle)).collect())
}

#[cfg(test)]
mod tests {
    use super::before_turn;

    #[test]
    fn a_place_goes_back_to_the_page_before_it_was_turned() {
        let (width, height) = (600.0, 800.0);
        for degrees in [-2.0f64, 0.8, 2.0] {
            for (x, y) in [(80.0, 90.0), (520.0, 100.0), (300.0, 400.0), (500.0, 720.0)] {
                let (sin, cos) = degrees.to_radians().sin_cos();
                let (px, py) = (x - width / 2.0, y - height / 2.0);
                let (tx, ty) = ((px * cos + py * sin + width / 2.0) / width, (-px * sin + py * cos + height / 2.0) / height);
                let back = before_turn(&[tx, ty, tx, ty], degrees, (width, height));
                assert!((back[0] * width - x).hypot(back[1] * height - y) < 0.02, "{degrees}: {back:?}");
            }
        }
        assert_eq!(before_turn(&[0.1, 0.2, 0.9, 0.3], 0.0, (width, height)), [0.1, 0.2, 0.9, 0.3]);
        assert_ne!(before_turn(&[0.1, 0.2, 0.9, 0.3], 1.0, (width, height)), [0.1, 0.2, 0.9, 0.3]);
    }
}
