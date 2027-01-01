//! Command line around the engines. Each run uses one engine, so times and memory of one never include another.

mod engine;
#[cfg(feature = "hayro")]
mod hayro_engine;
#[cfg(feature = "mupdf")]
mod mupdf_engine;
#[cfg(feature = "pdfium")]
mod pdfium_engine;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use image::{Rgba, RgbaImage};
use serde::Serialize;

use engine::open;

const USAGE: &str = "usage:
  pdf-engine-bench bench   <engine> <file.pdf> [scale]
  pdf-engine-bench parallel <engine> <file.pdf> <threads> [scale]                 all pages, wall time
  pdf-engine-bench render  <engine> <file.pdf> <out dir> <scale> <page>...        pages start at 1
  pdf-engine-bench text    <engine> <file.pdf> <page>
  pdf-engine-bench select  <engine> <file.pdf> <page> <x0> <y0> <x1> <y1> [out.png]
  pdf-engine-bench search  <engine> <file.pdf> <needle>
  pdf-engine-bench open    <engine> <file.pdf> [password]
  pdf-engine-bench compare <reference dir> <dir>                                  same PNG names in both";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["bench", name, file] => bench(name, file, 2.0),
        ["bench", name, file, scale] => bench(name, file, scale.parse()?),
        ["parallel", name, file, threads] => parallel(name, file, threads.parse()?, 2.0),
        ["parallel", name, file, threads, scale] => parallel(name, file, threads.parse()?, scale.parse()?),
        ["render", name, file, out, scale, pages @ ..] => render(name, file, Path::new(out), scale.parse()?, pages),
        ["text", name, file, page] => {
            println!("{}", open(name, file, None)?.text(page_index(page)?)?);
            Ok(())
        }
        ["select", name, file, page, x0, y0, x1, y1, rest @ ..] => {
            let drag = [x0.parse()?, y0.parse()?, x1.parse()?, y1.parse()?];
            select(name, file, page_index(page)?, drag, rest.first().copied())
        }
        ["search", name, file, needle] => search(name, file, needle),
        ["open", name, file, rest @ ..] => {
            let mut engine = open(name, file, rest.first().copied())?;
            let image = engine.render(0, 1.0)?;
            println!("{} pages, first page {}x{}", engine.page_count(), image.width(), image.height());
            Ok(())
        }
        ["compare", reference, dir] => compare(Path::new(reference), Path::new(dir)),
        _ => bail!("{USAGE}"),
    }
}

fn page_index(page: &str) -> Result<usize> {
    page.parse::<usize>()?.checked_sub(1).context("pages start at 1")
}

/// Highest resident memory seen while it lives.
struct PeakMemory {
    peak: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl PeakMemory {
    fn start() -> Self {
        let (peak, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let thread = std::thread::spawn({
            let (peak, stop) = (peak.clone(), stop.clone());
            move || {
                while !stop.load(Ordering::Relaxed) {
                    if let Some(m) = memory_stats::memory_stats() {
                        peak.fetch_max(m.physical_mem, Ordering::Relaxed);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        });
        Self { peak, stop, thread }
    }

    fn finish_mb(self) -> f64 {
        self.stop.store(true, Ordering::Relaxed);
        // The sampler cannot panic; a lost sample would only lower the peak.
        let _ = self.thread.join();
        self.peak.load(Ordering::Relaxed) as f64 / 1e6
    }
}

#[derive(Serialize)]
struct Report {
    engine: String,
    file: String,
    pages: usize,
    scale: f32,
    open_ms: f64,
    render_p50_ms: f64,
    render_p95_ms: f64,
    render_max_ms: f64,
    slowest_page: usize,
    text_p50_ms: f64,
    text_p95_ms: f64,
    text_chars: usize,
    peak_mb: f64,
    failed_pages: Vec<usize>,
    /// Sorted, to pool the pages of several files.
    render_ms: Vec<f64>,
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let at = ((sorted.len() as f64 * p).ceil() as usize).clamp(1, sorted.len().max(1)) - 1;
    sorted.get(at).copied().unwrap_or(0.0)
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let start = Instant::now();
    let value = f();
    (value, start.elapsed().as_secs_f64() * 1e3)
}

fn bench(name: &str, file: &str, scale: f32) -> Result<()> {
    let memory = PeakMemory::start();
    let (engine, open_ms) = timed(|| open(name, file, None));
    let mut engine = engine?;
    let pages = engine.page_count();
    let (mut renders, mut texts, mut failed, mut chars) = (Vec::new(), Vec::new(), Vec::new(), 0);
    let mut slowest = (0.0, 0);
    for page in 0..pages {
        let (image, ms) = timed(|| engine.render(page, scale));
        if let Err(e) = image {
            eprintln!("page {}: {e}", page + 1);
            failed.push(page + 1);
            continue;
        }
        if ms > slowest.0 {
            slowest = (ms, page + 1);
        }
        renders.push(ms);
    }
    let peak_mb = memory.finish_mb();
    for page in 0..pages {
        let (text, ms) = timed(|| engine.text(page));
        chars += text?.chars().count();
        texts.push(ms);
    }
    renders.sort_by(f64::total_cmp);
    texts.sort_by(f64::total_cmp);
    let report = Report {
        engine: name.into(),
        file: Path::new(file).file_name().unwrap_or_default().to_string_lossy().into(),
        pages,
        scale,
        open_ms,
        render_p50_ms: percentile(&renders, 0.5),
        render_p95_ms: percentile(&renders, 0.95),
        render_max_ms: slowest.0,
        slowest_page: slowest.1,
        text_p50_ms: percentile(&texts, 0.5),
        text_p95_ms: percentile(&texts, 0.95),
        text_chars: chars,
        peak_mb,
        failed_pages: failed,
        render_ms: renders,
    };
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}

/// Wall time to render every page when `threads` threads take the next page in turn, each with its own copy of the document.
fn parallel(name: &str, file: &str, threads: usize, scale: f32) -> Result<()> {
    let pages = open(name, file, None)?.page_count();
    let next = AtomicUsize::new(0);
    let start = Instant::now();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| -> Result<()> {
                    let mut engine = open(name, file, None)?;
                    loop {
                        let page = next.fetch_add(1, Ordering::Relaxed);
                        if page >= pages {
                            return Ok(());
                        }
                        engine.render(page, scale)?;
                    }
                })
            })
            .collect();
        workers.into_iter().try_for_each(|w| w.join().map_err(|_| anyhow::anyhow!("a render thread panicked"))?)
    })?;
    let ms = start.elapsed().as_secs_f64() * 1e3;
    println!("{name} {threads} threads: {ms:.0} ms, {:.2} ms per page", ms / pages as f64);
    Ok(())
}

fn render(name: &str, file: &str, out: &Path, scale: f32, pages: &[&str]) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let mut engine = open(name, file, None)?;
    for page in pages {
        engine.render(page_index(page)?, scale)?.save(out.join(format!("{page}.png")))?;
    }
    Ok(())
}

fn select(name: &str, file: &str, page: usize, [x0, y0, x1, y1]: [f32; 4], out: Option<&str>) -> Result<()> {
    let mut engine = open(name, file, None)?;
    let selection = engine.select(page, (x0, y0), (x1, y1))?;
    println!("{}", selection.text);
    eprintln!("{} rects", selection.rects.len());
    if let Some(out) = out {
        const SCALE: f32 = 2.0;
        let mut image = engine.render(page, SCALE)?;
        for r in &selection.rects {
            tint(&mut image, r.map(|v| (v * SCALE).max(0.0) as u32));
        }
        image.save(out)?;
    }
    Ok(())
}

fn tint(image: &mut RgbaImage, [x0, y0, x1, y1]: [u32; 4]) {
    for y in y0..y1.min(image.height()) {
        for x in x0..x1.min(image.width()) {
            let Rgba([r, g, b, a]) = *image.get_pixel(x, y);
            image.put_pixel(x, y, Rgba([r / 2 + 30, g / 2 + 60, b / 2 + 127, a]));
        }
    }
}

fn search(name: &str, file: &str, needle: &str) -> Result<()> {
    let mut engine = open(name, file, None)?;
    let (mut hits, mut pages) = (0, 0);
    let start = Instant::now();
    for page in 0..engine.page_count() {
        let found = engine.search(page, needle)?.len();
        hits += found;
        pages += usize::from(found > 0);
    }
    println!("{hits} rects on {pages} pages in {:.0} ms", start.elapsed().as_secs_f64() * 1e3);
    Ok(())
}

/// Similarity of every page to the reference, worst first. The score only says which pages to look at.
fn compare(reference: &Path, dir: &Path) -> Result<()> {
    let mut scores = Vec::new();
    for entry in std::fs::read_dir(reference)? {
        let name = entry?.file_name();
        let (a, b) = (image::open(reference.join(&name))?.into_rgb8(), image::open(dir.join(&name))?.into_rgb8());
        ensure!(
            a.width().abs_diff(b.width()) <= 2 && a.height().abs_diff(b.height()) <= 2,
            "{name:?}: page size {:?} against {:?}",
            a.dimensions(),
            b.dimensions()
        );
        // Engines round the page size differently by a pixel.
        let (w, h) = (a.width().min(b.width()), a.height().min(b.height()));
        let crop = |i: &image::RgbImage| image::imageops::crop_imm(i, 0, 0, w, h).to_image();
        let result = image_compare::rgb_hybrid_compare(&crop(&a), &crop(&b))?;
        scores.push((result.score, name.to_string_lossy().into_owned()));
    }
    scores.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (score, name) in scores {
        println!("{score:.4} {name}");
    }
    Ok(())
}
