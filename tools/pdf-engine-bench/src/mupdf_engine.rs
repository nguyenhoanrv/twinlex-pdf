use anyhow::{Context, Result, bail};
use image::RgbaImage;
use mupdf::{Colorspace, Device, Document, IRect, Matrix, Page, Pixmap, Quad, Rect as MuRect, TextPage, TextPageFlags};

use crate::engine::{Engine, Point, Rect, Selection};

/// Upper bound of highlighted runs on one page; MuPDF stops writing there.
const MAX_QUADS: usize = 4096;

pub struct MuPdf {
    doc: Document,
    pages: usize,
}

impl MuPdf {
    pub fn open(path: &str, password: Option<&str>) -> Result<Self> {
        let mut doc = Document::open(path)?;
        if doc.needs_password()? && !doc.authenticate(password.unwrap_or_default())? {
            bail!("the file needs a password");
        }
        let pages = usize::try_from(doc.page_count()?)?;
        Ok(Self { doc, pages })
    }

    fn page(&self, page: usize) -> Result<(Page, MuRect)> {
        let page = self.doc.load_page(i32::try_from(page)?)?;
        let bounds = page.bounds()?;
        Ok((page, bounds))
    }

    fn text_page(&self, page: usize) -> Result<(TextPage, MuRect)> {
        let (page, bounds) = self.page(page)?;
        Ok((page.to_text_page(TextPageFlags::PRESERVE_WHITESPACE)?, bounds))
    }
}

pub fn quad_rect(q: &Quad, origin: &MuRect) -> Rect {
    let xs = [q.ul.x, q.ur.x, q.ll.x, q.lr.x];
    let ys = [q.ul.y, q.ur.y, q.ll.y, q.lr.y];
    let min = |v: &[f32]| v.iter().copied().fold(f32::INFINITY, f32::min);
    let max = |v: &[f32]| v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    [min(&xs) - origin.x0, min(&ys) - origin.y0, max(&xs) - origin.x0, max(&ys) - origin.y0]
}

fn center(r: &Rect) -> Point {
    ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0)
}

fn contains(r: &Rect, p: Point) -> bool {
    p.0 >= r[0] && p.0 <= r[2] && p.1 >= r[1] && p.1 <= r[3]
}

impl Engine for MuPdf {
    fn page_count(&self) -> usize {
        self.pages
    }

    fn render(&mut self, page: usize, scale: f32) -> Result<RgbaImage> {
        let (page, b) = self.page(page)?;
        // Same steps as the reader: parse into a display list, then rasterize the list.
        let list = page.to_display_list(true)?;
        let (w, h) = (((b.x1 - b.x0) * scale).round() as i32, ((b.y1 - b.y0) * scale).round() as i32);
        let mut pixmap = Pixmap::new_with_rect(&Colorspace::device_rgb(), IRect::new(0, 0, w, h), true)?;
        pixmap.clear_with(255)?;
        let device = Device::from_pixmap(&pixmap)?;
        let ctm = Matrix::new(scale, 0.0, 0.0, scale, -b.x0 * scale, -b.y0 * scale);
        list.run(&device, &ctm, MuRect::new(0.0, 0.0, w as f32, h as f32))?;
        drop(device);
        RgbaImage::from_raw(pixmap.width(), pixmap.height(), pixmap.samples().to_vec()).context("unexpected pixmap layout")
    }

    fn text(&mut self, page: usize) -> Result<String> {
        Ok(self.text_page(page)?.0.to_text()?)
    }

    fn select(&mut self, page: usize, from: Point, to: Point) -> Result<Selection> {
        let (mut text_page, b) = self.text_page(page)?;
        let zero = mupdf::Point::new(0.0, 0.0);
        let mut quads = vec![Quad::new(zero, zero, zero, zero); MAX_QUADS];
        // `highlight_selection` takes `&[Quad]` but writes to it. Going through an opaque pointer keeps the optimizer from
        // assuming the values are unchanged after the call.
        let ptr = std::hint::black_box(quads.as_mut_ptr());
        // SAFETY: `ptr` comes from `quads`, which outlives the slice and has MAX_QUADS initialized elements.
        let out = unsafe { std::slice::from_raw_parts(ptr, MAX_QUADS) };
        let point = |p: Point| mupdf::Point::new(p.0 + b.x0, p.1 + b.y0);
        let n = text_page.highlight_selection(point(from), point(to), out)?;
        std::hint::black_box(ptr);
        quads.truncate(usize::try_from(n)?);
        let rects: Vec<Rect> = quads.iter().map(|q| quad_rect(q, &b)).collect();
        let (Some(first), Some(last)) = (rects.first(), rects.last()) else {
            return Ok(Selection::default());
        };
        // 0.8.0 has no `copy_selection` (merged upstream after it). The highlighted characters are one run in reading order, so
        // the first character of the first rect and the last of the last rect give the same text.
        let mut chars: Vec<(char, Point)> = Vec::new();
        for block in text_page.blocks() {
            for line in block.lines() {
                chars.extend(line.chars().map(|c| (c.char().unwrap_or('\u{fffd}'), center(&quad_rect(&c.quad(), &b)))));
                chars.push(('\n', (f32::NAN, f32::NAN)));
            }
        }
        let start = chars.iter().position(|(_, p)| contains(first, *p));
        let end = chars.iter().rposition(|(_, p)| contains(last, *p));
        let text = match (start, end) {
            (Some(s), Some(e)) if s <= e => chars[s..=e].iter().map(|(c, _)| c).collect(),
            _ => String::new(),
        };
        Ok(Selection { text, rects })
    }

    fn search(&mut self, page: usize, needle: &str) -> Result<Vec<Rect>> {
        let (text_page, b) = self.text_page(page)?;
        Ok(text_page.search(needle)?.iter().map(|q| quad_rect(q, &b)).collect())
    }
}
