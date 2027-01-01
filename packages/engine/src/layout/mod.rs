//! The page layout model (DocLayout-YOLO): what on a page is a title, a paragraph, a figure...
//!
//! It runs on Core ML on macOS and on the processor elsewhere. Core ML compiles the model every time it is loaded (about 5 s), so the compiled
//! one (about 180 MB) is kept in the user's cache. [`Model`] is dropped after the last page: the run then waits minutes for the translation.

pub(crate) mod picture;
pub(crate) mod split;

use std::path::Path;

use anyhow::{Context as _, ensure};
use babeldoc_engine::PageBoxes;
use babeldoc_engine::stages::stages::layout_parser::{Coordinate, ModelBox};
use mupdf::pdf::PdfDocument;
use ort::session::Session;
use ort::value::Tensor;

use crate::blocking::Blocking;
use crate::onnx::{self, OnnxError};
use crate::redact::log;
use picture::SIDE;

/// The classes of the model.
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
const MIN_CONFIDENCE: f32 = 0.25;

/// A box of the model, in points from the top left corner of the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Left, top, right, bottom.
    pub edges: [f32; 4],
    pub confidence: f32,
    pub label: &'static str,
}

pub struct Model(Session);

fn on_processor(model: &Path) -> Result<Session, OnnxError> {
    // the threads sleep between two pages instead of spinning
    let options = onnx::session()?.with_intra_op_spinning(false).map_err(OnnxError::of)?;
    options.with_execution_providers([ort::ep::CPU::default().build()]).map_err(OnnxError::of)?.commit_from_file(model).map_err(OnnxError::of)
}

/// Without a `cache` the model is compiled for this run only.
#[cfg(target_os = "macos")]
fn on_core_ml(model: &Path, cache: Option<&Path>) -> Result<Session, OnnxError> {
    let mut options = onnx::session()?;
    for (dimension, size) in [("batch", 1), ("height", SIDE as i64), ("width", SIDE as i64)] {
        // Core ML takes nearly the whole model only when the input has a fixed size
        options = options.with_dimension_override(dimension, size).map_err(OnnxError::of)?;
    }
    let provider = match cache {
        Some(folder) => ort::ep::CoreML::default().with_model_cache_dir(folder.display()),
        None => ort::ep::CoreML::default(),
    };
    let mut options = options.with_execution_providers([provider.build().error_on_failure()]).map_err(OnnxError::of)?;
    options.commit_from_file(model).map_err(OnnxError::of)
}

/// Core ML with the compiled model kept in `root`. Core ML's own key for it says nothing about the model's content, so there is a folder for
/// each pair of model and ONNX Runtime.
#[cfg(target_os = "macos")]
fn with_cache(model: &Path, root: &Path, blocking: &Blocking) -> anyhow::Result<Session> {
    use std::fs;

    const PREFIX: &str = "engine-";
    let name = model.file_stem().unwrap_or_default().to_string_lossy();
    let folder = root.join(format!("{PREFIX}{name}-onnxruntime-1.{}", ort::MINOR_VERSION));
    let ready = folder.join("ready"); // written last: without it the folder may hold half a model from a killed run
    fs::create_dir_all(root)?;
    let _lock = blocking.finish(crate::downloads::FolderLock::acquire(&root.join(".lock"), &blocking.cancel))?;
    if !ready.is_file() {
        for entry in fs::read_dir(root)?.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with(PREFIX)) {
            fs::remove_dir_all(entry.path())?; // this folder, and those of earlier versions
        }
        fs::create_dir(&folder)?;
    }
    let session = on_core_ml(model, Some(&folder)).inspect_err(|_| drop(fs::remove_dir_all(&folder)))?;
    fs::write(ready, "")?;
    Ok(session)
}

impl Model {
    /// `cache`: where the model that Core ML compiled is kept.
    #[cfg(target_os = "macos")]
    pub fn load(model: &Path, cache: &Path, blocking: &Blocking) -> anyhow::Result<Self> {
        let session = with_cache(model, cache, blocking);
        blocking.check()?;
        let session = session.or_else(|e| {
            log(format!("   không dùng được bộ nhớ đệm Core ML {}: {e:#}", cache.display())); // never a reason to fail a translation
            on_core_ml(model, None)
        });
        Ok(Self(session.or_else(|e| {
            log(format!("   không chạy được Core ML, nhận diện bố cục bằng CPU: {e}"));
            on_processor(model)
        })?))
    }

    #[cfg(not(target_os = "macos"))]
    pub fn load(model: &Path, _cache: &Path, _blocking: &Blocking) -> anyhow::Result<Self> {
        Ok(Self(on_processor(model)?))
    }

    /// The boxes of a page; `page` starts at 0. A box that holds a numbered list is cut at its items.
    pub fn page(&mut self, document: &PdfDocument, page: u32) -> anyhow::Result<PageBoxes> {
        let picture = picture::render(document, page)?;
        let mut found = self.detect(&picture)?;
        found.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
        if let Err(e) = split::split_lists(document, page, &mut found) {
            log(format!("   không tách được danh sách ở trang {}: {e}", page + 1)); // the page translates without it
        }
        let boxes = found.iter().map(|found| ModelBox {
            xyxy: found.edges.map(Coordinate::F32),
            conf: found.confidence.into(),
            class_name: found.label.into(),
        });
        let boxes: Vec<_> = boxes.collect();
        Ok(PageBoxes { index: None, mediabox: (!boxes.is_empty()).then_some(picture.page.map(f64::from)), boxes })
    }

    fn detect(&mut self, picture: &picture::Picture) -> anyhow::Result<Vec<Found>> {
        let (input, fit) = picture.model_input();
        let tensor = Tensor::from_array(([1usize, 3, SIDE, SIDE], input)).map_err(OnnxError::of)?;
        let answer = self.0.run(ort::inputs!["images" => tensor]).map_err(OnnxError::of)?;
        let rows = answer[0].try_extract_tensor::<f32>().map_err(OnnxError::of)?.1;
        let scale = [picture.width as f64 / f64::from(picture.page[0]), picture.height as f64 / f64::from(picture.page[1])];
        let found = rows.as_chunks::<6>().0.iter().filter(|row| row[4] > MIN_CONFIDENCE).map(|row| {
            let point = |i: usize, edge: f64| ((f64::from(row[i]) - edge) / fit.scale) as f32 / scale[i % 2] as f32;
            ensure!(row[5] >= 0.0, "the model found a class below zero");
            Ok(Found {
                edges: [point(0, fit.left), point(1, fit.top), point(2, fit.left), point(3, fit.top)],
                confidence: row[4],
                label: NAMES.get(row[5] as usize).context("the model found a class it does not have")?,
            })
        });
        found.collect()
    }
}
