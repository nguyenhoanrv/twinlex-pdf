//! The whole run on a PDF with a text layer: the same stages in the same order as `run_part` of BabelDOC 0.8.2, without Python.

use crate::{hidden_text, into_writer::typesetting_into_writer, layout, pdf, translation};
use anyhow::{Context as _, Result, anyhow, ensure};
use babeldoc_ir::{ParserIrDocument, ScanDetectionIrDocument, WriterIrDocument};
use babeldoc_parser_core as parser;
use babeldoc_pipeline_stages::font_mapper::{FontMapper, FontMapperAssetsError, font_mapper_with_source_styles_from_verified_asset_paths};
use babeldoc_pipeline_stages::shared::formula_helper::{FormulaPatternMatcher, is_formulas_font};
use babeldoc_pipeline_stages::stages::ocr_classification::{self, OcrMode};
use babeldoc_pipeline_stages::stages::paragraph_finder_inputs::{ParagraphFinderConfig, ParagraphFinderInputs, RandomDebugIdSource};
use babeldoc_pipeline_stages::stages::styles_and_formulas_config::StylesAndFormulasConfig;
use babeldoc_pipeline_stages::stages::{cid_char, layout_parser, paragraph_finder, scan_detection, styles_and_formulas, typesetting};
use babeldoc_pipeline_stages::{NoopCancellation, NoopProgress, StageContext, StageError};
use babeldoc_writer_core as writer;
use mupdf::pdf::PdfDocument;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

pub struct Options {
    pub source: PathBuf,
    pub out: PathBuf,
    /// Source text with placeholders → translation.
    pub translations: HashMap<String, String>,
    pub provider: String,
    /// Writes the document after every stage.
    pub capture: bool,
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

/// BabelDOC's own rule for formula fonts; its settings add no pattern.
#[derive(Debug)]
struct OwnRules;
impl FormulaPatternMatcher for OwnRules {
    fn font(&self, name: &str) -> Result<bool, StageError> {
        is_formulas_font(name, None).map_err(Into::into)
    }
    fn character(&self, _: &str) -> Result<bool, StageError> {
        Ok(false)
    }
    fn has_character_pattern(&self) -> bool {
        false
    }
}

struct ScanRules;
impl scan_detection::ScanConfig for ScanRules {
    fn ocr_mode(&self) -> OcrMode {
        OcrMode::Auto
    }
    fn skip_scanned_detection(&self) -> bool {
        false
    }
}

fn stage_error(error: StageError) -> anyhow::Error {
    anyhow!("{error:?}")
}

fn into_scan_detection(mut doc: ParserIrDocument) -> ScanDetectionIrDocument {
    let pages = std::mem::take(doc.pages_mut())
        .into_iter()
        .map(|mut page| {
            let xobjects = std::mem::take(page.xobjects_mut()).into_iter().map(|v| v.into_scan_detection()).collect();
            let characters = std::mem::take(page.ungrouped_characters_mut())
                .into_iter()
                .map(|v| {
                    let payload = v.payload().clone().into_scan_detection();
                    v.into_scan_detection(payload)
                })
                .collect();
            let curves = std::mem::take(page.curves_mut()).into_iter().map(|v| v.into_scan_detection()).collect();
            let forms = std::mem::take(page.forms_mut()).into_iter().map(|v| v.into_scan_detection()).collect();
            page.into_scan_detection(xobjects, characters, curves, forms)
        })
        .collect();
    doc.into_scan_detection(pages)
}

struct Fonts {
    mapper: Arc<FontMapper>,
    styles: HashMap<String, babeldoc_pipeline_stages::font_mapper::SourceFontStyle>,
    metadata: Vec<(String, writer::FontMetadata)>,
}

fn load_fonts() -> Result<Fonts> {
    let table: Value = serde_json::from_str(include_str!("../fonts.json"))?;
    let folder = home().join(".cache/babeldoc/fonts");
    let known = table["fonts"].as_object().context("fonts.json")?;
    let paths: Value = known.keys().map(|n| (n.clone(), json!(folder.join(n)))).collect::<serde_json::Map<_, _>>().into();
    let sums: Value = known.iter().map(|(n, font)| (n.clone(), font["sha3_256"].clone())).collect::<serde_json::Map<_, _>>().into();
    let loaded = font_mapper_with_source_styles_from_verified_asset_paths(&table["family"], &paths, &sums, None).map_err(|error| match error {
        FontMapperAssetsError::InvalidOrMismatchedAsset(name) | FontMapperAssetsError::InvalidInput(name) => anyhow!("font {name}"),
        FontMapperAssetsError::Font(error) => anyhow!("{error}"),
    })?;
    let metadata = |font: &Value| writer::FontMetadata {
        font_name: font["font_name"].as_str().unwrap_or_default().into(),
        ascent: font["ascent"].as_f64().unwrap_or_default(),
        descent: font["descent"].as_f64().unwrap_or_default(),
        encoding_length: font["encoding_length"].as_i64().unwrap_or_default(),
    };
    let base = table["family"]["base"][0].as_str().context("base font")?;
    // the order of `fonts.json` is that of the font lists
    let mut order: Vec<String> = Vec::new();
    for group in ["normal", "script", "fallback", "base"] {
        for name in table["family"][group].as_array().context("font family")? {
            let name = name.as_str().context("font name")?.to_owned();
            if !order.contains(&name) {
                order.push(name);
            }
        }
    }
    let mut all: Vec<_> = order.into_iter().map(|name| (name.clone(), metadata(&known[&name]))).collect();
    all.push(("base".into(), metadata(&known[base])));
    Ok(Fonts { mapper: loaded.mapper, styles: loaded.source_styles.into_iter().collect(), metadata: all })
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
    let mut stages =
        Stages { out: options.out.clone(), capture: options.capture, began: start, seconds: serde_json::Map::new() };
    let (nobody, silent) = (NoopCancellation, NoopProgress);

    let fonts = load_fonts()?;
    stages.done("fonts", &())?;
    let prepared = options.out.join("input.pdf");
    let boxes = match &options.prepared {
        Some(ready) => {
            std::fs::copy(ready, &prepared)?;
            pdf::Boxes::new()
        }
        None => pdf::prepare(&options.source, &prepared)?,
    };
    stages.done("prepare", &boxes)?;

    let config = parser::Config::default();
    let parsed = parser::catch_parser_unwind(|| parser::parse(&prepared, config)).map_err(|e| anyhow!("{}: {}", e.kind, e.message))?;
    cid_char::check_cid_char(&parsed.document).map_err(stage_error)?;
    stages.done("parser", &parsed.document)?;

    let context = StageContext::new(&nobody, &silent);
    let (mut document, decision) =
        scan_detection::process(into_scan_detection(parsed.document), |_| true, &ScanRules, &context).map_err(stage_error)?;
    ensure!(!decision.hit, "a pure scan");
    stages.done("scan", &document)?;

    let found = match &options.layouts {
        Some(file) => reference_layouts(file)?,
        None => {
            let cache = options.out.parent().context("out")?.join("coreml-rust");
            let mut model = layout::Model::load(&layout_model(), &options.provider, &cache)?;
            stages.done("load_layout_model", &())?;
            let pages = PdfDocument::open(prepared.to_str().context("path")?)?;
            let mut all = Vec::new();
            for index in 0..document.pages().len() {
                let number = document.pages()[index].page_number().0;
                let (boxes, size) = model.page(&pages, number as i32)?;
                all.push(layout_parser::PageResult {
                    index: Some(index),
                    mediabox: (!boxes.is_empty()).then_some(size.map(f64::from)),
                    boxes: boxes.iter().map(layout::Found::model_box).collect(),
                });
            }
            all
        }
    };
    for page in &found {
        layout_parser::apply_model(&mut document, page).map_err(stage_error)?;
    }
    layout_parser::fallback_in_place(&mut document, false, &silent).map_err(stage_error)?;
    stages.done("layout", &document)?;
    let buried: usize = document.pages().iter().map(|page| page.case3_candidates().len()).sum();

    let rules = ParagraphFinderConfig {
        formula_matcher: Some(Arc::new(OwnRules)),
        merge_alternating_line_numbers: Some(true),
        short_line_split_factor: 0.8,
        ..Default::default()
    };
    let mut ids = RandomDebugIdSource;
    let mut inputs = ParagraphFinderInputs { config: &rules, font_mapper: &fonts.mapper, debug_ids: &mut ids };
    let mut context = StageContext::new(&nobody, &silent);
    let document = paragraph_finder::process_with(&mut inputs, document, &mut context).map_err(stage_error)?;
    let mut backend = hidden_text::Backend { source: &prepared, measured: 0 };
    let document = ocr_classification::process(OcrMode::Auto, true, document, &mut backend, &context).map_err(stage_error)?;
    let measured = backend.measured;
    stages.done("paragraph", &document)?;

    let rules = StylesAndFormulasConfig {
        formula_matcher: Some(Arc::new(OwnRules)),
        font_mapper: fonts.mapper.clone(),
        character_pattern_hits: None,
        font_pattern_hits: None,
        skip_formula_offset_calculation: false,
        remove_non_formula_lines: true,
        figure_table_protection_threshold: Some(0.9),
        non_formula_line_iou_threshold: Some(0.9),
    };
    let document = styles_and_formulas::process(&rules, document, &mut context).map_err(stage_error)?;
    stages.done("styles", &document)?;

    let (mut ready, mut unknown) = (0, 0);
    let answer = |text: &str| match options.translations.get(text.trim()) {
        Some(known) => {
            ready += 1;
            known.clone()
        }
        None => {
            unknown += 1;
            format!("Bản dịch thử: {text}")
        }
    };
    let (document, tracked) = translation::translate(document, &fonts.mapper, 5, answer)?;
    stages.done("translation", &document)?;
    std::fs::write(options.out.join("tracking.json"), serde_json::to_vec(&tracked)?)?;
    stages.began = Instant::now();

    let typesetter = typesetting::Typesetting::new("vi", fonts.mapper.clone(), true, fonts.styles.clone());
    let document = typesetter.process_from_translation(document, &mut context).map_err(stage_error)?;
    stages.done("typesetting", &document)?;

    let mut document = typesetting_into_writer(document);
    let translated = options.out.join("translated-full-fonts.pdf");
    write(&mut document, &fonts, &prepared, &translated)?;
    stages.done("write", &())?;
    pdf::finish(&translated, &options.out, &options.out.join("translated.pdf"), &boxes)?;
    stages.done("subset_and_save", &())?;

    Ok(json!({
        "total_s": (start.elapsed().as_secs_f64() * 1e3).round() / 1e3,
        "found": ready, "unknown": unknown, "buried_characters": buried, "pages_measured_for_hidden_text": measured,
        "stages_s": stages.seconds,
    }))
}

fn write(document: &mut WriterIrDocument, fonts: &Fonts, source: &Path, out: &Path) -> Result<()> {
    let faces: Vec<_> = fonts
        .metadata
        .iter()
        .map(|(id, _)| fonts.mapper.font_by_id(id).with_context(|| format!("no font {id}")))
        .collect::<Result<_>>()?;
    let assets: Vec<_> = fonts.metadata.iter().zip(&faces).map(|((id, metadata), face)| writer::FontAsset { id, face, metadata }).collect();
    let attempt = |document: &mut WriterIrDocument, checked: bool| -> Result<()> {
        let mut pdf = writer::PdfDocument::load(source)?;
        let used = writer::used_font_ids(document);
        let installed = writer::add_fonts_with_used_ids_and_debug(&mut pdf, document, &assets, &used, false, |_| Ok(()))?;
        let widths = writer::collect_exact_font_widths(&pdf, document, &installed);
        let mut tracker = writer::FormWriteTracker::default();
        for page in document.pages() {
            let mut options = writer::BuildOptions {
                check_font_exists: checked,
                merge_text_blocks: true,
                font_widths: widths.get(page.page_number()).cloned(),
                ..Default::default()
            };
            if checked {
                options.available = Some(writer::available_fonts_for_writer_page(&pdf, document, page)?);
            }
            let output = writer::build_page_output(document, page, &options)?;
            writer::apply_page_output_with_ir_tracked(&mut pdf, &output, document.page_objects(), &mut tracker)?;
        }
        pdf.save(out)?;
        Ok(())
    };
    attempt(document, false).or_else(|error| {
        log::warn!("writing again with the fonts checked: {error}");
        attempt(document, true)
    })
}

/// The answers the Python layout service gave, as `reference/translate.py` saved them.
fn reference_layouts(file: &Path) -> Result<Vec<layout_parser::PageResult>> {
    type Box = (Vec<(u8, f64)>, f64, String);
    let pages: Vec<(Option<usize>, Option<[f64; 2]>, Vec<Box>)> = serde_json::from_slice(&std::fs::read(file)?)?;
    Ok(pages
        .into_iter()
        .map(|(index, mediabox, boxes)| layout_parser::PageResult {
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
