//! Pictures from PDF files: a page as it looks, and the picture a page consists of.

use std::sync::{Arc, Mutex, PoisonError};

use mupdf::pdf::PdfDocument;
use mupdf::{ColorParams, Colorspace, Device, Error, Image, Matrix, NativeDevice, Page, Pixmap, Rect};

use super::{Picture, Raster};

/// A single picture covering this part of a page is taken as it is, without drawing the page.
const FULL_PAGE: f32 = 0.95;
/// Of a page or a picture, in pixels. A scan of a large page has about as many; a poster with 300 pixels an inch would need gigabytes.
const LONGEST_SIDE: f64 = 6000.0;

/// A page's picture, and where it lies on the page.
#[derive(Clone)]
pub struct PagePicture {
    pub image: Picture,
    /// Width and height of the page in points.
    pub page: (f64, f64),
    /// The point of the page where the picture starts.
    pub origin: (f64, f64),
    /// The size of a pixel in points.
    pub pixel: (f64, f64),
}

impl PagePicture {
    /// A box in pixels as a box in points.
    pub fn to_points(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        let ((ox, oy), (sx, sy)) = (self.origin, self.pixel);
        [ox + x0 * sx, oy + y0 * sy, ox + x1 * sx, oy + y1 * sy]
    }
}

pub fn from_pixmap(pixmap: &Pixmap) -> Picture {
    let (width, height, stride, n) = (pixmap.width() as usize, pixmap.height() as usize, pixmap.stride() as usize, usize::from(pixmap.n()));
    let samples = pixmap.samples();
    let rgb = (0..height).flat_map(|y| samples[y * stride..][..width * n].chunks_exact(n).flat_map(|p| [p[2], p[1], p[0]]));
    Raster::from_data(width, height, 3, rgb.collect())
}

/// For MuPDF, which then stores it in a PDF file without loss.
pub fn to_image(image: &Picture) -> Result<Image, Error> {
    Image::from_pixmap(&to_pixmap(image)?)
}

pub fn to_pixmap(image: &Picture) -> Result<Pixmap, Error> {
    let mut pixmap = Pixmap::new_with_w_h(&Colorspace::device_rgb(), image.width as i32, image.height as i32, false)?;
    let stride = pixmap.stride() as usize;
    for (y, row) in pixmap.samples_mut().chunks_mut(stride).enumerate().take(image.height) {
        for (to, from) in row.as_chunks_mut::<3>().0.iter_mut().zip(image.row(y).as_chunks::<3>().0) {
            *to = [from[2], from[1], from[0]];
        }
    }
    Ok(pixmap)
}

/// Draws the page as it is shown, `width` x `height` pixels large, on white.
pub fn draw(page: &Page, width: usize, height: usize) -> Result<Picture, Error> {
    let bounds = page.bounds()?;
    let mut pixmap = Pixmap::new_with_w_h(&Colorspace::device_rgb(), width as i32, height as i32, false)?;
    pixmap.clear_with(0xff)?;
    let (sx, sy) = (width as f32 / bounds.width(), height as f32 / bounds.height());
    let place = Matrix::new(sx, 0.0, 0.0, sy, -bounds.x0 * sx, -bounds.y0 * sy);
    page.run(&Device::from_pixmap(&pixmap)?, &place)?;
    Ok(from_pixmap(&pixmap))
}

/// Draws the page with `dpi` pixels an inch, fewer for a very large page.
pub fn draw_at(page: &Page, dpi: f64) -> Result<Picture, Error> {
    let bounds = page.bounds()?;
    let (width, height) = (f64::from(bounds.width()), f64::from(bounds.height()));
    let scale = (dpi / 72.0).min(LONGEST_SIDE / width.max(height));
    draw(page, (width * scale).ceil() as usize, (height * scale).ceil() as usize)
}

/// Draws the part `area` of the page with `dpi` pixels an inch, fewer for a very large one.
pub fn part_at(page: &Page, area: &Rect, dpi: f32) -> Result<PagePicture, Error> {
    let (bounds, scale) = (page.bounds()?, (dpi / 72.0).min(LONGEST_SIDE as f32 / area.width().max(area.height())));
    // whole pixels, but for an error of the arithmetic
    let (x0, y0) = ((area.x0 * scale + 0.001).floor(), (area.y0 * scale + 0.001).floor());
    let (x1, y1) = ((area.x1 * scale - 0.001).ceil(), (area.y1 * scale - 0.001).ceil());
    let mut pixmap = Pixmap::new_with_w_h(&Colorspace::device_rgb(), (x1 - x0) as i32, (y1 - y0) as i32, false)?;
    pixmap.clear_with(0xff)?;
    page.run(&Device::from_pixmap(&pixmap)?, &Matrix::new(scale, 0.0, 0.0, scale, -x0, -y0))?;
    let image = from_pixmap(&pixmap);
    let pixel = (f64::from(area.width()) / image.width as f64, f64::from(area.height()) / image.height as f64);
    let page = (f64::from(bounds.width()), f64::from(bounds.height()));
    Ok(PagePicture { image, page, origin: (f64::from(area.x0), f64::from(area.y0)), pixel })
}

/// A picture as a page shows it: `place` leads from the unit square to the page.
#[derive(Clone)]
struct Shown {
    place: Matrix,
    size: (u32, u32),
    has_mask: bool,
}

type Pixels = Arc<Mutex<Option<Result<Picture, Error>>>>;

/// Notes the pictures drawn, and keeps the pixels of the first when `keep` is set.
struct Pictures {
    found: Arc<Mutex<Vec<Shown>>>,
    pixels: Option<Pixels>,
}

impl NativeDevice for Pictures {
    fn fill_image(&mut self, image: &Image, place: Matrix, _: f32, _: ColorParams) {
        let shown = Shown { place, size: (image.width(), image.height()), has_mask: image.mask().is_some() };
        self.found.lock().unwrap_or_else(PoisonError::into_inner).push(shown);
        if let Some(pixels) = &self.pixels {
            pixels.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(|| pixels_of(image));
        }
    }
    fn fill_image_mask(&mut self, image: &Image, place: Matrix, _: &Colorspace, _: &[f32], _: f32, _: ColorParams) {
        let shown = Shown { place, size: (image.width(), image.height()), has_mask: true };
        self.found.lock().unwrap_or_else(PoisonError::into_inner).push(shown);
    }
}

/// The pixels of a picture in red, green and blue, whatever colours it is stored in; fewer for a very large one.
pub fn pixels_of(image: &Image) -> Result<Picture, Error> {
    let (width, height) = (image.width(), image.height());
    let scale = LONGEST_SIDE / f64::from(width.max(height));
    let (width, height) = if scale < 1.0 {
        [width, height].map(|side| (f64::from(side) * scale).round().max(1.0) as u32).into()
    } else {
        let own = image.to_pixmap()?;
        if own.n() == 3 && own.color_space().is_some_and(|space| space.is_rgb()) {
            return Ok(from_pixmap(&own));
        }
        (width, height)
    };
    let mut pixmap = Pixmap::new_with_w_h(&Colorspace::device_rgb(), width as i32, height as i32, false)?;
    pixmap.clear_with(0xff)?;
    Device::from_pixmap(&pixmap)?.fill_image(image, &Matrix::new_scale(width as f32, height as f32), 1.0, ColorParams::default())?;
    Ok(from_pixmap(&pixmap))
}

fn pictures(page: &Page) -> Result<Vec<Shown>, Error> {
    let found = Arc::<Mutex<Vec<Shown>>>::default();
    page.run(&Device::from_native(Pictures { found: found.clone(), pixels: None })?, &Matrix::IDENTITY)?;
    let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(std::mem::take(&mut *found))
}

/// The pixels an inch of the sharpest picture on the page; 400 for a page without one, and at least 72.
pub fn own_resolution(page: &Page) -> Result<f64, Error> {
    let sharpness = |shown: &Shown| {
        let m = &shown.place;
        let side = |pixels: u32, a: f32, b: f32| if a.hypot(b) > 0.0 { f64::from(pixels) / f64::from(a.hypot(b)) * 72.0 } else { 0.0 };
        side(shown.size.0, m.a, m.b).max(side(shown.size.1, m.c, m.d))
    };
    Ok(pictures(page)?.iter().map(sharpness).reduce(f64::max).map_or(400.0, |dpi| dpi.max(72.0)))
}

/// The place of the picture that is the whole page: the only one, upright, without a mask.
fn whole_page(page: &Page) -> Result<Option<Rect>, Error> {
    let bounds = page.bounds()?;
    let area = |r: &Rect| if r.is_empty() { 0.0 } else { r.width() * r.height() };
    Ok(match pictures(page)?.as_slice() {
        [only] if !only.has_mask && only.size.0 > 0 && only.size.1 > 0 => {
            let m = &only.place;
            let upright = m.a > 0.0 && m.d > 0.0 && m.b.abs() <= 1e-3 * m.a && m.c.abs() <= 1e-3 * m.d;
            let place = Rect::new(0.0, 0.0, 1.0, 1.0).transform(m);
            (upright && area(&place.intersect(&bounds)) >= FULL_PAGE * area(&bounds)).then_some(place)
        }
        _ => None,
    })
}

/// The picture of an image page: the picture it consists of in its own pixels, or the page drawn with 300 pixels an inch.
pub fn page_picture(document: &PdfDocument, index: usize) -> Result<PagePicture, Error> {
    let page = document.load_pdf_page(index as i32)?;
    let bounds = page.bounds()?;
    let size = (f64::from(bounds.width()), f64::from(bounds.height()));
    if page.rotation()? == 0
        && let Some(place) = whole_page(&page)?
    {
        let pixels = Pixels::default();
        page.run(&Device::from_native(Pictures { found: Arc::default(), pixels: Some(pixels.clone()) })?, &Matrix::IDENTITY)?;
        let image = pixels.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(image) = image.transpose()? {
            let pixel = (f64::from(place.width()) / image.width as f64, f64::from(place.height()) / image.height as f64);
            return Ok(PagePicture { image, page: size, origin: (f64::from(place.x0), f64::from(place.y0)), pixel });
        }
    }
    let image = draw_at(&page, 300.0)?;
    let pixel = (size.0 / image.width as f64, size.1 / image.height as f64);
    Ok(PagePicture { image, page: size, origin: (0.0, 0.0), pixel })
}
