//! Pictures of pages for the layout model, and saving with the options the `mupdf` crate does not offer.

use anyhow::{Context as _, Result, bail};
use mupdf::pdf::PdfDocument;
use mupdf::{Colorspace, Matrix};
use std::ffi::{CStr, CString, c_char, c_int};
use std::path::Path;

unsafe extern "C" {
    fn probe_subset_fonts(from: *const c_char, to: *const c_char, garbage: c_int, subset: c_int, object_streams: c_int) -> *const c_char;
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("the path is not UTF-8")
}

pub fn subset_fonts(from: &Path, to: &Path, garbage: i32, subset: bool) -> Result<()> {
    shim_save(&CString::new(text(from)?)?, &CString::new(text(to)?)?, garbage, subset, false)
}

pub fn shim_save(from: &CStr, to: &CStr, garbage: i32, subset: bool, object_streams: bool) -> Result<()> {
    // SAFETY: both strings live until the call returns, and the function keeps MuPDF's errors inside
    let failure = unsafe { probe_subset_fonts(from.as_ptr(), to.as_ptr(), garbage, subset.into(), object_streams.into()) };
    if failure.is_null() {
        return Ok(());
    }
    // SAFETY: a static buffer of the function, closed by a zero
    bail!("MuPDF: {}", unsafe { CStr::from_ptr(failure) }.to_string_lossy())
}

pub struct Raster {
    pub width: usize,
    pub height: usize,
    /// Size of the page in points.
    pub page: [f32; 2],
    pub rgb: Vec<u8>,
}

/// The page without its rotation. `long_edge` lowers the resolution of a page more than twice as long.
pub fn render(doc: &PdfDocument, number: i32, dpi: f32, long_edge: Option<f32>) -> Result<Raster> {
    let mut page = doc.load_pdf_page(number)?;
    let rotation = page.rotation()?;
    if rotation != 0 {
        page.set_rotation(0)?;
    }
    let bounds = page.bounds()?;
    let (width, height) = (bounds.x1 - bounds.x0, bounds.y1 - bounds.y0);
    let dpi = match long_edge {
        Some(target) if width.max(height) * dpi / 72.0 > 2.0 * target => (target * 72.0 / width.max(height)).floor().max(1.0),
        _ => dpi,
    };
    let scale = dpi / 72.0;
    let image = page.to_pixmap(&Matrix::new_scale(scale, scale), &Colorspace::device_rgb(), false, true)?;
    if rotation != 0 {
        page.set_rotation(rotation)?;
    }
    let (w, h, stride) = (image.width() as usize, image.height() as usize, image.stride() as usize);
    let rgb = image.samples().chunks(stride).take(h).flat_map(|row| &row[..w * 3]).copied().collect();
    Ok(Raster { width: w, height: h, page: [width, height], rgb })
}
