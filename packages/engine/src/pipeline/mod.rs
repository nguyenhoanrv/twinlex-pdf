//! One translation, from a PDF to its Vietnamese PDF and the files beside it (docs/translation-runs.md).
//!
//! The steps follow each other on one ordinary thread ([`run`]): count the pages, get what has to be downloaded, make the glossary, load the
//! memory and the user's edits, translate with BabelDOC ([`babeldoc`]), write the results. Model calls run on the threads of the step that
//! makes them.

mod assets;
mod babeldoc;
pub mod calls;
mod fonts;
mod run;
mod run_log;
mod scope;
mod stages;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use crate::blocking::Blocking;
use crate::events::Progress;
use crate::file_errors::check_input;
use crate::gateway::Gateways;
use crate::json::truthy;
use crate::page_text;
use crate::pages::{self, canonical, covered, to_spec};
use crate::runs::Run;
use crate::settings::Settings;
use crate::source_lang;
pub use scope::is_covered;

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
    pub image_mode: &'static str,
    pub pages: Option<String>,
    pub ignore_cache: bool,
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
        dunce::canonicalize(&out).or_else(|_| std::path::absolute(&out)).unwrap_or(out)
    }
}

/// The result of an earlier run in `out_dir`.
pub(crate) fn read_result(out_dir: &Path) -> Option<Value> {
    let result: Value = serde_json::from_str(&std::fs::read_to_string(out_dir.join("result.json")).ok()?).ok()?;
    result.is_object().then_some(result)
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
    check_input(&pdf)?; // before anything is read or paid for
    let text = page_text::read(&pdf)?;
    let selected = pages::parse(options.pages.as_deref(), text.len())?;
    let (lang, how) = source_lang::resolve(options.source_lang, &text, selected.as_ref(), |line| progress.log(line))?;
    progress.log(format!("== Ngôn ngữ nguồn: {} ({how})", source_lang::name(lang)));
    check_not_overwriting(&out_dir, text.len(), options.pages.as_deref())?;

    let mut run = Run::new("translate", Some(out_dir.clone()));
    run.model = Some(settings.model.clone());
    run.review_model = options.review.then(|| settings.review_model.clone());
    let input = run::Input { pdf, out_dir, text, selected, lang };
    let finished = run::run(input, options, settings, gateways, progress, blocking, &mut run);
    let status = match &finished {
        Ok(_) => "ok",
        Err(_) if blocking.cancel.is_cancelled() => "cancelled",
        Err(_) => "error",
    };
    let written = run.write(status).map(drop).and_then(|()| match &finished {
        Ok(resume) => resume.discard(), // the partial work is no longer needed
        Err(_) => Ok(()),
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
