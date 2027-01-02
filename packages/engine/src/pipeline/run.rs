//! The steps of one run, and the files it leaves.
//!
//! The translation that is there stays as it is until the new one is complete: everything is made in a folder of its own inside the output
//! folder, and put in place in the last step, which a cancellation no longer stops.

use std::collections::BTreeSet;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use chrono::{DateTime, Local};
use mupdf::MetadataName;
use serde_json::{Value, json};

use super::babeldoc::{Pass, Translated};
use super::calls::Models;
use super::pictures::Pictures;
use super::run_log::RunLog;
use super::stages::{Stages, TRANSLATE, finishing};
use super::{Options, assets, fonts, is_good, read_result, segment_of};
use crate::ai_mark::mark_file;
use crate::blocking::Blocking;
use crate::bundled_assets::copy_babeldoc_assets;
use crate::downloads::{self, JAPANESE_FONTS, LAYOUT_MODEL, Package};
use crate::edits::{self, Overrides, USER_GLOSSARY_FILE};
use crate::events::Progress;
use crate::file_errors::{code_of, open_pdf};
use crate::files::{remove_if_there, write_atomic};
use crate::gateway::Gateways;
use crate::glossary::document::{clean_page, split_references};
use crate::glossary::table::{Terms, add_terms, for_babeldoc};
use crate::glossary::{self, GlossaryError, fingerprint, is_reusable, rows_for_requests, sha256_hex, sha256_of};
use crate::install;
use crate::json::{indented, round};
use crate::llm::LlmError;
use crate::memory::Memory;
use crate::merge::Merger;
use crate::former_paragraphs::FormerParagraphs;
use crate::page_text::count_chars;
use crate::out_dir::read_map;
use crate::pages::{canonical, to_spec};
use crate::out_dir::RESULT_FILE;
use crate::paragraphs::{self, Generator, drawn_records};
use crate::redact::redact;
use crate::replace::{Replacement, replace_all};
use crate::resume::Resume;
use crate::runs::{self, Run};
use crate::settings::Settings;
use crate::source_lang::{ENGLISH, JAPANESE, core_table};
use crate::splice::light_copy;
use crate::text::{one_line, squeeze};
use crate::translator::{Former, Setup, Translator};

pub(super) const MEMORY_FILE: &str = "translations.json";
/// The memory while the run goes; it takes the name of the old one at the end.
pub(super) const NEW_MEMORY_FILE: &str = ".translations.new.json";
pub(super) const REVIEW_FILE: &str = "review.jsonl";
const WORK_FOLDER: &str = ".map-work";

/// The document of a run.
pub struct Input {
    pub pdf: PathBuf,
    pub out_dir: PathBuf,
    /// The text of every page.
    pub text: Vec<String>,
    /// The pages to translate, from 0; `None` takes them all.
    pub selected: Option<BTreeSet<usize>>,
    pub lang: &'static str,
    pub part: Option<Part>,
}

/// For a run that makes a part of a translation that is there already. Its `out_dir` is a folder beside that of the translation, with copies
/// of the memory and the user's edits; the caller then joins the two.
pub struct Part {
    /// The folder of the translation.
    pub home: PathBuf,
    /// Its table of terms.
    pub table: PathBuf,
    /// Pages are added, or translated again, and not only laid out with the user's edits.
    pub is_append: bool,
    /// Those that were not translated before: their terms join the table.
    pub new_pages: BTreeSet<usize>,
    /// Only the selected pages of this run's PDF are used, so the others may stay empty.
    pub is_spliced: bool,
}

/// What every run works with.
#[derive(Clone, Copy)]
pub struct Tools<'a> {
    pub options: &'a Options,
    pub settings: &'a Settings,
    pub gateways: &'a Arc<Gateways>,
    pub progress: &'a Progress,
    pub blocking: &'a Blocking,
}

/// A run in progress.
pub(super) struct Job<'a> {
    pub(super) input: Input,
    pub(super) options: &'a Options,
    pub(super) settings: &'a Settings,
    pub(super) progress: &'a Progress,
    pub(super) blocking: &'a Blocking,
    pub(super) run: &'a mut Run,
    models: Models,
    resume: Arc<Resume>,
    generator: Generator,
    run_log: RunLog,
    /// The PDF's name without its ending.
    pub(super) name: String,
    /// The table of the document's field, as CSV.
    core: String,
    pub(super) home: PathBuf,
    clock: Instant,
    /// When the translation began.
    translating: Instant,
    started_at: DateTime<Local>,
    pub(super) pictures: Pictures,
}

/// A folder that is gone when the run ends, however it ends.
pub(super) struct WorkFolder(PathBuf);

impl WorkFolder {
    pub(super) fn new(path: PathBuf) -> io::Result<Self> {
        let _ = std::fs::remove_dir_all(&path); // left by a killed run
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the translation works with besides the models.
pub(super) struct Prepared {
    pub(super) glossary: PathBuf,
    memory: Arc<Memory>,
    pub(super) overrides: Overrides,
    user_terms: Terms,
    replay: bool,
}

/// Runs all steps, and returns the partial work for the caller to delete. `run` has the result and the costs, also when it fails.
pub fn run(input: Input, tools: Tools<'_>, run: &mut Run) -> anyhow::Result<Arc<Resume>> {
    run_steps(input, tools, run, |job| job.steps())
}

/// What `work` returns. A panic in it is an error like any other, so that the money spent is counted and the finished part is kept.
pub(super) fn without_panic<T>(work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let text = panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied());
        Err(anyhow::anyhow!("lỗi bên trong chương trình: {}", text.unwrap_or("không rõ")))
    })
}

pub(super) fn run_steps(
    input: Input,
    Tools { options, settings, gateways, progress, blocking }: Tools<'_>,
    run: &mut Run,
    steps: impl FnOnce(Job<'_>) -> anyhow::Result<()>,
) -> anyhow::Result<Arc<Resume>> {
    let clock = Instant::now();
    std::fs::create_dir_all(&input.out_dir)?;
    run.started = true;
    run.result = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "status": "error",
        "input": input.pdf.to_string_lossy(),
        "out_dir": input.out_dir.to_string_lossy(),
        "pages": options.pages,
        "model": settings.model,
        "review_model": run.review_model,
        "qps": settings.qps,
        "workers": settings.workers,
        "source_lang": input.lang,
        "run_id": run.run_id,
        "run_ids": [run.run_id],
        "total_pages": input.text.len(),
        "image_mode": options.image_mode,
        "timing": {},
    });
    let run_log = RunLog::open(&input.out_dir.join("run.log"))?;
    let out_dir = input.out_dir.clone();

    let all = (0..input.text.len()).collect();
    let pages = input.selected.as_ref().unwrap_or(&all);
    let counts = count_chars(&input.text);
    (run.pages, run.page_count) = (to_spec(pages), pages.len() as u64);
    run.chars = pages.iter().map(|page| counts[*page] as u64).sum();

    let translation = input.part.as_ref().map_or(&out_dir, |part| &part.home).clone();
    let generator = Generator::of_translation(&translation);
    let made = (|| {
        let models = Models::new(settings, gateways, blocking)?;
        let core = options.core.as_ref().map_or_else(|| Ok(core_table(input.lang).to_owned()), std::fs::read_to_string)?;
        let resume = Resume::new(&translation, resume_fingerprint(&input, options, settings, &core, generator)?);
        anyhow::Ok((models, core, resume))
    })();
    let (finished, resume, models) = match made {
        Err(e) => (Err(e), None, None),
        Ok((models, core, resume)) => {
            let (resume, spent) = (Arc::new(resume), models.clone());
            progress.set_cost_source(move || spent.cost());
            let name = input.pdf.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let (kept, used, started_at) = (resume.clone(), models.clone(), Local::now());
            let home = downloads::home();
            let finished = home.map_err(Into::into).and_then(|home| {
                #[rustfmt::skip]
                let job = Job {
                    input, options, settings, progress, blocking, run, models, resume, generator, run_log, name, core, home, clock, started_at,
                    translating: clock,
                    pictures: Pictures::default(),
                };
                without_panic(|| steps(job))
            });
            (finished, Some(kept), Some(used))
        }
    };
    let result = &mut run.result;
    if let Some(models) = &models {
        run.usage = models.usage();
        if finished.is_err() {
            set_costs(result, &run.usage); // a failed run has spent money too
        }
    }
    let log = |message: String| progress.log(message);
    match &finished {
        Ok(()) => {} // its result is in place with the other files
        Err(_) if blocking.cancel.is_cancelled() => result["status"] = "cancelled".into(),
        Err(error) => {
            result["status"] = "error".into(); // the files of a finished translation may not have got in place
            result["error"] = redact(&format!("{error:#}")).into();
            if let Some(code) = code_of(error.as_ref()) {
                if let (true, Some(resume)) = (error.is::<LlmError>(), &resume) {
                    resume.stop(&code); // a problem with a file says nothing about the model
                }
                result["error_code"] = code.into();
            }
        }
    }
    if let Err(e) = remove_if_there(&out_dir.join(NEW_MEMORY_FILE)) {
        log(format!("   cảnh báo: không xóa được {NEW_MEMORY_FILE}: {e}"));
    }
    if let Some(Err(e)) = resume.as_ref().map(|resume| resume.save(true)) {
        log(format!("   cảnh báo: không ghi được phần dở dang: {e}"));
    }
    if finished.is_err() {
        result["elapsed_s"] = elapsed(clock, run.download_s).into();
        result["finished_at"] = runs::now().into();
        // it must not hide the good translation that is there
        let hides = read_result(&out_dir).is_some_and(|old| is_good(&old) && has_outputs(&old));
        if let Err(e) = write_atomic(&out_dir.join(if hides { "last-run.json" } else { RESULT_FILE }), &indented(result, 2)) {
            log(format!("   cảnh báo: không ghi được kết quả của lần chạy hỏng: {e}")); // why the run ended says more
        }
    }
    finished?;
    if let Err(e) = prune_review_log(&out_dir, &run.run_id) {
        log(format!("   cảnh báo: không dọn được nhật ký soát cũ: {e}")); // the app only reads the lines of the run
    }
    resume.ok_or_else(|| anyhow::anyhow!("no partial work"))
}

/// Everything that changes the translation of a paragraph, or the terms of a part of the text: only partial work with the same fingerprint is
/// used again.
fn resume_fingerprint(input: &Input, options: &Options, settings: &Settings, core: &str, generator: Generator) -> io::Result<Value> {
    let hash = |path: Option<&Path>| path.filter(|path| path.is_file()).map(sha256_of).transpose();
    let (given, book) = match &input.part {
        Some(part) => (part.new_pages.is_empty().then_some(&*part.table), part.is_append.then_some(&*part.table)),
        None => (options.glossary.as_deref(), None),
    };
    let mut fingerprint = json!({
        "pdf_sha256": sha256_of(&input.pdf)?,
        "pages": input.selected.as_ref().map(to_spec),
        "core_sha256": sha256_hex(core.as_bytes()),
        "glossary_sha256": hash(given)?,
        "book_glossary_sha256": hash(book)?,
        "user_glossary_sha256": hash(Some(&input.out_dir.join(USER_GLOSSARY_FILE)))?,
        "model": settings.model,
        "review_model": options.review.then_some(&settings.review_model),
        "glossary_model": settings.glossary_model,
        "review": options.review,
        "version": if generator == Generator::Engine { generator.text() } else { glossary::VERSION.to_owned() },
    });
    if input.lang != ENGLISH {
        fingerprint["source_lang"] = input.lang.into(); // partial work without it is of English documents
    }
    Ok(fingerprint)
}

/// Whole seconds, without the downloads.
pub(super) fn elapsed(clock: Instant, download_s: f64) -> u64 {
    round((clock.elapsed().as_secs_f64() - download_s).max(0.0), 0) as u64
}

fn set_costs(result: &mut Value, usage: &[(&'static str, crate::llm::Usage)]) {
    let usages = || usage.iter().map(|(_, usage)| usage);
    result["usage"] = usage.iter().map(|(pass, usage)| ((*pass).to_owned(), usage.to_json())).collect::<serde_json::Map<_, _>>().into();
    result["cost_usd"] = runs::cost(usages());
    result["billing"] = runs::billing(usages()).name().into();
}

pub(super) fn has_outputs(result: &Value) -> bool {
    result["outputs"].as_array().into_iter().flatten().any(|path| path.as_str().is_some_and(|path| Path::new(path).is_file()))
}

/// Keeps the lines of `review.jsonl` that belong to this run. Only once the new translation is complete: before that the old one counts.
pub(super) fn prune_review_log(out_dir: &Path, run_id: &str) -> io::Result<()> {
    let path = out_dir.join(REVIEW_FILE);
    let text = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        text => text?,
    };
    let is_kept = |line: &&str| serde_json::from_str::<Value>(line).is_ok_and(|line| line["run_id"] == run_id);
    write_atomic(&path, &text.lines().filter(is_kept).map(|line| format!("{line}\n")).collect::<String>())
}

/// Whether the translations of the finished translation in `out_dir` were made with `glossary`, the table in use, whose content has this hash.
pub(super) fn is_made_with(memory: &Memory, glossary: &Path, hash: &str, out_dir: &Path) -> bool {
    if let Some(made_with) = &memory.glossary {
        return made_with == hash;
    }
    // the Python core does not note it: the result then has to name this table, and the memory must not be older
    let result = read_result(out_dir).filter(is_good);
    let Some(named) = result.as_ref().and_then(|result| result["glossary"].as_str()).map(Path::new) else { return false };
    let is_own = glossary.parent() == Some(out_dir) && named.file_name() == glossary.file_name(); // the folder may have been moved
    let changed = |path: &Path| path.metadata().and_then(|found| found.modified());
    let is_newer = || matches!((changed(glossary), changed(&out_dir.join(MEMORY_FILE))), (Ok(table), Ok(memory)) if table <= memory);
    (is_own || named == glossary) && is_newer()
}

/// The list of references of a Japanese document without blanks, to know its entries by: nobody translates those.
fn reference_region(pages: &[String]) -> String {
    let pages: Vec<String> = pages.iter().map(|page| clean_page(page)).collect();
    squeeze(&split_references(&pages, JAPANESE).1)
}

impl Job<'_> {
    pub(super) fn log(&self, message: impl std::fmt::Display) {
        let message = message.to_string();
        self.run_log.add(&message);
        self.progress.log(message);
    }

    pub(super) fn time(&mut self, step: &str, since: Instant) {
        self.run.result["timing"][step] = round(since.elapsed().as_secs_f64(), 1).into();
    }

    fn steps(mut self) -> anyhow::Result<()> {
        let bundled = install::bundle().map(|bundle| bundle.babeldoc()).filter(|folder| folder.is_dir());
        let cache = self.home.join(".cache/babeldoc");
        self.blocking.finish(copy_babeldoc_assets(bundled.as_deref(), &cache, &self.blocking.cancel))?;
        self.open_partial_work()?;
        let work = WorkFolder::new(self.input.out_dir.join(WORK_FOLDER))?;
        self.read_pictures(&work.0)?;
        self.blocking.check()?;
        let with_japanese = self.get_downloads()?; // the last of them, and still before the first paid call
        let glossary = self.make_glossary()?;
        self.blocking.check()?;
        let prepared = self.load_memory(glossary)?;

        self.translating = Instant::now();
        let (translated, translator) = self.translate(&prepared, &work.0, with_japanese)?;
        let has_text_pages = self.has_text_pages();
        let contents = if self.options.toc && has_text_pages { self.contents_pages(&prepared, &translator, &translated)? } else { Vec::new() };
        if self.options.figure_labels && self.has_own_text() {
            self.figures(&prepared, &translator, &translated)?;
        }
        if !self.pictures.pages.is_empty() {
            self.redraw_image_pages(&prepared, &translator, &translated)?;
            self.time("translate_s", self.translating);
        }
        // no step after this one asks a model: a translation with gaps is not a finished one, and the next run fills them
        if let Some(error) = translator.failure() {
            return Err(error.into());
        }
        let records = self.paragraphs(&prepared, &translated, contents, &translator)?;
        self.blocking.check()?; // the last time: from here on the new translation takes the place of the old one
        self.put_in_place(&prepared, &translated, records, &translator, &work.0)
    }

    fn open_partial_work(&self) -> anyhow::Result<()> {
        let reused = self.resume.open(self.options.ignore_cache)?;
        if reused > 0 {
            self.log(format!("== Dùng lại {reused} đoạn đã dịch của lần chạy trước bị lỗi hoặc hủy"));
        }
        let earlier = self.resume.earlier_models();
        if !earlier.is_empty() {
            self.log(format!("   phần đó dịch bằng {}; phần còn thiếu dịch bằng {}", earlier.join(", "), self.settings.model));
        }
        Ok(())
    }

    pub(super) fn get(&mut self, package: &Package) -> anyhow::Result<()> {
        let (done, took) = match assets::get(package, &self.home, self.progress, self.blocking) {
            Ok(took) => (Ok(()), took),
            Err((e, took)) => (Err(e), took),
        };
        self.run.download_s += took.as_secs_f64();
        done.map_err(Into::into)
    }

    /// Returns whether the Japanese fonts are used.
    fn get_downloads(&mut self) -> anyhow::Result<bool> {
        if !self.resume.earlier_models().is_empty() {
            self.run.result["models"] = self.resume.all_models().into();
        }
        let selected = self.text_pages();
        if selected.as_ref().is_some_and(BTreeSet::is_empty) {
            return Ok(false); // no page goes through BabelDOC
        }
        self.get(&LAYOUT_MODEL)?;
        let is_selected = |page: usize| selected.as_ref().is_none_or(|selected| selected.contains(&page));
        let pages = self.input.text.iter().enumerate().filter(|(page, _)| is_selected(*page)).map(|(_, text)| text);
        // fonts that are there are used, so they must be intact even when this document does not need them
        let with_japanese = fonts::japanese_are_there(&self.home) || fonts::needs_japanese(self.input.lang, pages);
        if with_japanese {
            self.get(&JAPANESE_FONTS)?;
        }
        Ok(with_japanese)
    }

    /// The glossary to use: the user's, the one of an earlier run, or a new one, which the model reviews even with the review off: a wrong
    /// term would be wrong in the whole document.
    fn make_glossary(&mut self) -> anyhow::Result<PathBuf> {
        let part = self.input.part.as_ref();
        let of_book = part.filter(|part| part.new_pages.is_empty()).map(|part| self.copy_table(&part.table)).transpose()?;
        if let Some(given) = of_book.as_ref().or(self.options.glossary.as_ref().filter(|_| part.is_none())) {
            for_babeldoc(given).map_err(|e| anyhow::Error::from(e).context(format!("không đọc được bảng thuật ngữ {}", given.display())))?;
            self.run.result["glossary"] = given.to_string_lossy().into();
            return Ok(given.clone());
        }
        let since = Instant::now();
        let path = self.input.out_dir.join(format!("{}.glossary.csv", self.name));
        let model = &self.settings.glossary_model;
        let new_pages = part.map(|part| &part.new_pages);
        let spec = new_pages.map(to_spec).or_else(|| self.options.pages.clone());
        let fingerprint = fingerprint(&sha256_of(&self.input.pdf)?, spec.as_deref(), &self.core, model, true, self.input.lang);
        self.run.result["glossary_report"] = glossary::report_path(&path).to_string_lossy().into();
        if !self.options.ignore_cache && part.is_none() && is_reusable(&path, &fingerprint, &self.resume.earlier_models()) {
            self.log(format!(
                "== Lượt 0: dùng lại bảng thuật ngữ {} (cùng PDF, trang, bảng ngành, model và phiên bản)",
                path.display()
            ));
            self.run.result["glossary_reused"] = true.into();
        } else {
            self.progress.stage("glossary", "Rút và soát bảng thuật ngữ");
            self.log(format!("== Lượt 0: rút và soát bảng thuật ngữ (model: {model}) -> {}", path.display()));
            let (run_log, progress) = (&self.run_log, self.progress);
            let log = |message: String| {
                run_log.add(&message);
                progress.log(message);
            };
            let job = glossary::Job {
                pdf: &self.input.pdf,
                pages: &self.input.text,
                selected: new_pages.or(self.input.selected.as_ref()),
                core: &self.core,
                out: &path,
                model: &self.models.glossary,
                workers: self.settings.workers,
                review: true,
                source_lang: self.input.lang,
                resume: Some(&self.resume),
                fingerprint,
                log: &log,
                progress: &|done, total| progress.units("glossary", done, total),
            };
            let usage = job.run().map_err(GlossaryError::cause)?;
            self.run.result["glossary_usage"] = usage.to_json();
            if let Some(part) = part {
                add_terms(&part.table, &path, &path)?;
            }
        }
        self.time("glossary_s", since);
        self.run.result["glossary"] = path.to_string_lossy().into();
        Ok(path)
    }

    /// A copy of the book's table and its report in the folder of this run.
    fn copy_table(&self, table: &Path) -> anyhow::Result<PathBuf> {
        let copy = self.input.out_dir.join(table.file_name().unwrap_or_default());
        std::fs::copy(table, &copy)?;
        let report = glossary::report_path(table);
        if report.is_file() {
            std::fs::copy(report, glossary::report_path(&copy))?;
        }
        Ok(copy)
    }

    /// The translation memory, and the user's edits over the glossary and the paragraphs.
    ///
    /// The memory answers when the same model made it with the same glossary, so that translating again costs nothing.
    fn load_memory(&mut self, mut glossary: PathBuf) -> anyhow::Result<Prepared> {
        let out_dir = self.input.out_dir.clone();
        let old = out_dir.join(MEMORY_FILE);
        let mut memory = Memory::new(Some(old.clone()), self.input.lang);
        let mut hash = sha256_of(&glossary)?;
        let replay = if let Some(part) = &self.input.part {
            anyhow::ensure!(memory.load(None), "không đọc được bộ nhớ dịch {}", old.display());
            if !is_made_with(&memory, &part.table, &sha256_of(&part.table)?, &part.home) {
                hash = sha256_hex(b""); // no table has this: a later translation of the whole document asks again
            }
            true
        } else {
            let is_loaded = !self.options.ignore_cache && memory.load(Some(&self.settings.model));
            let replay = is_loaded && is_made_with(&memory, &glossary, &hash, &out_dir);
            if !replay {
                memory.clear();
            }
            replay
        };
        let is_append = self.input.part.as_ref().is_some_and(|part| part.is_append);
        if self.input.part.is_none() || is_append {
            memory.model = Some(self.settings.model.clone());
        }
        memory.glossary = Some(hash);
        memory.path = Some(out_dir.join(NEW_MEMORY_FILE));

        let user_terms = edits::load_user_glossary(&out_dir);
        // an append does not lay out the other pages again, so the edits of terms go on waiting
        let changed = if is_append { Vec::new() } else { edits::changed_terms(&user_terms, &edits::load_applied(&out_dir)) };
        if !changed.is_empty() && replay {
            let dropped = memory.drop_matching(&changed);
            self.log(format!(
                "== Thuật ngữ đã sửa ({}): bỏ {dropped} đoạn khỏi bộ nhớ dịch, các đoạn đó sẽ được dịch lại",
                changed.len()
            ));
            self.run.result["glossary_terms_changed"] = changed.into();
        }
        if !user_terms.is_empty() {
            let effective = out_dir.join(format!("{}.glossary.effective.csv", self.name));
            edits::merge_glossary(&glossary, &user_terms, &effective)?;
            self.run.result["glossary_effective"] = effective.to_string_lossy().into();
            glossary = effective;
        }
        let (overrides, rejected) = edits::load_overrides(&out_dir, |key| if replay { memory.source(key) } else { None });
        if !rejected.is_empty() {
            for edit in &rejected {
                let text = |name: &str| edit[name].as_str().unwrap_or_default().to_owned();
                self.log(format!("   bỏ qua bản sửa của đoạn {}: {}", text("id"), text("reason")));
            }
            self.run.result["override_rejected"] = rejected.into();
        }
        Ok(Prepared { glossary, memory: Arc::new(memory), overrides, user_terms, replay })
    }

    fn translate(
        &mut self,
        prepared: &Prepared,
        work: &Path,
        with_japanese: bool,
    ) -> anyhow::Result<(Translated, Translator)> {
        let (options, settings, since) = (self.options, self.settings, self.translating);
        let at_once = (settings.qps as usize).max(1);
        let merge_batches = settings.merge_batches.max(1);
        let translator = Translator::new(Setup {
            draft: self.models.draft.model(),
            review: options.review.then(|| self.models.review.model()),
            source_lang: self.input.lang.into(),
            memory: prepared.memory.clone(),
            former: self.input.part.as_ref().map(|part| {
                let mut memory = Memory::new(Some(part.home.join(MEMORY_FILE)), self.input.lang);
                memory.load(None);
                let map = read_map(&part.home).unwrap_or_default();
                let records = || map.get("paragraphs").and_then(Value::as_array).into_iter().flatten();
                let translated = records().filter(|record| !edits::is_in_source(record));
                let translated = translated.filter_map(|record| record["source_key"].as_str().map(str::to_owned)).collect();
                Former { memory, translated, paragraphs: FormerParagraphs::new(records()), is_rebuild: !part.is_append }
            }),
            overrides: prepared.overrides.clone(),
            replay: prepared.replay,
            resume: Some(self.resume.clone()),
            glossary: rows_for_requests(&prepared.glossary)?,
            reference_region: (self.input.lang == JAPANESE).then(|| reference_region(&self.input.text)),
            review_log: Some(self.input.out_dir.join(REVIEW_FILE)),
            run_id: self.run.run_id.clone(),
            merger: Some(Merger::new(at_once, merge_batches)),
        });
        let (run_log, progress) = (&self.run_log, self.progress);
        let log = |message: String| {
            run_log.add(&message);
            progress.log(message);
        };
        let pages = self.text_pages();
        if pages.as_ref().is_some_and(BTreeSet::is_empty) {
            return Ok((Translated::untouched(&self.input.pdf, work)?, translator));
        }
        let share = pages.as_ref().filter(|_| !self.pictures.pages.is_empty()).map_or(1.0, |pages| {
            pages.len() as f64 / (pages.len() + self.pictures.pages.len()) as f64
        });
        let stages = Stages::new(self.progress, self.blocking, &log, share);
        let light = work.join("light.pdf");
        let source = match (&self.input.part, &self.input.selected) {
            // image pages are drawn on the whole PDF
            (Some(part), Some(pages)) if part.is_spliced && self.pictures.pages.is_empty() => {
                light_copy(self.with_text(), pages, &light)?;
                &light
            }
            _ => self.with_text(),
        };
        let pass = Pass {
            source,
            work,
            pages: pages.as_ref(),
            scanned: &self.pictures.scanned(),
            source_lang: self.input.lang,
            glossary: &prepared.glossary,
            fonts: &|| fonts::load(&self.home, with_japanese),
            layout_model: &self.home.join(LAYOUT_MODEL.folder).join(LAYOUT_MODEL.files[0].name),
            layout_cache: &self.home.join(".cache/twinlex/coreml"),
            workers: at_once * merge_batches, // enough requests waiting to be merged; the merger limits the calls
            generator: self.generator,
            translator: &translator,
            in_source: &|page, places| self.in_source(page, places),
            blocking: self.blocking,
            stages: &stages,
            log: &log,
        };
        let translated = pass.run(|| {
            progress.stage(TRANSLATE, "Dịch và dựng lại PDF");
            log(format!("== Dịch bằng BabelDOC (soát: {}, model: {})", if options.review { "bật" } else { "tắt" }, settings.model));
        });
        let translated = match translated {
            Err(e) if !e.is::<LlmError>() && code_of(e.as_ref()).is_none() => Err(match translator.stop_error() {
                Some(cause) => LlmError { message: format!("{e:#}"), ..cause }.into(), // BabelDOC gave up because of the provider
                None => e,
            }),
            other => other,
        };
        self.run.result["proxy_stats"] = translator.stats().into();
        let cut = translator.stat("truncated");
        if cut > 0 {
            self.log(format!(
                "   {cut} câu trả lời bị cắt ở giới hạn độ dài của model đã bị bỏ; đoạn nào không dịch lại được thì giữ nguyên văn"
            ));
        }
        let former = translator.stat("former");
        if former > 0 {
            self.log(format!("   {former} đoạn model không dịch lại được: giữ câu dịch cũ"));
        }
        self.note_refused_edits(&translator);
        self.time("translate_s", since);
        Ok((translated?, translator))
    }

    /// Edits the guard did not let through; those paragraphs have the model's translation.
    fn note_refused_edits(&mut self, translator: &Translator) {
        let refused = translator.rejected_edits();
        if refused.is_empty() {
            return;
        }
        let ids = edits::ids_by_key(&self.input.out_dir);
        let mut all = self.run.result["override_rejected"].as_array().cloned().unwrap_or_default();
        for (key, reason) in refused {
            let id = ids.get(&key).unwrap_or(&key);
            if all.iter().all(|edit| edit["id"] != **id) {
                all.push(json!({"id": id, "reason": reason}));
            }
        }
        self.run.result["override_rejected"] = all.into();
    }

    /// Edits whose paragraph is not on its page any more, because the page was read in another way. They stay in the user's file.
    fn note_unplaced_edits(&mut self, records: &[Value]) {
        if self.input.part.is_none() {
            return;
        }
        let pages = self.input.selected.clone().unwrap_or_else(|| (0..self.input.text.len()).collect());
        let unplaced = edits::unplaced(&self.input.out_dir, records, &pages);
        for edit in &unplaced {
            self.log(format!("   câu sửa {} chưa dùng được: {}", edit["id"].as_str().unwrap_or_default(), edit["reason"].as_str().unwrap_or_default()));
        }
        let mut all = self.run.result["override_rejected"].as_array().cloned().unwrap_or_default();
        let new: Vec<Value> = unplaced.into_iter().filter(|edit| all.iter().all(|other| other["id"] != edit["id"])).collect();
        if !new.is_empty() {
            all.extend(new);
            self.run.result["override_rejected"] = all.into();
        }
    }

    /// The paragraphs for the map, with `contents`, those of contents pages, and what is repaired on the other pages.
    fn paragraphs(
        &mut self,
        prepared: &Prepared,
        translated: &Translated,
        contents: Vec<Value>,
        translator: &Translator,
    ) -> anyhow::Result<Vec<Value>> {
        let since = Instant::now();
        self.log("== Bản đồ đoạn");
        finishing(self.progress, "Dựng bản đồ đoạn", 0.5);
        let mut records = paragraphs::records(&translated.pages, &translated.translations, &translated.drawn);
        let redrawn: BTreeSet<Option<u64>> = contents.iter().map(|record| record["page"].as_u64()).collect();
        records.retain(|record| !redrawn.contains(&record["page"].as_u64())); // those of the pages BabelDOC laid out as prose
        records.extend(contents);
        records.extend(drawn_records("image", std::mem::take(&mut self.pictures.texts), &records));
        self.place_in_scan(&mut records)?;
        translator.name_as_before(&mut records);
        paragraphs::sort(&mut records);
        self.time("map_s", since);
        if self.options.retouch && !translated.pages.is_empty() && self.has_own_text() {
            // the letters of a scan are a picture, so their style is not known
            let scanned = self.pictures.scanned();
            let of_scan = |record: &mut Value| record["page"].as_u64().is_some_and(|page| scanned.contains(&(page as usize).wrapping_sub(1)));
            let read: Vec<Value> = records.extract_if(.., of_scan).collect();
            self.retouch(&translated.pdf, &mut records, prepared.overrides.keys().cloned().collect())?;
            records.extend(read);
            paragraphs::sort(&mut records);
        }
        self.note_unplaced_edits(&records);
        Ok(records)
    }

    /// Writes everything that belongs to the translation into `work`, and then puts it in place as a whole.
    fn put_in_place(
        &mut self,
        prepared: &Prepared,
        translated: &Translated,
        records: Vec<Value>,
        translator: &Translator,
        work: &Path,
    ) -> anyhow::Result<()> {
        let out_dir = self.input.out_dir.clone();
        mark_file(&translated.pdf)?;
        prepared.memory.save(true)?;

        let output = out_dir.join(format!("{}.vi.mono.pdf", self.name));
        let pdf_name = self.input.pdf.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let map = paragraphs::write(work, &pdf_name, &records, self.started_at, self.generator)?;
        let map_place = out_dir.join(paragraphs::FILE_NAME);
        let has_text_pages = self.has_text_pages();
        let result = &mut self.run.result;
        result["outputs"] = json!([output.to_string_lossy()]);
        if has_text_pages {
            result["paragraph_map_llm_items"] = 0.into();
        }
        result["paragraph_map"] = map_place.to_string_lossy().into();
        result["paragraph_count"] = records.len().into();
        self.log(format!("   {} đoạn -> {}", records.len(), map_place.display()));

        finishing(self.progress, "Ghi kết quả", 1.0);
        let (title, title_vi) = paragraphs::title(&records).map_or_else(|| (self.title_of_pdf(), None), |(title, vi)| (Some(title), Some(vi)));
        self.run.usage = self.models.usage();
        let result = &mut self.run.result;
        result["title"] = title.into();
        result["title_vi"] = title_vi.filter(|title| !title.is_empty()).into();
        set_costs(result, &self.run.usage);
        if result["cost_usd"].is_null() && result["billing"] == "api" {
            result["cost_note"] = "có lượt không biết giá (nhà cung cấp không báo giá và danh mục không có giá của model)".into();
        }
        result["proxy_stats"] = translator.stats().into(); // with the titles of contents pages
        result["status"] = "ok".into();
        result["finished_at"] = runs::now().into();
        result["elapsed_s"] = elapsed(self.clock, self.run.download_s).into();
        let total = self.input.text.len();
        let pages = self.input.selected.as_ref().and_then(|selected| canonical(selected, total));
        let segment = segment_of(result, pages, &runs::now());
        result["segments"] = json!([segment]);
        let result_file = work.join(RESULT_FILE);
        write_atomic(&result_file, &indented(result, 2))?;
        let put = |new: PathBuf, place: PathBuf| Replacement { new: Some(new), place };
        let mut files = vec![
            put(map, map_place), // first, as in `book::files_to_place`
            put(translated.pdf.clone(), output.clone()),
            put(out_dir.join(NEW_MEMORY_FILE), out_dir.join(MEMORY_FILE)),
        ];
        if self.input.part.as_ref().is_none_or(|part| !part.is_append) {
            edits::save_applied(work, &prepared.user_terms)?;
            files.push(put(work.join(edits::APPLIED_FILE), out_dir.join(edits::APPLIED_FILE)));
        }
        files.append(&mut self.pictures.files);
        files.push(put(result_file, out_dir.join(RESULT_FILE))); // last: it says that the translation is good
        replace_all(&files, &work.join("old"))?;

        let tokens = |of: fn(&crate::llm::Usage) -> u64| self.run.usage.iter().map(|(_, usage)| of(usage)).sum::<u64>();
        let cost = self.run.result["cost_usd"].as_f64().map(|cost| format!(" | ≈ {cost:.4} USD")).unwrap_or_default();
        self.log(format!(
            "== Xong sau {} s | tokens vào={} ra={}{cost}\n   {}",
            self.run.result["elapsed_s"],
            tokens(|usage| usage.prompt_tokens),
            tokens(|usage| usage.completion_tokens),
            output.display()
        ));
        Ok(())
    }

    /// The title in the PDF's own data, unless it is only its file name.
    fn title_of_pdf(&self) -> Option<String> {
        let title = one_line(&open_pdf(&self.input.pdf).ok()?.metadata(MetadataName::Title).ok()?);
        let file = self.input.pdf.file_name()?.to_string_lossy().to_lowercase();
        (!title.is_empty() && ![self.name.to_lowercase(), file].contains(&title.to_lowercase())).then_some(title)
    }
}
