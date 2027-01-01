//! The page layout model (DocLayout-YOLO) through ONNX Runtime, and the cut of its boxes at list items (`layout_split.py`).

use crate::pdf::{self, Raster};
use anyhow::{Context as _, Result};
use babeldoc_pipeline_stages::stages::layout_parser::{Coordinate, ModelBox};
use mupdf::TextPageFlags;
use mupdf::pdf::PdfDocument;
use ort::session::Session;
use ort::value::Tensor;
use std::path::Path;

const SIDE: usize = 1024;
const NAMES: [&str; 10] = [
    "title",
    "plain text",
    "abandon",
    "figure",
    "figure_caption",
    "table",
    "table_caption",
    "table_footnote",
    "isolate_formula",
    "formula_caption",
];

/// A box of the model, in points from the top left of the page.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Found {
    pub xyxy: [f32; 4],
    pub conf: f32,
    pub label: &'static str,
}

impl Found {
    pub fn model_box(&self) -> ModelBox {
        ModelBox { xyxy: self.xyxy.map(Coordinate::F32), conf: self.conf.into(), class_name: self.label.into() }
    }
}

pub struct Model(Session);

fn ort_error(error: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("ONNX Runtime: {error}")
}

impl Model {
    /// `provider`: `cpu`, or `coreml` on macOS. `cache` keeps the model Core ML compiled.
    pub fn load(path: &Path, provider: &str, cache: &Path) -> Result<Self> {
        let environment = ort::init().build().map_err(ort_error)?;
        // without this `ort` picks a device by itself: on macOS always Core ML, elsewhere an NPU or GPU that may find other boxes
        let policy = ort::session::builder::AutoDevicePolicy::PreferCPU;
        let mut builder = Session::builder(&environment).and_then(|b| Ok(b.with_auto_device(policy)?)).map_err(ort_error)?;
        builder = match provider {
            #[cfg(target_os = "macos")]
            "coreml" => {
                std::fs::create_dir_all(cache)?;
                let core_ml = ort::ep::CoreML::default().with_model_cache_dir(cache.display()).build().error_on_failure();
                // Core ML takes nearly the whole graph only when the input has a fixed size
                let fixed = builder.with_dimension_override("batch", 1).map_err(ort_error)?;
                let fixed = fixed.with_dimension_override("height", SIDE as i64).map_err(ort_error)?;
                let fixed = fixed.with_dimension_override("width", SIDE as i64).map_err(ort_error)?;
                fixed.with_execution_providers([core_ml]).map_err(ort_error)?
            }
            _ => {
                let _ = cache;
                let threads = std::env::var("PROBE_THREADS").ok().and_then(|n| n.parse().ok());
                match threads {
                    Some(threads) => builder.with_intra_threads(threads).map_err(ort_error)?,
                    None => builder,
                }
            }
        };
        Ok(Self(builder.commit_from_file(path).map_err(ort_error)?))
    }

    pub fn page(&mut self, doc: &PdfDocument, number: i32) -> Result<(Vec<Found>, [f32; 2])> {
        let image = pdf::render(doc, number, 72.0, Some(SIDE as f32))?;
        let mut found = self.detect(&image)?;
        found.sort_by(|a, b| b.conf.total_cmp(&a.conf));
        split_boxes(doc, number, &mut found)?;
        Ok((found, image.page))
    }

    /// Everything the model sees and answers for each page, so that `reference/layout.py` can find where a box comes to differ.
    pub fn inspect(&mut self, source: &Path, out: &Path) -> Result<serde_json::Value> {
        std::fs::create_dir_all(out)?;
        let doc = PdfDocument::open(source.to_str().context("path")?)?;
        let mut pages = Vec::new();
        for number in 0..doc.page_count()? {
            let began = std::time::Instant::now();
            let image = pdf::render(&doc, number, 72.0, Some(SIDE as f32))?;
            let rendered = began.elapsed().as_secs_f64() * 1e3;
            let (input, ..) = input_of(&image);
            let ready = began.elapsed().as_secs_f64() * 1e3;
            let bytes: Vec<u8> = input.iter().map(|v| (v * 255.0).round() as u8).collect();
            let rows = self.infer(input)?;
            let done = began.elapsed().as_secs_f64() * 1e3;
            std::fs::write(out.join(format!("{number}.rgb")), &image.rgb)?;
            std::fs::write(out.join(format!("{number}.input")), bytes)?;
            pages.push(serde_json::json!({
                "width": image.width, "height": image.height, "render_ms": rendered, "input_ms": ready - rendered, "model_ms": done - ready,
                "rows": rows.chunks_exact(6).filter(|row| row[4] > 0.2).collect::<Vec<_>>(),
            }));
        }
        Ok(pages.into())
    }

    fn infer(&mut self, input: Vec<f32>) -> Result<Vec<f32>> {
        let tensor = Tensor::from_array(([1usize, 3, SIDE, SIDE], input)).map_err(ort_error)?;
        let answer = self.0.run(ort::inputs!["images" => tensor]).map_err(ort_error)?;
        Ok(answer[0].try_extract_tensor::<f32>().map_err(ort_error)?.1.to_vec())
    }

    fn detect(&mut self, image: &Raster) -> Result<Vec<Found>> {
        let (w, h) = (image.width as f64, image.height as f64);
        let (input, ratio) = input_of(image);
        let rows = self.infer(input)?;
        let (pad_x, pad_y) = (pad(w * ratio), pad(h * ratio));
        let scale = [w / f64::from(image.page[0]), h / f64::from(image.page[1])];
        Ok(rows
            .chunks_exact(6)
            .filter(|row| row[4] > 0.25)
            .map(|row| {
                let point = |i: usize, pad: f64| ((f64::from(row[i]) - pad) / ratio) as f32 / scale[i % 2] as f32;
                Found {
                    xyxy: [point(0, pad_x), point(1, pad_y), point(2, pad_x), point(3, pad_y)],
                    conf: row[4],
                    label: NAMES[row[5] as usize],
                }
            })
            .collect())
    }
}

/// The page scaled into a square with gray edges, and the scale.
fn input_of(image: &Raster) -> (Vec<f32>, f64) {
    let (w, h) = (image.width as f64, image.height as f64);
    let ratio = (SIDE as f64 / h).min(SIDE as f64 / w);
    let (rw, rh) = ((w * ratio).round_ties_even() as usize, (h * ratio).round_ties_even() as usize);
    let small = resize(&image.rgb, image.width, image.height, rw, rh);
    let (left, top) = ((SIDE - rw) / 2, (SIDE - rh) / 2);
    let mut input = vec![114.0f32 / 255.0; 3 * SIDE * SIDE];
    for (y, row) in small.chunks(rw * 3).enumerate() {
        for (x, pixel) in row.chunks(3).enumerate() {
            for channel in 0..3 {
                // blue, green, red: what BabelDOC feeds the model
                input[channel * SIDE * SIDE + (top + y) * SIDE + left + x] = f32::from(pixel[2 - channel]) / 255.0;
            }
        }
    }
    (input, ratio)
}

fn pad(filled: f64) -> f64 {
    ((SIDE as f64 - filled) / 2.0 - 0.1).round_ties_even()
}

/// OpenCV's bilinear `resize` of 8-bit images, with its fixed-point arithmetic.
pub fn resize(source: &[u8], w: usize, h: usize, to_w: usize, to_h: usize) -> Vec<u8> {
    if cfg!(target_arch = "aarch64") { resize_arm(source, w, h, to_w, to_h) } else { resize_generic(source, w, h, to_w, to_h) }
}

/// OpenCV for ARM goes through KleidiCV, which rounds to 8 bits after the horizontal pass and again after the vertical one.
fn resize_arm(source: &[u8], w: usize, h: usize, to_w: usize, to_h: usize) -> Vec<u8> {
    let places = |from: usize, to: usize| -> Vec<(usize, usize, f64)> {
        (0..to)
            .map(|i| {
                let at = ((i as f64 + 0.5) * (from as f64 / to as f64) - 0.5).clamp(0.0, from as f64 - 1.0);
                (at as usize, (at as usize + 1).min(from - 1), at.fract())
            })
            .collect()
    };
    let mix = |a: u8, b: u8, part: f64| (f64::from(a) + (f64::from(b) - f64::from(a)) * part + 0.5).floor() as u8;
    let (columns, rows) = (places(w, to_w), places(h, to_h));
    let line = |y: usize| -> Vec<u8> {
        let row = &source[y * w * 3..][..w * 3];
        columns.iter().flat_map(|&(a, b, part)| (0..3).map(move |c| mix(row[a * 3 + c], row[b * 3 + c], part))).collect()
    };
    let wide: Vec<Vec<u8>> = (0..h).map(line).collect();
    rows.iter().flat_map(|&(a, b, part)| wide[a].iter().zip(&wide[b]).map(move |(&u, &l)| mix(u, l, part))).collect()
}

fn resize_generic(source: &[u8], w: usize, h: usize, to_w: usize, to_h: usize) -> Vec<u8> {
    let places = |from: usize, to: usize| -> Vec<(usize, usize, i32, i32)> {
        let scale = from as f64 / to as f64;
        (0..to)
            .map(|i| {
                let at = ((i as f64 + 0.5) * scale - 0.5) as f32;
                let (mut first, mut part) = (at.floor() as i64, at - at.floor());
                if first < 0 {
                    (first, part) = (0, 0.0);
                }
                if first >= from as i64 - 1 {
                    (first, part) = (from as i64 - 1, 0.0);
                }
                let weight = |v: f32| (v * 2048.0).round_ties_even() as i32;
                (first as usize, (first as usize + 1).min(from - 1), weight(1.0 - part), weight(part))
            })
            .collect()
    };
    let (columns, rows) = (places(w, to_w), places(h, to_h));
    let mut out = Vec::with_capacity(to_w * to_h * 3);
    let line = |y: usize| -> Vec<i32> {
        let row = &source[y * w * 3..][..w * 3];
        columns
            .iter()
            .flat_map(|&(a, b, wa, wb)| (0..3).map(move |c| i32::from(row[a * 3 + c]) * wa + i32::from(row[b * 3 + c]) * wb))
            .collect()
    };
    let mut kept: Vec<(usize, Vec<i32>)> = Vec::new();
    for &(a, b, wa, wb) in &rows {
        kept.retain(|(y, _)| *y == a || *y == b);
        for y in [a, b] {
            if !kept.iter().any(|(known, _)| *known == y) {
                kept.push((y, line(y)));
            }
        }
        let of = |y: usize| &kept.iter().find(|(known, _)| *known == y).expect("just added").1;
        let (upper, lower) = (of(a), of(b));
        out.extend(upper.iter().zip(lower).map(|(&u, &l)| ((((wa * (u >> 4)) >> 16) + ((wb * (l >> 4)) >> 16) + 2) >> 2).clamp(0, 255) as u8));
    }
    out
}

// ---- layout_split.py ----

const MIN_ITEMS: usize = 3;
const COLUMN_TOLERANCE: f32 = 3.0;
const SAME_AREA: f32 = 0.8;

type Word = ([f32; 4], String);

struct Line {
    edges: [f32; 4],
    words: Vec<(f32, f32, String)>,
}

fn words_of(doc: &PdfDocument, number: i32) -> Result<Vec<Word>> {
    let flags = TextPageFlags::PRESERVE_LIGATURES | TextPageFlags::PRESERVE_WHITESPACE | TextPageFlags::USE_CID_FOR_UNKNOWN_UNICODE;
    let page = doc.load_pdf_page(number)?.to_text_page(flags)?;
    Ok(page.words().into_iter().map(|w| ([w.bounds.x0, w.bounds.y0, w.bounds.x1, w.bounds.y1], w.text)).collect())
}

fn lines_of(mut words: Vec<Word>) -> Vec<Line> {
    words.sort_by(|(a, _), (b, _)| ((a[1] + a[3]) / 2.0).total_cmp(&((b[1] + b[3]) / 2.0)).then(a[0].total_cmp(&b[0])));
    let mut lines: Vec<Line> = Vec::new();
    for (b, text) in words {
        match lines.last_mut().filter(|line| (b[1] + b[3]) / 2.0 <= line.edges[3] - (line.edges[3] - line.edges[1]) / 4.0) {
            Some(line) => {
                let e = line.edges;
                line.edges = [e[0].min(b[0]), e[1].min(b[1]), e[2].max(b[2]), e[3].max(b[3])];
                line.words.push((b[0], b[2], text));
            }
            None => lines.push(Line { edges: b, words: vec![(b[0], b[2], text)] }),
        }
    }
    for line in &mut lines {
        line.words.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    }
    lines
}

/// The number of `12`, `12.`, `(12)`.
fn marker(text: &str) -> Option<u32> {
    let text = text.strip_prefix('(').unwrap_or(text);
    let text = text.strip_suffix(['.', ')']).unwrap_or(text);
    ((1..=3).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok())?
}

fn bare_number(text: &str) -> bool {
    !text.starts_with('(') && !text.ends_with(')') && marker(text).is_some()
}

fn item_starts(lines: &[Line]) -> Vec<usize> {
    let numbered: Vec<(usize, u32, f32)> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.words.len() > 1)
        .filter_map(|(i, line)| Some((i, marker(&line.words[0].2)?, line.words[1].0)))
        .collect();
    numbered
        .chunk_by(|a, b| b.1 == a.1 + 1 && (b.2 - a.2).abs() <= COLUMN_TOLERANCE)
        .filter(|run| run.len() >= MIN_ITEMS)
        .flat_map(|run| run.iter().map(|item| item.0))
        .collect()
}

fn ended_early(above: &Line, line: &Line, right: f32) -> bool {
    let (x0, x1, text) = &line.words[0];
    let lower = text.chars().next().is_some_and(char::is_lowercase);
    !lower && right - above.edges[2] > (x1 - x0) + (above.edges[3] - above.edges[1])
}

fn cuts(label: &str, lines: &[Line], right: f32) -> Vec<usize> {
    if label == "title" {
        let number_first = lines.len() > 1 && lines[0].words.len() == 1 && bare_number(&lines[0].words[0].2);
        return if number_first && !bare_number(&lines[1].words[0].2) { vec![1] } else { vec![] };
    }
    let starts = item_starts(lines);
    let Some(&first) = starts.iter().min() else { return vec![] };
    (1..lines.len()).filter(|i| starts.contains(i) || (*i > first && ended_early(&lines[i - 1], &lines[*i], right))).collect()
}

fn split_box(found: &Found, words: &[Word]) -> Vec<Found> {
    let [left, top, right, bottom] = found.xyxy;
    let inside = |b: &[f32; 4]| {
        let (x, y) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        left <= x && x <= right && top <= y && y <= bottom
    };
    let lines = lines_of(words.iter().filter(|(b, _)| inside(b)).cloned().collect());
    let right = lines.iter().fold(right, |r, line| r.max(line.edges[2]));
    let cuts = cuts(found.label, &lines, right);
    if cuts.is_empty() {
        return vec![];
    }
    let bounds: Vec<usize> = std::iter::once(0).chain(cuts.iter().copied()).chain([lines.len()]).collect();
    let mut edges = vec![top.min(lines[0].edges[1])];
    edges.extend(cuts.iter().map(|&i| (lines[i - 1].edges[3] + lines[i].edges[1]) / 2.0));
    edges.push(bottom.max(lines[lines.len() - 1].edges[3]));
    bounds
        .windows(2)
        .enumerate()
        .map(|(n, range)| {
            let x0 = lines[range[0]..range[1]].iter().fold(f32::INFINITY, |x, line| x.min(line.edges[0])) - 1.0;
            Found { xyxy: [x0, edges[n], right, edges[n + 1]], ..found.clone() }
        })
        .collect()
}

fn same_area(a: &[f32; 4], b: &[f32; 4]) -> bool {
    let overlap = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    let area = |r: &[f32; 4]| (r[2] - r[0]) * (r[3] - r[1]);
    let union = area(a) + area(b) - overlap;
    union > 0.0 && overlap / union >= SAME_AREA
}

fn split_boxes(doc: &PdfDocument, number: i32, found: &mut Vec<Found>) -> Result<()> {
    if doc.load_pdf_page(number)?.rotation()? != 0 {
        return Ok(());
    }
    let words = words_of(doc, number).context("words of the page")?;
    let (mut kept, mut cut) = (Vec::new(), Vec::new());
    for one in found.drain(..) {
        let parts = if matches!(one.label, "plain text" | "title") { split_box(&one, &words) } else { vec![] };
        if parts.is_empty() {
            kept.push(one);
        } else {
            cut.push(one);
            kept.extend(parts);
        }
    }
    kept.retain(|one| !cut.iter().any(|whole| same_area(&one.xyxy, &whole.xyxy)));
    *found = kept;
    Ok(())
}
