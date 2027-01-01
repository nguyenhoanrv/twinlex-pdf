//! Which paragraphs are the invisible text of a scan: BabelDOC renders the page with and without its text and compares
//! (`rust_scan_service.py`, `measure_pages`). It asks only for pages with a large background image or hidden characters.

use crate::pdf::{self, Raster};
use anyhow::{Context as _, Result, bail, ensure};
use babeldoc_ir::ParagraphFinderIrDocument;
use babeldoc_pipeline_stages::StageError;
use babeldoc_pipeline_stages::stages::page_render_backend::{PageDiffMetrics, PageRenderBackend, PageRoiMetric, ParagraphPageMeasureRequest};
use babeldoc_writer_core as writer;
use mupdf::pdf::PdfDocument;
use std::path::Path;

pub struct Backend<'a> {
    pub source: &'a Path,
    pub measured: usize,
}

/// The gray BabelDOC computes: it hands OpenCV the channels in the other order, so red and blue trade weights.
fn gray(image: &Raster) -> Vec<u8> {
    image.rgb.chunks(3).map(|p| ((u32::from(p[2]) * 4899 + u32::from(p[1]) * 9617 + u32::from(p[0]) * 1868 + 8192) >> 14) as u8).collect()
}

fn mean(values: impl Iterator<Item = bool>) -> f64 {
    let (mut hits, mut count) = (0usize, 0usize);
    for value in values {
        hits += usize::from(value);
        count += 1;
    }
    if count == 0 { 0.0 } else { hits as f64 / count as f64 }
}

/// The colour behind a paragraph (`_sample_bg_rgb`): the median of the pixels near the most common colour.
fn background(pixels: Vec<[u8; 3]>) -> [u8; 3] {
    let mut counts = std::collections::BTreeMap::new();
    for p in &pixels {
        *counts.entry(p.map(|v| v / 16)).or_insert(0usize) += 1;
    }
    // of equally common colours the first one wins, as with `np.argmax`
    let (mode, _) = counts.iter().rev().max_by_key(|(_, count)| **count).expect("the area is not empty");
    let center = mode.map(|v| f32::from(v) * 16.0 + 8.0);
    let close = |p: &&[u8; 3]| (0..3).map(|i| (f32::from(p[i]) - center[i]).powi(2)).sum::<f32>().sqrt() <= 28.0;
    let mut near: Vec<[u8; 3]> = pixels.iter().filter(close).copied().collect();
    if near.is_empty() {
        near = pixels;
    }
    let colour: [u8; 3] = std::array::from_fn(|i| {
        let mut values: Vec<u8> = near.iter().map(|p| p[i]).collect();
        values.sort_unstable();
        let n = values.len();
        ((f64::from(values[(n - 1) / 2]) + f64::from(values[n / 2])) / 2.0).round_ties_even() as u8
    });
    if colour.iter().all(|v| *v >= 251) { [255; 3] } else { colour }
}

impl Backend<'_> {
    fn measure(&self, request: &ParagraphPageMeasureRequest<'_>, document: &ParagraphFinderIrDocument) -> Result<PageDiffMetrics> {
        let number = request.page.page_number().0;
        let options = writer::BuildOptions { skip_char: true, ..Default::default() };
        let output = writer::build_paragraph_finder_page_output(document, request.page, &options)?;
        let mut changed = writer::PdfDocument::load(self.source)?;
        let mut tracker = writer::FormWriteTracker::default();
        writer::apply_page_output_with_ir_tracked(&mut changed, &output, document.page_objects(), &mut tracker)?;
        let mut bytes = Vec::new();
        changed.save_to(&mut bytes)?;

        let original = PdfDocument::open(self.source.to_str().context("path")?)?;
        if original.load_pdf_page(number as i32)?.rotation()? != 0 {
            bail!("a rotated page is not measured by this probe");
        }
        let before = pdf::render(&original, number as i32, 72.0, None)?;
        let after = pdf::render(&PdfDocument::from_bytes(&bytes)?, number as i32, 72.0, None)?;
        let (w, h) = (before.width, before.height);
        ensure!((after.width, after.height) == (w, h), "the page changed its size");
        let (left, right) = (gray(&before), gray(&after));
        let differs: Vec<bool> = left.iter().zip(&right).map(|(a, b)| a.abs_diff(*b) > 10).collect();
        let (sx, sy, top) = (w as f64 / f64::from(before.page[0]), h as f64 / f64::from(before.page[1]), f64::from(before.page[1]));
        let mut text = vec![false; w * h];
        let mut rois = Vec::new();
        let mut colours = Vec::new();
        for [x0, y0, x1, y1] in &request.para_rois {
            let low = |v: f64, max: usize| v.floor().clamp(0.0, max as f64) as usize;
            let high = |v: f64, max: usize| v.ceil().clamp(0.0, max as f64) as usize;
            let (px0, px1, py0, py1) = (low(x0 * sx, w), high(x1 * sx, w), low((top - y1) * sy, h), high((top - y0) * sy, h));
            if px1 <= px0 || py1 <= py0 {
                rois.push(PageRoiMetric { diff_ratio: 0.0, after_bg_std: 0.0 });
                colours.push(None);
                continue;
            }
            let places: Vec<usize> = (py0..py1).flat_map(|y| (px0..px1).map(move |x| y * w + x)).collect();
            let average = places.iter().map(|&i| f64::from(right[i])).sum::<f64>() / places.len() as f64;
            let variance = places.iter().map(|&i| (f64::from(right[i]) - average).powi(2)).sum::<f64>() / places.len() as f64;
            rois.push(PageRoiMetric { diff_ratio: mean(places.iter().map(|&i| differs[i])), after_bg_std: variance.sqrt() / 255.0 });
            places.iter().for_each(|&i| text[i] = true);
            colours.push(request.sample_bg.then(|| background(places.iter().map(|&i| [after.rgb[i * 3], after.rgb[i * 3 + 1], after.rgb[i * 3 + 2]]).collect())));
        }
        Ok(PageDiffMetrics {
            page_number: number,
            non_text_diff_ratio: mean(differs.iter().zip(&text).filter(|(_, text)| !**text).map(|(d, _)| *d)),
            text_union_diff_ratio: mean(differs.iter().zip(&text).filter(|(_, text)| **text).map(|(d, _)| *d)),
            roi_bg_rgbs: colours,
            rois,
        })
    }
}

impl PageRenderBackend for Backend<'_> {
    type Error = StageError;

    fn measure_paragraph_pages(
        &mut self,
        pages: &[ParagraphPageMeasureRequest<'_>],
        document: &ParagraphFinderIrDocument,
    ) -> Result<Vec<PageDiffMetrics>, StageError> {
        self.measured += pages.len();
        pages.iter().map(|page| self.measure(page, document).map_err(|e| StageError::Failed(e.to_string()))).collect()
    }
}
