//! The first pass of a translation: finds the terms of a document and their translations before anything is translated.
//!
//!   1. The text of the pages, without the references, is cut into chunks.
//!   2. One call tells the field of the document and a summary, from its first pages.
//!   3. The terms of each chunk are extracted, with the field's own table as a reference.
//!   4. Spellings and plurals are merged, terms the document does not contain are dropped, and the most frequent translation is taken; the
//!      field's table wins.
//!   5. The model reviews the rows by rules: names stay, usual words are no terms.
//!   6. The table is written as CSV, and a report next to it.

pub mod document;
pub mod table;
pub mod terms;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use twinlex_contracts::cjk::strip_cjk_spaces;
use twinlex_contracts::term_match::{occurrence, searchable};

use crate::json::{indented, line, text, truthy};
use crate::llm::{LlmError, Usage};
use crate::parallel;
use crate::resume::Resume;
use crate::review::requests::{GlossaryRows, parse_json};
use crate::text::{fill, strip};
use document::{CHUNK_TOKENS, chunks, clean_page, flatten, split_references};
use table::{Terms, norm, read_rows, terms_of, write_rows};
use terms::{apply_review, merge};

/// Part of every fingerprint: work of another version of the glossary step is not used again.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_TERMS: &str = "30";
const REVIEW_BATCH: usize = 60;
const SUMMARY_CHARS: usize = 6000;

/// The model of this pass.
pub trait Ask: Sync {
    /// An error of one call is an empty answer; one that ends the run is returned.
    fn ask(&self, prompt: &str) -> Result<String, LlmError>;
    fn model(&self) -> &str;
    fn usage(&self) -> Usage;
    fn failed_calls(&self) -> u64;
}

#[derive(Debug, thiserror::Error)]
pub enum GlossaryError {
    #[error(transparent)]
    Model(#[from] LlmError),
    #[error(transparent)]
    File(#[from] io::Error),
}

impl GlossaryError {
    /// What went wrong, as the error it was: its code and whether it ends the run are found by its type.
    pub fn cause(self) -> anyhow::Error {
        match self {
            Self::Model(error) => error.into(),
            Self::File(error) => error.into(),
        }
    }
}

/// The list `answer` holds; a single value counts as a list of one.
fn values(answer: &str) -> Vec<Value> {
    match parse_json(answer) {
        Some(Value::Array(items)) => items,
        other => other.into_iter().collect(),
    }
}

pub fn sha256_hex(content: &[u8]) -> String {
    format!("{:x}", Sha256::digest(content))
}

pub fn sha256_of(path: &Path) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut std::fs::File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

/// The terms of a table, fit for a Markdown table in a request: without `|`, `#` and line breaks.
pub fn rows_for_requests(path: &Path) -> io::Result<GlossaryRows> {
    let unfit = ['|', '#', '\r', '\n'];
    let mut rows = Terms::new();
    for (source, target) in read_rows(path)? {
        let (source, target) = (strip_cjk_spaces(&source), target.split(unfit).collect::<Vec<_>>().join(" "));
        let target = strip(&target);
        if !source.is_empty() && !target.is_empty() && !source.contains(unfit) {
            rows.entry(source.clone()).or_insert_with(|| (source, target.to_owned()));
        }
    }
    Ok(rows.into_values().collect())
}

/// Everything that changes the result of this pass. `pages` is the user's text for them, `core` the table of the field.
pub fn fingerprint(pdf_sha256: &str, pages: Option<&str>, core: &str, model: &str, review: bool, source_lang: &str) -> Value {
    let mut fingerprint = json!({
        "pdf_sha256": pdf_sha256,
        "pages": pages.filter(|pages| !pages.is_empty()),
        "core_sha256": sha256_hex(core.as_bytes()),
        "model": model,
        "review": review,
        "chunk_tokens": CHUNK_TOKENS,
        "version": VERSION,
    });
    if source_lang != "en" {
        fingerprint["source_lang"] = source_lang.into(); // reports without it are of English documents
    }
    fingerprint
}

pub fn report_path(table: &Path) -> PathBuf {
    table.with_extension("report.json")
}

/// Whether the table at `path` was made from the same things, without a failed call. `other_models` are those whose unfinished translation
/// this run goes on with: a table of theirs is good too.
pub fn is_reusable(path: &Path, expected: &Value, other_models: &[String]) -> bool {
    let report = std::fs::read_to_string(report_path(path)).ok().and_then(|report| serde_json::from_str::<Value>(&report).ok());
    let Some(report) = report.filter(|_| path.is_file()) else { return false };
    let mut made = report["fingerprint"].clone();
    if made["model"].as_str().is_some_and(|model| other_models.iter().any(|other| other == model)) {
        made["model"] = expected["model"].clone();
    }
    made == *expected && report["failed_calls"] == 0
}

/// The report of a book's table after an append: what the first part found out, with the entries and changes of the new pages. The table is for
/// the whole book now, so its fingerprint has no pages.
pub fn merge_reports(old: Value, new: Value, pages: &str) -> Value {
    let Value::Object(mut all) = old else { return new };
    if all.is_empty() {
        return new;
    }
    let list = |report: &Value, name: &str| report[name].as_array().cloned().unwrap_or_default();
    let old = Value::Object(all.clone());
    let key = |entry: &Value| norm(&entry.get("src").map(text).unwrap_or_default());
    let mut entries = list(&old, "entries");
    let known: std::collections::HashSet<String> = entries.iter().map(key).collect();
    entries.extend(list(&new, "entries").into_iter().filter(|entry| !known.contains(&key(entry))));
    let changes = [list(&old, "review_changes"), list(&new, "review_changes")].concat();
    let mut fingerprint = old["fingerprint"].as_object().cloned().unwrap_or_default();
    fingerprint.insert("pages".into(), Value::Null);
    let mut appended = list(&old, "appended");
    appended.push(json!({
        "pages": pages,
        "model": new["model"],
        "domain": new["domain"],
        "usage": new["usage"],
        "failed_calls": new.get("failed_calls").unwrap_or(&json!(0)),
    }));
    for (name, value) in [
        ("merged", entries.len().into()),
        ("entries", entries.into()),
        ("review_changes", changes.into()),
        ("fingerprint", fingerprint.into()),
        ("appended", appended.into()),
    ] {
        all.insert(name.into(), value);
    }
    all.into()
}

/// What one pass works on.
pub struct Job<'a> {
    /// Its text is `pages`; the name is for the log and the report.
    pub pdf: &'a Path,
    /// The text of every page of the document.
    pub pages: &'a [String],
    /// The pages to translate; only their terms are extracted.
    pub selected: Option<&'a std::collections::BTreeSet<usize>>,
    /// The table of the document's field, as CSV.
    pub core: &'a str,
    pub out: &'a Path,
    pub model: &'a dyn Ask,
    pub workers: usize,
    /// Whether the model checks the terms it found.
    pub review: bool,
    pub source_lang: &'a str,
    /// Summary and chunks of an earlier run are taken from here, and new ones added.
    pub resume: Option<&'a Resume>,
    pub fingerprint: Value,
    pub log: &'a (dyn Fn(String) + Sync),
    /// Chunks done, and chunks in all.
    pub progress: &'a (dyn Fn(u64, u64) + Sync),
}

impl Job<'_> {
    /// Writes the table and the report; returns what the calls used.
    pub fn run(&self) -> Result<Usage, GlossaryError> {
        let log = self.log;
        let pages: Vec<String> = self.pages.iter().map(|page| clean_page(page)).collect();
        let start: String = pages.iter().map(|page| flatten(page)).collect::<Vec<_>>().join(" ").chars().take(SUMMARY_CHARS).collect();
        let (trimmed, removed) = split_references(&pages, self.source_lang);
        let removed = removed.chars().count();
        if removed > 0 {
            log(format!("bỏ phần tham khảo: {removed} ký tự"));
        }
        let is_selected = |index: &usize| self.selected.is_none_or(|selected| selected.contains(index));
        let kept: Vec<String> = trimmed.iter().enumerate().filter(|(index, _)| is_selected(index)).map(|(_, page)| flatten(page)).collect();
        let document = kept.join(" ");
        let chunks = chunks(&kept, self.source_lang);
        let core = terms_of(self.core)?;
        log(format!(
            "{}: {} trang ({} trang dùng để rút), {} ký tự, {} khối, bảng ngành {} mục",
            self.pdf.file_name().unwrap_or_default().to_string_lossy(),
            pages.len(),
            kept.len(),
            document.chars().count(),
            chunks.len(),
            core.len()
        ));

        let (domain, summary) = self.summarize(&start)?;
        log(format!("ngành: {domain}\ntóm tắt: {summary}"));
        let raw = self.extract(&chunks, &core, &domain, &summary)?;
        log(format!("rút được {} cặp thô từ {} khối", raw.len(), chunks.len()));
        let mut merged = merge(&raw, &document, &core);
        let (absent, in_core, count) = (merged.absent, merged.in_core, merged.entries.len());
        log(format!("sau gộp: {count} mục ({in_core} trùng bảng ngành, bỏ {absent} mục không có trong văn bản)"));
        let changes = if self.review { self.check_terms(&mut merged.entries, &core, &domain, &summary)? } else { Vec::new() };
        let last: Vec<&terms::Entry> = merged.entries.iter().filter(|entry| !entry.dropped).collect();

        let mut rows = Terms::new();
        for row in core.values().cloned().chain(last.iter().map(|entry| (entry.source.clone(), entry.target.clone()))) {
            rows.entry(norm(&row.0)).or_insert(row);
        }
        write_rows(self.out, rows.values())?;
        let usage = self.model.usage();
        let report = json!({
            "pdf": self.pdf.to_string_lossy(),
            "model": self.model.model(),
            "domain": domain,
            "summary": summary,
            "chunks": chunks.len(),
            "raw_pairs": raw.len(),
            "merged": count,
            "dropped_absent": absent,
            "core_overrides": in_core,
            "review_changes": changes,
            "entries": last.iter().map(|entry| entry.json()).collect::<Vec<_>>(),
            "usage": usage.to_json(),
            "references_removed_chars": removed,
            "chunk_tokens": CHUNK_TOKENS,
            "failed_calls": self.model.failed_calls(),
            "fingerprint": self.fingerprint,
        });
        let report_path = report_path(self.out);
        std::fs::write(&report_path, indented(&report, 2))?;
        let cost = usage.cost_usd.map(|cost| format!(" | ≈ {cost:.4} USD")).unwrap_or_default();
        log(format!(
            "ghi {} ({} dòng) và {} | tokens vào={} ra={} gọi={}{cost}",
            self.out.display(),
            rows.len(),
            report_path.display(),
            usage.prompt_tokens,
            usage.completion_tokens,
            usage.calls
        ));
        Ok(usage)
    }

    /// The field of the document, and its summary.
    fn summarize(&self, start: &str) -> Result<(String, String), GlossaryError> {
        let answer = match self.resume.and_then(Resume::summary) {
            Some(answer) => answer,
            None => {
                let answer = self.model.ask(&fill(include_str!("prompts/summary.txt"), &[("text", start)]))?;
                if let Some(resume) = self.resume.filter(|_| !answer.is_empty()) {
                    resume.put_summary(&answer); // an empty answer is a failed call: the next run asks again
                }
                answer
            }
        };
        let found = values(&answer).into_iter().next().unwrap_or_default();
        let field = |name| found.get(name).filter(|value| truthy(value)).map(text);
        Ok((field("domain").unwrap_or_else(|| "không rõ".into()), field("summary").unwrap_or_default()))
    }

    /// The raw pairs of all chunks, in the order of the document.
    fn extract(&self, chunks: &[String], core: &Terms, domain: &str, summary: &str) -> Result<Vec<(String, String)>, GlossaryError> {
        let template =
            if self.source_lang == "ja" { include_str!("prompts/extract.ja.txt") } else { include_str!("prompts/extract.en.txt") };
        let done = Mutex::new(0);
        let terms_of = |chunk: &String| -> Result<Vec<(String, String)>, GlossaryError> {
            let pairs = match self.resume.and_then(|resume| resume.chunk(chunk)) {
                Some(pairs) => pairs,
                None => {
                    let reference = reference(core, chunk);
                    let parts = [("domain", domain), ("summary", summary), ("reference", &reference), ("text", chunk), ("max_terms", MAX_TERMS)];
                    let answer = self.model.ask(&fill(template, &parts))?;
                    let pairs: Vec<(String, String)> = values(&answer).iter().filter_map(pair_of).collect();
                    if let Some(resume) = self.resume.filter(|_| !answer.is_empty()) {
                        resume.put_chunk(chunk, &pairs);
                        resume.save(false)?;
                    }
                    pairs
                }
            };
            let mut done = done.lock().unwrap_or_else(PoisonError::into_inner); // held, so the count never goes back
            *done += 1;
            (self.progress)(*done, chunks.len() as u64);
            Ok(pairs)
        };
        Ok(parallel::map(chunks, self.workers, terms_of)?.concat())
    }

    /// Lets the model check the document's own terms; the field's table is not up for review.
    fn check_terms(&self, entries: &mut [terms::Entry], core: &Terms, domain: &str, summary: &str) -> Result<Vec<Value>, GlossaryError> {
        let mut own: Vec<&mut terms::Entry> = entries.iter_mut().filter(|entry| entry.is_of_document()).collect();
        if own.is_empty() {
            return Ok(Vec::new());
        }
        let template = if self.source_lang == "ja" { include_str!("prompts/review.ja.txt") } else { include_str!("prompts/review.en.txt") };
        let reference = core.values().map(|(source, target)| format!("- {source} → {target}")).collect::<Vec<_>>().join("\n");
        let reference = if reference.is_empty() { "(không có)" } else { &reference };
        let batches: Vec<Value> = own
            .chunks(REVIEW_BATCH)
            .map(|batch| batch.iter().map(|entry| json!({"src": entry.source, "tgt": entry.target})).collect())
            .collect();
        let answers = parallel::map(&batches, self.workers, |batch| {
            let batch = line(batch);
            let parts = [("domain", domain), ("summary", summary), ("reference", reference), ("entries", &batch)];
            self.model.ask(&fill(template, &parts)).map(|answer| values(&answer))
        })?;
        let mut changes = Vec::new();
        for (batch, answer) in own.chunks_mut(REVIEW_BATCH).zip(answers) {
            changes.extend(apply_review(batch.iter_mut().map(|entry| &mut **entry), &answer));
        }
        let count = |action: &str| changes.iter().filter(|change| change["action"] == action).count();
        (self.log)(format!(
            "soát: {} sửa, {} bỏ, {} sửa bị từ chối (đổi tiếng Việt thành tiếng Anh)",
            count("fix"),
            count("drop"),
            count("rejected-fix")
        ));
        Ok(changes)
    }
}

/// The rows of the field's table that occur in `chunk`, for the prompt.
fn reference(core: &Terms, chunk: &str) -> String {
    let chunk = searchable(chunk);
    let found = core.values().filter(|(source, _)| occurrence(source, &chunk).is_some());
    let rows: Vec<String> = found.map(|(source, target)| format!("- {source} → {target}")).collect();
    if rows.is_empty() {
        return String::new();
    }
    format!("Reference glossary (use these translations exactly):\n{}\n", rows.join("\n"))
}

fn pair_of(item: &Value) -> Option<(String, String)> {
    let field = |name| item.get(name).filter(|value| truthy(value)).map(|value| strip(&text(value)).to_owned());
    let (source, target) = (field("src")?, field("tgt")?);
    ((1..100).contains(&source.chars().count()) && !target.is_empty()).then_some((source, target))
}
