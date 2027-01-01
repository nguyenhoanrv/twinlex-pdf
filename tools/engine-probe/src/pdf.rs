//! What BabelDOC does to the PDF with PyMuPDF around its Rust stages, done with the `mupdf` crate.

use anyhow::{Context as _, Result, bail};
use mupdf::pdf::{PdfDocument, PdfObject, PdfWriteOptions};
use mupdf::{Buffer, Colorspace, Matrix};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_int};
use std::io::Write;
use std::path::Path;

/// Boxes of `/Page` and `/Pages` objects as they were: object number → key → value.
pub type Boxes = BTreeMap<i32, Vec<(&'static str, String)>>;

unsafe extern "C" {
    fn probe_subset_fonts(from: *const c_char, to: *const c_char, garbage: c_int, subset: c_int, object_streams: c_int) -> *const c_char;
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("the path is not UTF-8")
}

fn replace_stream(object: &mut PdfObject, data: &[u8]) -> Result<()> {
    let mut buffer = Buffer::with_capacity(data.len());
    buffer.write_all(data)?;
    Ok(object.write_stream_buffer(&buffer)?)
}

/// `high_level.py`: `fix_null_page_content`, `fix_filter`, `fix_null_xref`, `fix_media_box`, then a plain save.
pub fn prepare(source: &Path, out: &Path) -> Result<Boxes> {
    let mut doc = PdfDocument::open(text(source)?)?;
    for number in 0..doc.page_count()? {
        let page = doc.find_page(number)?;
        if page.is_null()? {
            doc.delete_page(number)?;
            doc.new_page_at(number, mupdf::Size::A4)?;
        }
    }
    for number in 0..doc.page_count()? {
        join_contents(&mut doc, number)?;
    }
    for xref in 1..doc.xref_len()? as i32 {
        let Ok(Some(mut object)) = doc.xref_object(xref) else { continue };
        let shown = object.to_string();
        if shown == "null" {
            object.write_object(&doc.new_array()?)?;
        } else if shown.contains("/ASCII85Decode") || shown.contains("/LZWDecode") {
            if let Ok(data) = doc.xref_stream(xref) {
                replace_stream(&mut object, &data)?;
            }
        } else if shown.contains("/Annots") && object.is_dict()? {
            object.dict_delete("Annots")?;
        }
    }
    let boxes = plain_boxes(&mut doc)?;
    doc.save_with_options(text(out)?, PdfWriteOptions::default())?;
    Ok(boxes)
}

/// The contents of a page become one stream, and its filter is never an indirect object.
fn join_contents(doc: &mut PdfDocument, number: i32) -> Result<()> {
    let mut page = doc.find_page(number)?;
    let Some(contents) = page.get_dict("Contents")? else { return Ok(()) };
    let mut parts = Vec::new();
    if contents.is_array()? {
        for index in 0..contents.len()? as i32 {
            parts.extend(contents.get_array(index)?);
        }
    } else {
        parts.push(contents);
    }
    for part in &mut parts {
        if part.get_dict("Filter")?.is_some_and(|filter| filter.is_indirect().unwrap_or(false)) {
            let data = part.read_stream()?;
            replace_stream(part, &data)?;
        }
    }
    if parts.len() > 1 {
        let joined = parts.iter().map(|part| Ok(part.read_stream()?)).collect::<Result<Vec<_>>>()?.join(&b' ');
        let mut buffer = Buffer::with_capacity(joined.len());
        buffer.write_all(&joined)?;
        let stream = doc.add_stream(&buffer, None, false)?;
        page.dict_put("Contents", stream)?;
    }
    Ok(())
}

fn plain_boxes(doc: &mut PdfDocument) -> Result<Boxes> {
    let mut all = Boxes::new();
    for xref in 1..doc.xref_len()? as i32 {
        let Ok(Some(mut object)) = doc.xref_object(xref) else { continue };
        if !object.is_dict()? {
            continue;
        }
        let kind = object.get_dict("Type")?.and_then(|kind| kind.as_name().ok());
        if !matches!(kind.as_deref(), Some(b"Page" | b"Pages")) {
            continue;
        }
        let mut boxes = Vec::new();
        if let Some(media) = object.get_dict("MediaBox")?.filter(|media| media.len().is_ok_and(|n| n == 4)) {
            boxes.push(("MediaBox", media.to_string()));
            let mut plain = doc.new_array()?;
            plain.array_push(doc.new_int(0)?)?;
            plain.array_push(doc.new_int(0)?)?;
            for index in 2..4 {
                plain.array_push(doc.new_object_from_str(&media.get_array(index)?.context("a side of the page")?.to_string())?)?;
            }
            object.dict_put("MediaBox", plain)?;
        }
        for key in ["CropBox", "BleedBox", "TrimBox", "ArtBox"] {
            if let Some(value) = object.get_dict(key)? {
                boxes.push((key, value.to_string()));
                object.dict_delete(key)?;
            }
        }
        if !boxes.is_empty() {
            all.insert(xref, boxes);
        }
    }
    Ok(all)
}

/// Drops the unused glyphs, puts the page boxes back and saves compressed, as `WriterFileService` does.
pub fn finish(from: &Path, work: &Path, out: &Path, boxes: &Boxes) -> Result<()> {
    let small = work.join("subset.pdf");
    subset_fonts(from, &small, 0, true)?;
    let doc = PdfDocument::open(text(&small)?)?;
    for (xref, values) in boxes {
        let Some(mut object) = doc.xref_object(*xref)? else { continue };
        for (key, value) in values {
            object.dict_put(*key, doc.new_object_from_str(value)?)?;
        }
    }
    let mut options = PdfWriteOptions::default();
    options.set_garbage_level(1).set_compress(true).set_compress_fonts(true);
    doc.save_with_options(text(out)?, options)?;
    Ok(())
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
