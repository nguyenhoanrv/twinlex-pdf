//! The whole run on a PDF with a text layer, on the engine crate of the BabelDOC fork.

use crate::layout;
use anyhow::{Context as _, Result, ensure};
use babeldoc_engine::stages::stages::layout_parser;
use babeldoc_engine::translation::{Answer, AskError, Request};
use babeldoc_engine::{Engine, Fonts, NoHooks, PageBoxes, Settings, mupdf as around};
use mupdf::pdf::PdfDocument;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

pub struct Options {
    pub source: PathBuf,
    pub out: PathBuf,
    /// Source text with placeholders → translation.
    pub translations: HashMap<String, String>,
    pub provider: String,
    /// Writes the document after every stage.
    pub capture: bool,
    /// Finds paragraphs as BabelDOC 0.8.2 does, for documents translated before.
    pub as_before: bool,
    /// Layout boxes of a reference run, used instead of the model.
    pub layouts: Option<PathBuf>,
    pub prepared: Option<PathBuf>,
}

struct Stages {
    out: PathBuf,
    capture: bool,
    began: Instant,
    seconds: serde_json::Map<String, Value>,
}

impl Stages {
    fn done<T: Serialize>(&mut self, name: &str, document: &T) -> Result<()> {
        self.seconds.insert(name.into(), json!((self.began.elapsed().as_secs_f64() * 1e4).round() / 1e4));
        if self.capture {
            std::fs::write(self.out.join(format!("{name}.json")), serde_json::to_vec(document)?)?;
        }
        self.began = Instant::now();
        Ok(())
    }
}

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default())
}

pub fn layout_model() -> PathBuf {
    std::env::var_os("PROBE_LAYOUT_MODEL")
        .map_or_else(|| home().join(".cache/babeldoc/models/doclayout_yolo_docstructbench_imgsz1024.onnx"), PathBuf::from)
}

pub fn run(options: &Options) -> Result<Value> {
    let start = Instant::now();
    std::fs::create_dir_all(&options.out)?;
    let mut stages = Stages { out: options.out.clone(), capture: options.capture, began: start, seconds: serde_json::Map::new() };
    let hooks = NoHooks;

    // Twinlex trims BabelDOC's font families
    let table: Value = serde_json::from_str(include_str!("../fonts.json"))?;
    let fonts = Fonts::load(&table["family"], &table["fonts"], &home().join(".cache/babeldoc/fonts"))?;
    let settings = Settings {
        lang_out: "vi".into(),
        remove_non_formula_lines: true,
        boxes_as_before: options.as_before,
        ..Default::default()
    };
    let engine = Engine::new(fonts, settings);
    stages.done("fonts", &())?;

    let prepared = options.out.join("input.pdf");
    let boxes = match &options.prepared {
        Some(ready) => {
            std::fs::copy(ready, &prepared)?;
            around::Boxes::new()
        }
        None => around::prepare(&options.source, &prepared)?,
    };
    stages.done("prepare", &boxes)?;
    let document = engine.parse(&prepared, &hooks)?;
    stages.done("parser", &document)?;
    let (mut document, is_scan) = engine.detect_scan(document, &hooks)?;
    ensure!(!is_scan, "a pure scan");
    stages.done("scan", &document)?;

    match &options.layouts {
        Some(file) => {
            let mut found: HashMap<usize, PageBoxes> =
                reference_layouts(file)?.into_iter().filter_map(|page| Some((page.index?, page))).collect();
            engine.layout(&mut document, |page| found.remove(&(page as usize)).context("no boxes for a page"), &hooks)?;
        }
        None => {
            let cache = options.out.parent().context("out")?.join("coreml-rust");
            let mut model = layout::Model::load(&layout_model(), &options.provider, &cache)?;
            stages.done("load_layout_model", &())?;
            let pages = PdfDocument::open(prepared.to_str().context("path")?)?;
            let boxes = |page| {
                let (boxes, size) = model.page(&pages, page as i32)?;
                let mediabox = (!boxes.is_empty()).then_some(size.map(f64::from));
                Ok(PageBoxes { index: None, mediabox, boxes: boxes.iter().map(layout::Found::model_box).collect() })
            };
            engine.layout(&mut document, boxes, &hooks)?;
        }
    }
    stages.done("layout", &document)?;
    let buried: usize = document.pages().iter().map(|page| page.case3_candidates().len()).sum();

    let document = engine.paragraphs(document, &prepared, &around::MuPdf, &hooks)?;
    stages.done("paragraph", &document)?;
    let document = engine.styles(document, &hooks)?;
    stages.done("styles", &document)?;

    let (ready, unknown) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let answer = |request: &Request<'_>| -> Result<Answer, AskError> {
        let translate = |text: &str| match options.translations.get(text.trim()) {
            Some(known) => {
                ready.fetch_add(1, Ordering::Relaxed);
                known.clone()
            }
            None => {
                unknown.fetch_add(1, Ordering::Relaxed);
                format!("Bản dịch thử: {text}")
            }
        };
        Ok(Answer::Paragraphs(request.paragraphs.iter().map(|p| translate(p.text)).collect()))
    };
    let translated = engine.translate(document, &answer, &hooks)?;
    stages.done("translation", &translated.document)?;
    std::fs::write(options.out.join("translate_tracking.json"), translated.tracking.to_json())?;
    stages.began = Instant::now();

    let document = engine.typeset(translated.document, &hooks)?;
    stages.done("typesetting", &document)?;
    let full = options.out.join("translated-full-fonts.pdf");
    let written = engine.write(document, &prepared, &full, &hooks)?;
    stages.done("write", &())?;
    around::finish(&full, &options.out.join("translated.pdf"), &boxes, &around::Finish::after(&engine, &written))?;
    stages.done("subset_and_save", &())?;

    Ok(json!({
        "total_s": (start.elapsed().as_secs_f64() * 1e3).round() / 1e3,
        "found": ready.into_inner(), "unknown": unknown.into_inner(), "buried_characters": buried,
        "stages_s": stages.seconds,
    }))
}

/// The answers the Python layout service gave, as `reference/translate.py` saved them.
fn reference_layouts(file: &Path) -> Result<Vec<PageBoxes>> {
    type Box = (Vec<(u8, f64)>, f64, String);
    let pages: Vec<(Option<usize>, Option<[f64; 2]>, Vec<Box>)> = serde_json::from_slice(&std::fs::read(file)?)?;
    Ok(pages
        .into_iter()
        .map(|(index, mediabox, boxes)| PageBoxes {
            index,
            mediabox,
            boxes: boxes
                .into_iter()
                .map(|(edges, conf, class_name)| layout_parser::ModelBox {
                    xyxy: std::array::from_fn(|i| match edges[i] {
                        (32, v) => layout_parser::Coordinate::F32(v as f32),
                        (_, v) => layout_parser::Coordinate::F64(v),
                    }),
                    conf,
                    class_name,
                })
                .collect(),
        })
        .collect())
}
