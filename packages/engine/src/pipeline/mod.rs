//! One translation, from a PDF to its Vietnamese PDF and the files beside it (docs/translation-runs.md).
//!
//! The steps follow each other on one ordinary thread ([`run`]): count the pages, get what has to be downloaded, make the glossary, load the
//! memory and the user's edits, translate with BabelDOC ([`babeldoc`]), write the results. Model calls run on the threads of the step that
//! makes them.

mod after;
mod append;
mod assets;
mod babeldoc;
mod book;
pub mod calls;
pub(crate) mod fonts;
mod mixed;
mod pictures;
mod rebuild;
mod run;
mod run_log;
mod stages;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use crate::blocking::Blocking;
use crate::events::Progress;
use crate::downloads::{self, OCR_MODELS};
use crate::file_errors::check_input;
use crate::gateway::Gateways;
use crate::image_page;
use crate::image_pages;
use crate::json::truthy;
use crate::out_dir::{RESULT_FILE, read_object};
use crate::page_text;
use crate::pages::{self, canonical, covered, to_spec};
use crate::panics::without_panic;
use crate::runs::Run;
use crate::scan;
use crate::settings::Settings;
use crate::source_lang;
use run::{Input, Tools};

/// What to do with the pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Work {
    /// Translate them, in place of what is in the output folder.
    #[default]
    Translate,
    /// Add those that are not translated yet to the translation that is there. The others are left alone, or translated again.
    Append { retranslate: Option<Retranslate> },
    /// Lay out the translation that is there with the user's edits. Only what the memory does not know is asked of the model.
    Rebuild,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retranslate {
    /// With the sentences of the memory.
    Reuse,
    /// The paragraphs that are only on those pages are asked of the model again.
    Fresh,
}

impl Retranslate {
    pub fn name(self) -> &'static str {
        if self == Self::Fresh { "fresh" } else { "reuse" }
    }
}

impl Work {
    /// Its name in the ledger of runs.
    fn name(self) -> &'static str {
        match self {
            Self::Translate => "translate",
            Self::Append { .. } => "append",
            Self::Rebuild => "rebuild",
        }
    }
}

/// The stage in which pictures are read.
const OCR: &str = "ocr";

/// Whether scans are read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OcrMode {
    /// A PDF whose pages have almost no text is.
    #[default]
    Auto,
    Force,
    Skip,
}

/// What the user asks for.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub pdf: PathBuf,
    /// `None` takes the folder `<name>-vi` beside the PDF.
    pub out: Option<PathBuf>,
    /// A table of terms to use instead of making one.
    pub glossary: Option<PathBuf>,
    /// The table of the document's field, in place of the one that comes with the program.
    pub core: Option<PathBuf>,
    pub review: bool,
    /// `None` finds it out.
    pub source_lang: Option<&'static str>,
    pub ocr: OcrMode,
    /// `auto`, `overlay` or `babeldoc`.
    pub image_mode: &'static str,
    /// What reads image pages and figures.
    pub image_engine: image_page::read::Engine,
    pub pages: Option<String>,
    pub ignore_cache: bool,
    pub work: Work,
    pub toc: bool,
    pub figure_labels: bool,
    pub retouch: bool,
}

impl Options {
    fn source(&self) -> PathBuf {
        dunce::canonicalize(&self.pdf).or_else(|_| std::path::absolute(&self.pdf)).unwrap_or_else(|_| self.pdf.clone())
    }

    /// The folder for everything the run writes.
    pub fn out_dir(&self) -> PathBuf {
        let source = self.source();
        let out = self.out.clone().unwrap_or_else(|| {
            source.with_file_name(format!("{}-vi", source.file_stem().unwrap_or_default().to_string_lossy()))
        });
        let out = std::path::absolute(&out).unwrap_or(out);
        // the folder may be new: its name must not change once it is there
        let new = || Some(dunce::canonicalize(out.parent()?).ok()?.join(out.file_name()?));
        dunce::canonicalize(&out).ok().or_else(new).unwrap_or(out)
    }
}

/// The result of an earlier run in `out_dir`.
pub(crate) fn read_result(out_dir: &Path) -> Option<Value> {
    read_object(&out_dir.join(RESULT_FILE)).map(Value::Object)
}

/// Whether the result is that of a finished translation. An old file without `status` is not good.
pub(crate) fn is_good(result: &Value) -> bool {
    result["status"] == "ok" && result["finished_at"].is_string()
}

/// A translation into a folder with a book that was translated in several parts has to cover all of its pages: it would turn the others back
/// into English.
fn check_not_overwriting(out_dir: &Path, total: usize, spec: Option<&str>) -> anyhow::Result<()> {
    let Some(old) = read_result(out_dir).filter(is_good) else { return Ok(()) };
    let parts = old["segments"].as_array().map_or(0, Vec::len);
    if parts < 2 {
        return Ok(());
    }
    let old_total = old["total_pages"].as_u64().filter(|total| *total > 0).map_or(total, |total| total as usize);
    let there = covered(old["pages"].as_str(), old_total)?;
    let missing: BTreeSet<usize> = there.difference(&covered(spec, total)?).copied().collect();
    if missing.is_empty() {
        return Ok(());
    }
    anyhow::bail!(
        "{} đã có bản dịch của {parts} phần (trang {}); lần dịch này không phủ trang {} nên sẽ làm chúng trở lại tiếng Anh. Dùng --append để \
         dịch thêm trang mới, hoặc đặt --pages phủ mọi trang đã dịch",
        out_dir.display(),
        canonical(&there, total).unwrap_or_else(|| "cả cuốn".into()),
        to_spec(&missing)
    )
}

/// Translates one PDF. It writes `result.json`, or `last-run.json` when it fails over a good translation, and one line in `runs.jsonl`; a PDF
/// that cannot be translated leaves nothing behind. Ends with the event `done`; the event of an error is the caller's.
pub fn translate(
    options: &Options,
    settings: &Settings,
    gateways: &Arc<Gateways>,
    progress: &Progress,
    blocking: &Blocking,
) -> anyhow::Result<()> {
    let (pdf, out_dir) = (options.source(), options.out_dir());
    // a long document takes seconds to read, and the user can stop the run meanwhile
    let (text, selected, lang) = blocking.abandonable({
        let (pdf, out_dir, pages, work, asked) = (pdf.clone(), out_dir.clone(), options.pages.clone(), options.work, options.source_lang);
        move || {
            check_input(&pdf)?; // before anything is read or paid for
            let text = page_text::read(&pdf)?;
            let selected = pages::parse(pages.as_deref(), text.len())?;
            let of_translation = if work == Work::Translate { None } else { Some(book::source_lang(&out_dir, asked)?) };
            anyhow::Ok((text, selected, of_translation))
        }
    })?;
    let lang = if let Some(lang) = lang {
        lang
    } else {
        let read_pictures = |pages: &[usize], others_have_text: bool| {
            let pages = image_pages::to_read_for_language(&pdf, &text, pages, others_have_text)?;
            if pages.is_empty() {
                return Ok(None);
            }
            progress.log("== Nhận ngôn ngữ nguồn: OCR nhanh các trang đầu của bản scan");
            let home = downloads::home()?;
            if !assets::get(&OCR_MODELS, &home, progress, blocking).map_err(|(e, _)| e)?.is_zero() {
                progress.stage(OCR, "Nhận ngôn ngữ của bản scan"); // or the app would go on showing a finished download
            }
            let readers = scan::Readers::new(&home, 1);
            let read = |page| {
                blocking.check()?;
                scan::quick_text(&pdf, page, &readers)
            };
            source_lang::detect_pictures(&pages, read).map(Some)
        };
        let read_pictures = (options.ocr != OcrMode::Skip).then_some(read_pictures);
        let (lang, how) = source_lang::resolve(options.source_lang, &text, selected.as_ref(), |line| progress.log(line), read_pictures)?;
        progress.log(format!("== Ngôn ngữ nguồn: {} ({how})", source_lang::name(lang)));
        check_not_overwriting(&out_dir, text.len(), options.pages.as_deref())?;
        lang
    };

    let mut run = Run::new(options.work.name(), Some(out_dir.clone()));
    run.model = Some(settings.model.clone());
    run.review_model = options.review.then(|| settings.review_model.clone());
    let tools = Tools { options, settings, gateways, progress, blocking };
    let finished = if options.work == Work::Translate {
        run::run(Input { pdf, out_dir, text, selected, lang, part: None }, tools, &mut run).map(Some)
    } else {
        let mut job = book::Job::new(tools, &mut run, pdf, out_dir, text, lang);
        without_panic(|| match options.work {
            Work::Append { retranslate } => job.append(retranslate).map(Some),
            _ => job.rebuild(),
        })
    };
    let status = match &finished {
        Ok(_) => "ok",
        Err(_) if blocking.cancel.is_cancelled() => "cancelled",
        Err(_) => "error",
    };
    let written = run.write(status).map(drop).and_then(|()| match &finished {
        Ok(Some(resume)) => resume.discard(), // the partial work is no longer needed
        Ok(None) | Err(_) => Ok(()),
    });
    if let Err(e) = written {
        progress.log(format!("   cảnh báo: không ghi được sổ lần chạy hoặc dọn phần dở dang: {e}")); // does not spoil a translation
    }
    finished?;
    progress.done(&run.result);
    Ok(())
}

/// A part of `result.json`'s `segments`, which describe the runs a book was translated in. `setup_s` is the time outside the measured steps,
/// which does not grow with the text.
fn segment_of(result: &Value, pages: Option<String>, finished_at: &str) -> Value {
    let usd = |passes: &[&str]| -> Value {
        let costs = passes.iter().map(|pass| &result["usage"][pass]).filter(|usage| truthy(&usage["calls"])).map(|usage| usage["cost_usd"].as_f64());
        costs.sum::<Option<f64>>().map(|sum| crate::json::round(sum, 6)).into()
    };
    let steps = result["timing"].as_object().into_iter().flatten();
    let measured: f64 = steps.filter(|(name, _)| name.ends_with("_s")).filter_map(|(_, seconds)| seconds.as_f64()).sum();
    let elapsed = result["elapsed_s"].as_f64().unwrap_or(0.0);
    serde_json::json!({
        "pages": pages,
        "model": result["model"],
        "finished_at": finished_at,
        "translate_s": crate::json::round(measured, 1),
        "setup_s": crate::json::round((elapsed - measured).max(0.0), 1),
        "glossary_usd": usd(&["glossary"]),
        "translate_usd": usd(&["draft", "review"]),
    })
}

#[cfg(test)]
mod tests;
