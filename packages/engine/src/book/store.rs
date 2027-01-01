//! Builds an index, and keeps it in the folder of the translation (docs/file-formats.md, section `book-index/`).
//!
//! A new version is written to a `.tmp-*` folder and renamed, then the pointer to it is replaced; only then do older versions go. So a
//! process that is killed leaves the index as it was. Both engines read and write the same files.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::SystemTime;

use half::f16;
use npyz::WriterBuilder;
use regex::Regex;
use serde_json::{Value, json};

use super::chunks::{self, Chunk, Extracted, Source};
use super::index::{BookIndex, Meta, Vectors};
use super::state::{BookState, read_box};
use super::{BookError, Progress, Stage};
use crate::cancel::{self, CancellationToken};
use crate::downloads::{EnsureError, FolderLock};
use crate::embed_model::{Embedder, Kind};
use crate::files::write_atomic;
use crate::glossary::{report_path, sha256_of};
use crate::json::{indented, line};
use crate::out_dir::{read_object, read_result};
use crate::redact::log;

const FORMAT_VERSION: u64 = 1;
pub const FOLDER: &str = "book-index";
pub const POINTER: &str = "current.json";
const TEMP_PREFIX: &str = ".tmp-";
/// Passages the model is given at once. A cancel is looked for between two batches.
pub const BATCH: usize = if cfg!(test) { 2 } else { 16 };

/// What a build works with.
pub struct Work<'a> {
    pub out_dir: &'a Path,
    pub embedder: &'a Arc<dyn Embedder>,
    pub report: &'a dyn Fn(Progress),
    pub cancel: &'a CancellationToken,
}

/// The index of the book `pdf`, whose translation is in the folder: read, or built when there is none of this book. Scanned pages that were
/// translated since are added. Blocks; must run inside a Tokio runtime, on a thread that may block.
pub fn ensure(pdf: &Path, work: &Work<'_>) -> Result<BookIndex, BookError> {
    match load(work.out_dir, work.embedder) {
        Some(index) if is_of_book(&index, pdf, work.out_dir) => update(index, work),
        _ => build(pdf, work),
    }
}

/// A new edition may have taken the place of the PDF and of its translation. Where no hash is known and the PDF is gone, nothing speaks
/// against the index.
fn is_of_book(index: &BookIndex, pdf: &Path, out_dir: &Path) -> bool {
    source_sha256(pdf, out_dir).map_or(true, |hash| hash == index.meta.source_sha256)
}

/// Indexes the whole book. Whatever goes wrong, the index that was on the disk stays.
pub fn build(pdf: &Path, work: &Work<'_>) -> Result<BookIndex, BookError> {
    let state = BookState::read(work.out_dir);
    let Extracted { chunks, skipped, page_count } = chunks::extract(pdf, &state)?;
    if chunks.is_empty() {
        let reason = if skipped.is_empty() {
            "sách không có chữ nào để tìm"
        } else {
            "sách scan: dịch vài chương trước để hỏi được (trang scan chưa dịch chưa có chữ để tìm)"
        };
        return Err(BookError::Unusable(reason.into()));
    }
    let source_sha256 = source_sha256(pdf, work.out_dir)?;
    let vectors = embed_all(&chunks, work)?;
    let meta = Meta { source_sha256, page_count, book_rev: state.book_rev, skipped_pages: skipped };
    save(&meta, &chunks, &vectors, work)?;
    Ok(BookIndex::new(meta, chunks, vectors, work.embedder.clone()))
}

/// Adds the scanned pages that were translated since. Needs no PDF, and embeds nothing else again.
///
/// The revision alone does not tell: a translation made anew from the start has the same one as the first.
fn update(index: BookIndex, work: &Work<'_>) -> Result<BookIndex, BookError> {
    let state = BookState::read(work.out_dir);
    let todo: BTreeSet<u32> = index.meta.skipped_pages.iter().copied().filter(|page| state.translated.contains(page)).collect();
    let added: Vec<Chunk> = todo.into_iter().flat_map(|page| chunks::of_scan(page, &state.paragraphs)).collect();
    if added.is_empty() && index.meta.book_rev == state.book_rev {
        return Ok(index);
    }
    chunks::check_count(index.chunks.len() + added.len())?;
    let done: BTreeSet<u32> = added.iter().map(|chunk| chunk.page).collect();
    let new = embed_all(&added, work)?;
    let meta = Meta {
        book_rev: state.book_rev,
        skipped_pages: index.meta.skipped_pages.iter().copied().filter(|page| !done.contains(page)).collect(),
        ..index.meta
    };
    let mut rows: Vec<(Chunk, &[f32])> = index.chunks.into_iter().zip(index.vectors.rows()).chain(added.into_iter().zip(new.rows())).collect();
    rows.sort_by_key(|(chunk, _)| chunk.page);
    let vectors = Vectors { width: index.vectors.width, values: rows.iter().flat_map(|(_, vector)| vector.iter().copied()).collect() };
    let chunks: Vec<Chunk> = rows.into_iter().map(|(chunk, _)| chunk).collect();
    save(&meta, &chunks, &vectors, work)?;
    Ok(BookIndex::new(meta, chunks, vectors, work.embedder.clone()))
}

/// The vectors of the passages. The shortest come first, because a batch is filled up to its longest text.
fn embed_all(chunks: &[Chunk], work: &Work<'_>) -> Result<Vectors, BookError> {
    let mut order: Vec<usize> = (0..chunks.len()).collect();
    order.sort_by_key(|at| chunks[*at].text.chars().count());
    let mut vectors = Vectors::default();
    for (batch, places) in order.chunks(BATCH).enumerate() {
        cancel::check(work.cancel)?;
        let texts: Vec<&str> = places.iter().map(|at| chunks[*at].text.as_str()).collect();
        for (at, vector) in places.iter().zip(work.embedder.embed(&texts, Kind::Passage)?) {
            if vectors.width == 0 {
                vectors = Vectors { width: vector.len(), values: vec![0.0; vector.len() * chunks.len()] };
            }
            vectors.values[at * vector.len()..][..vector.len()].copy_from_slice(&vector);
        }
        (work.report)(Progress { stage: Stage::Index, done: (batch * BATCH + places.len()) as u64, total: chunks.len() as u64 });
    }
    Ok(vectors)
}

/// The hash of the original PDF, which the translation or its glossary may already know.
pub fn source_sha256(pdf: &Path, out_dir: &Path) -> Result<String, BookError> {
    static HASH: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9a-f]{64}$").expect("a valid pattern"));
    type Known = HashMap<(PathBuf, Option<SystemTime>, u64), String>;
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
    let valid = |value: Option<&Value>| value?.as_str().filter(|hash| HASH.is_match(hash)).map(str::to_owned);
    let result = read_result(out_dir);
    if let Some(hash) = valid(result.get("source_sha256")) {
        return Ok(hash);
    }
    let of_glossary = result.get("glossary").and_then(Value::as_str).map(|glossary| report_path(Path::new(glossary)));
    let beside = out_dir.join(format!("{}.glossary.report.json", pdf.file_stem().unwrap_or_default().to_string_lossy()));
    for report in of_glossary.into_iter().chain([beside]) {
        let report = read_object(&report).unwrap_or_default();
        if let Some(hash) = valid(report.get("fingerprint").and_then(|fingerprint| fingerprint.get("pdf_sha256"))) {
            return Ok(hash);
        }
    }
    let hash = || -> io::Result<String> {
        let found = fs::metadata(pdf)?;
        let key = (dunce::canonicalize(pdf)?, found.modified().ok(), found.len());
        if let Some(hash) = KNOWN.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
            return Ok(hash.clone());
        }
        let hash = sha256_of(pdf)?;
        KNOWN.lock().unwrap_or_else(PoisonError::into_inner).insert(key, hash.clone());
        Ok(hash)
    };
    hash().map_err(|e| BookError::Unusable(format!("Không mở được file PDF gốc {}: {e}", pdf.display())))
}

/// An index that cannot be written (a full disk, a folder that is read-only) is used all the same: it took minutes, and this process keeps it
/// in memory.
fn save(meta: &Meta, chunks: &[Chunk], vectors: &Vectors, work: &Work<'_>) -> Result<(), BookError> {
    cancel::check(work.cancel)?;
    match commit(meta, chunks, vectors, work) {
        Err(BookError::Cancelled(cancelled)) => Err(cancelled.into()),
        Err(e) => {
            log(format!("không lưu được chỉ mục sách vào {}: {e}", work.out_dir.join(FOLDER).display()));
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}

/// Writes a new version and makes it the current one.
fn commit(meta: &Meta, chunks: &[Chunk], vectors: &Vectors, work: &Work<'_>) -> Result<(), BookError> {
    let root = work.out_dir.join(FOLDER);
    fs::create_dir_all(&root)?;
    let lock = root.join(".lock");
    let _lock = tokio::runtime::Handle::current().block_on(FolderLock::acquire(&lock, work.cancel)).map_err(|e| match e {
        EnsureError::Cancelled(cancelled) => cancelled.into(),
        other => BookError::Internal(other.to_string()),
    })?;
    let model = work.embedder.model_id();
    let hash = meta.source_sha256.get(..8).unwrap_or(&meta.source_sha256);
    let name = format!("{model}-f{FORMAT_VERSION}-{hash}-r{}-{:06x}", meta.book_rev, rand::random::<u32>() >> 8);
    let temp = root.join(format!("{TEMP_PREFIX}{:08x}", rand::random::<u32>()));
    let written = write_version(&temp, model, meta, chunks, vectors).and_then(|()| fs::rename(&temp, root.join(&name)));
    if let Err(e) = written {
        let _ = fs::remove_dir_all(&temp);
        return Err(e.into());
    }
    write_atomic(&root.join(POINTER), &line(&json!({"format_version": FORMAT_VERSION, "dir": name})))?;
    // Older versions, and what a process killed while writing left.
    for entry in fs::read_dir(&root)?.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) && entry.file_name() != name.as_str() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}

fn write_version(folder: &Path, model: &str, meta: &Meta, chunks: &[Chunk], vectors: &Vectors) -> io::Result<()> {
    fs::create_dir(folder)?;
    let row = |chunk: &Chunk| json!({"id": chunk.id, "page": chunk.page, "box": chunk.area, "text": chunk.text, "source": chunk.source.name()});
    fs::write(folder.join("chunks.json"), line(&chunks.iter().map(row).collect()))?;

    let out = io::BufWriter::new(File::create(folder.join("vectors.npy"))?);
    let shape = [chunks.len() as u64, vectors.width as u64];
    let mut array = npyz::WriteOptions::new().default_dtype().shape(&shape).writer(out).begin_nd()?;
    array.extend(vectors.values.iter().map(|value| f16::from_f32(*value)))?;
    array.finish()?;

    let ocr_pages: BTreeSet<u32> = chunks.iter().filter(|chunk| chunk.source == Source::Ocr).map(|chunk| chunk.page).collect();
    let about = json!({
        "format_version": FORMAT_VERSION,
        "model": model,
        "source_sha256": meta.source_sha256,
        "page_count": meta.page_count,
        "book_rev": meta.book_rev,
        "skipped_pages": meta.skipped_pages,
        "ocr_pages": ocr_pages,
        "chunk_count": chunks.len(),
        "created_at": chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%:z").to_string(),
    });
    fs::write(folder.join("meta.json"), indented(&about, 1))
}

/// The current index. Nothing when there is none, when it was made with another format or model, or when it cannot be read: then it is built
/// anew. It is read as a whole, so a later version that replaces the files does not affect it.
pub fn load(out_dir: &Path, embedder: &Arc<dyn Embedder>) -> Option<BookIndex> {
    let root = out_dir.join(FOLDER);
    let mut name = current_version(&root)?;
    loop {
        if let Some(index) = read_version(&root.join(&name), embedder) {
            return Some(index);
        }
        // Another process may have replaced this version while it was read.
        let now = current_version(&root)?;
        if now == name {
            return None;
        }
        name = now;
    }
}

/// The folder that the pointer names.
fn current_version(root: &Path) -> Option<String> {
    let pointer = read_object(&root.join(POINTER))?;
    let name = pointer.get("dir")?.as_str()?;
    let inside = Path::new(name).file_name().is_some_and(|file| file == name) && !name.starts_with('.');
    (pointer.get("format_version")? == FORMAT_VERSION && inside).then(|| name.to_owned())
}

fn read_version(folder: &Path, embedder: &Arc<dyn Embedder>) -> Option<BookIndex> {
    let about = Value::Object(read_object(&folder.join("meta.json"))?);
    if about["format_version"] != FORMAT_VERSION || about["model"] != embedder.model_id() {
        return None;
    }
    let meta = Meta::read(&about)?;
    let rows: Vec<Value> = serde_json::from_slice(&fs::read(folder.join("chunks.json")).ok()?).ok()?;
    let chunks: Vec<Chunk> = rows.iter().map(read_chunk).collect::<Option<_>>()?;
    let vectors = read_vectors(&folder.join("vectors.npy"))?;
    let fits = vectors.width == embedder.width() && vectors.rows().len() == chunks.len() && vectors.values.iter().all(|value| value.is_finite());
    (!chunks.is_empty() && fits).then(|| BookIndex::new(meta, chunks, vectors, embedder.clone()))
}

fn read_chunk(row: &Value) -> Option<Chunk> {
    Some(Chunk {
        id: row.get("id")?.as_str()?.to_owned(),
        page: row.get("page")?.as_u64()?.try_into().ok()?,
        area: read_box(row.get("box")?)?,
        text: row.get("text")?.as_str()?.to_owned(),
        source: if row.get("source")? == Source::Ocr.name() { Source::Ocr } else { Source::Pdf },
    })
}

fn read_vectors(path: &Path) -> Option<Vectors> {
    let file = fs::read(path).ok()?;
    let array = npyz::NpyFile::new(&file[..]).ok()?;
    let [_, width] = *array.shape() else { return None };
    if array.order() != npyz::Order::C {
        return None;
    }
    let values: Vec<f16> = array.data().ok()?.collect::<io::Result<_>>().ok()?;
    let width = usize::try_from(width).ok().filter(|width| *width > 0)?;
    Some(Vectors { width, values: values.into_iter().map(f16::to_f32).collect() })
}
