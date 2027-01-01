//! Working on a translation that is there: what the additions ([`super::append`]) and the rebuilds ([`super::rebuild`]) have in common.
//!
//! The pages are made by an ordinary run in a folder beside the translation, whose memory and edits it gets as copies. Then everything is
//! joined in that folder, and the files are put in place together. Until then the translation stays as it is, so a run that fails or is
//! cancelled leaves it intact.
//!
//! `result.json` of such a translation has (docs/translation-runs.md):
//!
//! - `pages`: all pages that are translated; null for the whole document
//! - `segments`: one entry for each part that was added
//! - `source_sha256`: to know later that the PDF is the same book
//! - `book_rev`: counts the changes; also in `paragraphs.json`, to tell that both files belong together

use std::collections::{BTreeSet, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Map, Value, json};

use super::run::{self, Input, MEMORY_FILE, NEW_MEMORY_FILE, Part, REVIEW_FILE, Tools, WorkFolder, elapsed};
use super::stages::finishing;
use super::{Options, segment_of};
use crate::edits::{APPLIED_FILE, OVERRIDES_FILE, USER_GLOSSARY_FILE, load_overrides};
use crate::file_errors::{code_of, open_pdf};
use crate::files::write_atomic;
use crate::glossary::{merge_reports, report_path, sha256_of};
use crate::json::indented;
use crate::memory::Memory;
use crate::out_dir::{RESULT_FILE, read_map, read_object, read_result};
use crate::pages::{canonical, covered, to_spec};
use crate::paragraphs::{self, Generator};
use crate::redact::redact;
use crate::replace::{Replacement, replace_all};
use crate::resume::Resume;
use crate::runs::{self, Run};
use crate::source_lang;
use crate::splice::splice_pages;

const LOG_FILE: &str = "run.log";
const LAST_RUN_FILE: &str = "last-run.json";
/// What the run beside the translation starts with.
const SEED: [&str; 4] = [MEMORY_FILE, OVERRIDES_FILE, USER_GLOSSARY_FILE, APPLIED_FILE];
/// Files of that run that do not take the place of those of the translation: the app's own, and those that are handled one by one.
const NOT_MOVED: [&str; 8] =
    [OVERRIDES_FILE, USER_GLOSSARY_FILE, "notes.json", "chat.json", LOG_FILE, RESULT_FILE, LAST_RUN_FILE, NEW_MEMORY_FILE];
/// What `first_run` keeps of the first run's result.
const FIRST_RUN: [&str; 11] = [
    "model",
    "review_model",
    "glossary_report",
    "glossary_usage",
    "usage",
    "cost_usd",
    "billing",
    "elapsed_s",
    "finished_at",
    "proxy_stats",
    "timing",
];

/// The language of the translation in `out_dir`, which more pages and a rebuild keep: new pages without Japanese must not change it.
pub(super) fn source_lang(out_dir: &Path, asked: Option<&'static str>) -> anyhow::Result<&'static str> {
    if read_result(out_dir).is_empty() {
        return Ok(asked.unwrap_or(source_lang::ENGLISH));
    }
    let lang = crate::out_dir::source_lang(out_dir);
    if let Some(asked) = asked.filter(|asked| *asked != lang) {
        anyhow::bail!(
            "bản dịch trong {} có nguồn {}, không dịch thêm hay dựng lại bằng --source-lang {asked} được",
            out_dir.display(),
            source_lang::name(lang)
        );
    }
    Ok(lang)
}

/// The start and the end of the name of a folder for a run beside `out_dir`.
fn beside(out_dir: &Path, kind: &str) -> String {
    format!(".{}.{kind}-", out_dir.file_name().unwrap_or_default().to_string_lossy())
}

/// Takes away the folders of earlier runs that were killed.
fn remove_stale(out_dir: &Path) {
    let names = ["append", "rebuild"].map(|kind| beside(out_dir, kind));
    for entry in out_dir.parent().and_then(|parent| parent.read_dir().ok()).into_iter().flatten().flatten() {
        let name = entry.file_name();
        if names.iter().any(|start| name.to_string_lossy().starts_with(start)) {
            let _ = std::fs::remove_dir_all(entry.path()); // no harm when one stays
        }
    }
}

pub(super) fn book_rev(file: &Map<String, Value>) -> u64 {
    file.get("book_rev").and_then(Value::as_u64).unwrap_or(0)
}

/// An append or a rebuild of the translation in `home`.
pub(super) struct Job<'a> {
    pub tools: Tools<'a>,
    pub run: &'a mut Run,
    pub pdf: PathBuf,
    /// The folder of the translation.
    pub home: PathBuf,
    /// The text of every page of the PDF.
    pub text: Vec<String>,
    pub lang: &'static str,
    /// The PDF's name without its ending.
    pub name: String,
    /// Its `result.json`.
    pub old: Map<String, Value>,
    pub clock: Instant,
}

/// The pages a run makes, and what they are to the translation.
pub(super) enum Task {
    Append {
        new: BTreeSet<usize>,
        /// Those that were translated before.
        again: BTreeSet<usize>,
        mode: Option<super::Retranslate>,
    },
    /// Some of the translated pages are laid out again.
    RebuildPages(BTreeSet<usize>),
    /// All of them are.
    RebuildAll(BTreeSet<usize>),
}

impl Task {
    fn pages(&self) -> BTreeSet<usize> {
        match self {
            Self::Append { new, again, .. } => new | again,
            Self::RebuildPages(pages) | Self::RebuildAll(pages) => pages.clone(),
        }
    }

    /// What goes on, for a message about what failed.
    fn what(&self) -> &'static str {
        if matches!(self, Self::Append { .. }) { "dịch thêm" } else { "dựng lại" }
    }
}

impl<'a> Job<'a> {
    pub fn new(tools: Tools<'a>, run: &'a mut Run, pdf: PathBuf, home: PathBuf, text: Vec<String>, lang: &'static str) -> Self {
        let name = pdf.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        remove_stale(&home);
        let old = read_result(&home);
        Self { tools, run, pdf, home, text, lang, name, old, clock: Instant::now() }
    }

    pub fn log(&self, message: impl std::fmt::Display) {
        self.tools.progress.log(message);
    }

    pub fn old(&self, name: &str) -> &Value {
        self.old.get(name).unwrap_or(&Value::Null)
    }

    /// The number of pages of the PDF the translation was made from.
    pub fn total(&self) -> usize {
        self.old("total_pages").as_u64().filter(|total| *total > 0).map_or(self.text.len(), |total| total as usize)
    }

    pub fn translated(&self) -> anyhow::Result<BTreeSet<usize>> {
        Ok(covered(self.old("pages").as_str(), self.total())?)
    }

    /// The memory of the translation.
    pub fn memory(&self, folder: &Path) -> Option<Memory> {
        let mut memory = Memory::new(Some(folder.join(MEMORY_FILE)), self.lang);
        (memory.load(None) && !memory.is_empty()).then_some(memory)
    }

    /// Refuses another PDF than the one the translation was made from: its pages would be mixed with those of the old one.
    pub fn ensure_same_book(&self, what: &str) -> anyhow::Result<()> {
        let pdf = self.pdf.file_name().unwrap_or_default().to_string_lossy();
        anyhow::ensure!(
            self.total() == self.text.len(),
            "{pdf} có {} trang, bản dịch làm từ file {} trang: không phải cùng một cuốn",
            self.text.len(),
            self.total()
        );
        let table = self.home.join(format!("{}.glossary.csv", self.name));
        let report = || Some(read_object(&report_path(&table))?.get("fingerprint")?.get("pdf_sha256")?.as_str()?.to_owned());
        let known = self.old("source_sha256").as_str().filter(|sha| !sha.is_empty()).map(str::to_owned).or_else(report);
        if let Some(known) = known {
            let is_same = known == sha256_of(&self.pdf)?;
            anyhow::ensure!(is_same, "{pdf} đã đổi nội dung so với lúc dịch (khác sha256): không {what} được: hãy dịch lại từ đầu");
        }
        Ok(())
    }

    pub fn translation(&self) -> PathBuf {
        self.home.join(format!("{}.vi.mono.pdf", self.name))
    }

    /// The parts the translation was made in; one without a list is a single part.
    pub fn segments(&self) -> Vec<Value> {
        match self.old("segments") {
            Value::Array(segments) if !segments.is_empty() => segments.clone(),
            _ => {
                let old = Value::Object(self.old.clone());
                let pages = self.old("pages").as_str().filter(|pages| !pages.is_empty()).map(str::to_owned);
                let finished = self.old("finished_at").as_str().map_or_else(runs::now, str::to_owned);
                vec![segment_of(&old, pages.or_else(|| Some(to_spec(&(0..self.total()).collect()))), &finished)]
            }
        }
    }

    pub fn first_run(&self) -> Value {
        match self.old("first_run") {
            Value::Object(first) if !first.is_empty() => first.clone().into(),
            _ => FIRST_RUN.iter().filter_map(|key| Some(((*key).to_owned(), self.old.get(*key)?.clone()))).collect::<Map<_, _>>().into(),
        }
    }

    /// The runs whose reviews still belong to the translation.
    pub fn run_ids(&self) -> Value {
        let earlier = self.old("run_ids").as_array().into_iter().flatten().cloned();
        earlier.chain([self.run.run_id.clone().into()]).collect()
    }

    /// Runs `task` in a folder beside the translation, with the terms of `table`, and puts the whole in place. `prepare` may change the
    /// copies in the folder first.
    pub fn work(
        &mut self,
        task: &Task,
        table: PathBuf,
        message: &str,
        prepare: impl FnOnce(&Self, &Path) -> anyhow::Result<()>,
    ) -> anyhow::Result<Arc<Resume>> {
        let pages = task.pages();
        let kind = if matches!(task, Task::Append { .. }) { "append" } else { "rebuild" };
        let folder = self.home.with_file_name(format!("{}{:08x}", beside(&self.home, kind), rand::random::<u32>()));
        let work = WorkFolder::new(folder)?;
        let work = work.path();
        for name in SEED {
            if self.home.join(name).is_file() {
                std::fs::copy(self.home.join(name), work.join(name))?;
            }
        }
        prepare(self, work)?;
        self.log(format!("== {message} trong thư mục tạm {}", work.display()));

        let options = Options { pages: Some(to_spec(&pages)), ignore_cache: self.tools.options.ignore_cache, ..self.tools.options.clone() };
        let (is_append, new_pages) = match task {
            Task::Append { new, .. } => (true, new.clone()),
            _ => (false, BTreeSet::new()),
        };
        let input = Input {
            pdf: self.pdf.clone(),
            out_dir: work.to_owned(),
            text: self.text.clone(),
            selected: Some(pages),
            lang: self.lang,
            part: Some(Part { home: self.home.clone(), table, is_append, new_pages, is_spliced: !matches!(task, Task::RebuildAll(_)) }),
        };
        let made = run::run(input, Tools { options: &options, ..self.tools }, self.run).and_then(|resume| {
            self.refuse_failed_requests(task)?;
            if !matches!(task, Task::RebuildAll(_)) {
                let what = if is_append { "Ghép trang vào cuốn sách" } else { "Ghép các trang dựng lại vào cuốn sách" };
                finishing(self.tools.progress, what, 1.0);
            }
            self.join(task, work)?;
            self.tools.blocking.check()?; // the last time
            self.put_in_place(task, work)?;
            Ok(resume)
        });
        if let Err(error) = &made {
            self.note_failure(error, work);
        }
        made
    }

    /// Stricter than an ordinary run, which ends only when a paragraph has no answer: pages do not replace those of a good translation when
    /// any request failed, also one that was repeated with success or that the provider refused.
    fn refuse_failed_requests(&self, task: &Task) -> anyhow::Result<()> {
        let errors = self.run.result["proxy_stats"]["errors"].as_u64().unwrap_or(0);
        anyhow::ensure!(
            errors == 0,
            "{errors} request tới nhà cung cấp bị lỗi trong lúc {}; giữ nguyên bản dịch cũ",
            task.what()
        );
        Ok(())
    }

    /// Leaves what happened in `last-run.json`; `result.json` stays that of the translation.
    fn note_failure(&mut self, error: &anyhow::Error, work: &Path) {
        let result = &mut self.run.result;
        if !result.is_object() {
            return;
        }
        if self.tools.blocking.cancel.is_cancelled() {
            result["status"] = "cancelled".into();
        } else if result["error"].is_null() {
            result["status"] = "error".into();
            result["error"] = redact(&format!("{error:#}")).into();
            if let Some(code) = code_of(error.as_ref()) {
                result["error_code"] = code.into();
            }
        }
        let result = moved(result, work, &self.home);
        if let Err(e) = write_atomic(&self.home.join(LAST_RUN_FILE), &indented(&result, 2)) {
            self.log(format!("   cảnh báo: không ghi được {LAST_RUN_FILE}: {e}"));
        }
    }

    /// Joins what the run in `work` made with the translation. Everything happens in that folder.
    fn join(&self, task: &Task, work: &Path) -> anyhow::Result<()> {
        let pages = task.pages();
        let mut map = read_map(work).ok_or_else(|| anyhow::anyhow!("thiếu bản đồ đoạn để gộp"))?;
        if !matches!(task, Task::RebuildAll(_)) {
            splice_pages(&self.translation(), &work.join(self.translation().file_name().unwrap_or_default()), &pages, self.total())?;
            let mut old = read_map(&self.home).ok_or_else(|| anyhow::anyhow!("thiếu bản đồ đoạn để gộp"))?;
            let take = |map: &mut Map<String, Value>| match map.get_mut("paragraphs").map(Value::take) {
                Some(Value::Array(records)) => records,
                _ => Vec::new(),
            };
            let mut records = take(&mut old);
            records.retain(|record| !record["page"].as_u64().is_some_and(|page| pages.contains(&(page as usize).wrapping_sub(1))));
            records.extend(take(&mut map));
            paragraphs::sort(&mut records);
            map.insert("paragraphs".into(), records.into());
        }
        // the next rebuild takes what nobody asks for again from the memory, or from the user's edits
        let memory = self.memory(work).ok_or_else(|| anyhow::anyhow!("thiếu bộ nhớ dịch để gộp"))?;
        let (edits, _) = load_overrides(work, |_| None);
        let is_known = |key: &str| edits.contains_key(key) || memory.source(key).is_some();
        let keys: HashSet<&str> = map["paragraphs"].as_array().into_iter().flatten().filter_map(|record| record["source_key"].as_str()).collect();
        anyhow::ensure!(keys.into_iter().all(is_known), "bộ nhớ dịch sau khi gộp thiếu mục của bản đồ đoạn");
        map.insert("generator".into(), Generator::of_translation(&self.home).text().into());
        map.insert("book_rev".into(), (book_rev(&self.old) + 1).into());
        paragraphs::write_map(work, &map.into())?;

        if let Task::Append { new, .. } = task
            && !new.is_empty()
        {
            let report = |folder: &Path| report_path(&folder.join(format!("{}.glossary.csv", self.name)));
            let read = |folder: &Path| Value::Object(read_object(&report(folder)).unwrap_or_default());
            write_atomic(&report(work), &indented(&merge_reports(read(&self.home), read(work), &to_spec(new)), 2))?;
        }
        let reviews = |folder: &Path| std::fs::read_to_string(folder.join(REVIEW_FILE)).unwrap_or_default();
        let all = reviews(&self.home) + &reviews(work);
        if !all.is_empty() {
            write_atomic(&work.join(REVIEW_FILE), &all)?;
        }
        Ok(())
    }

    /// The `result.json` of the whole translation.
    fn result(&self, task: &Task, work: &Path) -> anyhow::Result<Value> {
        let total = self.total();
        let mut result = moved(&self.run.result, work, &self.home);
        let mut segments = self.segments();
        let mut pages = self.translated()?;
        match task {
            Task::Append { new, again, mode } => {
                if !new.is_empty() {
                    // pages that are only translated again add no part: their cost says nothing about new pages
                    segments.push(segment_of(&result, Some(to_spec(new)), &runs::now()));
                    result["appended"] = to_spec(new).into();
                }
                if !again.is_empty() {
                    result["retranslated"] = to_spec(again).into();
                    result["retranslate_mode"] = mode.map(super::Retranslate::name).into();
                }
                pages.extend(new);
            }
            Task::RebuildPages(rebuilt) => result["rebuilt_pages"] = to_spec(rebuilt).into(),
            Task::RebuildAll(_) => {}
        }
        if !matches!(task, Task::Append { .. }) {
            result["rebuild"] = true.into();
        }
        let records = read_map(work).and_then(|mut map| map.remove("paragraphs")).unwrap_or_default();
        if let Some((title, title_vi)) = paragraphs::title(records.as_array().map_or(&[], Vec::as_slice)) {
            (result["title"], result["title_vi"]) = (title.into(), Some(title_vi).filter(|title| !title.is_empty()).into());
        }
        let sha = self.old("source_sha256").as_str().filter(|sha| !sha.is_empty()).map(str::to_owned);
        let common = json!({
            "segments": segments,
            "pages": canonical(&pages, total),
            "out_dir": self.home.to_string_lossy(),
            "total_pages": total,
            "source_sha256": sha.map_or_else(|| sha256_of(&self.pdf), Ok)?,
            "source_lang": self.lang,
            "book_rev": book_rev(&self.old) + 1,
            "first_run": self.first_run(),
            "run_ids": self.run_ids(),
            "elapsed_s": elapsed(self.clock, self.run.download_s),
            "finished_at": runs::now(),
        });
        let (Value::Object(all), Value::Object(common)) = (&mut result, common) else { anyhow::bail!("thiếu kết quả của lần chạy") };
        all.extend(common);
        Ok(result)
    }

    /// Puts the files of `work` in place, all of them or none.
    fn put_in_place(&mut self, task: &Task, work: &Path) -> anyhow::Result<()> {
        let result = self.result(task, work)?;
        let mut files = files_to_place(work, &self.home, matches!(task, Task::Append { .. }))?;
        let new_result = work.join(".result.new.json");
        write_atomic(&new_result, &indented(&result, 2))?;
        files.push(Replacement { new: Some(new_result), place: self.home.join(RESULT_FILE) }); // last: it says that the translation is good
        let log = std::fs::read_to_string(work.join(LOG_FILE)).unwrap_or_default();
        replace_all(&files, &work.join("old"))?;
        self.run.result = result;

        let whole_log = std::fs::OpenOptions::new().append(true).create(true).open(self.home.join(LOG_FILE));
        if let Err(e) = whole_log.and_then(|mut file| file.write_all(log.as_bytes())) {
            self.log(format!("   cảnh báo: không ghi được {LOG_FILE}: {e}")); // the translation is good without it
        }
        Ok(())
    }

    /// Whether the PDF can still be opened and has as many pages as the one the translation was made from.
    pub fn has_translation(&self) -> bool {
        open_pdf(&self.translation()).and_then(|pdf| Ok(pdf.page_count()? as usize == self.total())).unwrap_or(false)
    }
}

/// The files of `work` that take their places in `home`. The paragraph map goes first and `result.json` is added last: both have the number
/// of the change, so that a kill at any moment in between is seen later.
pub(super) fn files_to_place(work: &Path, home: &Path, is_append: bool) -> std::io::Result<Vec<Replacement>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(work)? {
        let entry = entry?;
        let (path, name) = (entry.path(), entry.file_name());
        let is_waiting = name == APPLIED_FILE && is_append; // the edits of terms wait for a rebuild
        if path.is_file() && !is_waiting && !NOT_MOVED.iter().any(|not_moved| name == *not_moved) {
            files.push(Replacement { new: Some(path), place: home.join(name) });
        }
    }
    files.sort_by_key(|file| file.place != home.join(paragraphs::FILE_NAME));
    Ok(files)
}

/// `result` with the files named where they will be.
fn moved(result: &Value, work: &Path, home: &Path) -> Value {
    match result {
        Value::String(text) => match Path::new(text).strip_prefix(work) {
            Ok(rest) if rest.as_os_str().is_empty() => home.to_string_lossy().into(),
            Ok(rest) => home.join(rest).to_string_lossy().into(),
            Err(_) => result.clone(),
        },
        Value::Array(items) => items.iter().map(|item| moved(item, work, home)).collect(),
        Value::Object(fields) => fields.iter().map(|(name, value)| (name.clone(), moved(value, work, home))).collect::<Map<_, _>>().into(),
        _ => result.clone(),
    }
}
