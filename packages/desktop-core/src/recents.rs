//! Recognizes an existing translation next to a PDF and manages the list of recent translations (`recents.json` in the app's data directory).

use crate::backend::{Backend, blocking};
use crate::sidecar_files::{self};
use crate::translate::expected_out_dir;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Result of `probe_translation`: the contents of `result.json` and the path of the translated PDF.
#[derive(Debug, Serialize, PartialEq)]
pub struct Probe {
    pub result: serde_json::Value,
    pub out_dir: String,
    pub mono: String,
}

/// State of a library item. `new`: a PDF opened in or dropped onto the app but not translated yet; `needs_retranslate`: `result.json` is not
/// in the core's current format (`result_state`), only a retranslation makes it readable.
pub use crate::contracts::recents::RecentStatus;

/// One item of `recents.json` (schema `packages/contracts/schema/recents.schema.json`).
///
/// Kept hand-written instead of `contracts::recents::RecentEntry`: the file and the IPC `RecentView` carry `null` for
/// every unknown value, while the generated type leaves `None` fields out. Tested to accept the same corpus items.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecentEntry {
    pub pdf: String,
    pub out_dir: String,
    /// Translation date, an ISO 8601 string.
    pub date: String,
    pub total_pages: Option<u32>,
    pub model: Option<String>,
    /// Pages translated (the `--pages` string), None if the whole document was translated.
    pub pages: Option<String>,
    pub status: RecentStatus,
    /// Last time it was opened (ISO 8601); the list is sorted by this field.
    pub opened_at: String,
    /// Page being read (from 1), set only by `set_last_page`; `upsert` keeps the old item's value.
    #[serde(default)]
    pub last_page: Option<u32>,
    /// When `last_page` last changed (ISO 8601).
    #[serde(default)]
    pub last_read_at: Option<String>,
    /// Title and Vietnamese title taken from `result.json` (`clean_title`).
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub title_vi: Option<String>,
    /// When the item first entered the library (ISO 8601), set only by `upsert`. Items written by older versions have none, and are not
    /// rewritten just to add it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<String>,
}

impl RecentEntry {
    /// For the translation `result.json` describes, just made or just opened. The page being read stays the one of the item in the library.
    pub fn translated(pdf: &str, result: &serde_json::Value) -> Option<Self> {
        let text = |key: &str| result.get(key)?.as_str().map(str::to_owned);
        Some(Self {
            pdf: pdf.into(),
            out_dir: text("out_dir")?,
            date: text("finished_at")?,
            total_pages: result.get("total_pages").and_then(|v| v.as_u64()).and_then(|n| n.try_into().ok()),
            model: text("model"),
            pages: text("pages"),
            status: if text("status")? == "ok" { RecentStatus::Ok } else { RecentStatus::Error },
            opened_at: now_iso(),
            last_page: None,
            last_read_at: None,
            title: text("title"),
            title_vi: text("title_vi"),
            added_at: None,
        })
    }

    /// For a PDF without a translation that can be read: the item of the library opened again, else a new one. `None` when `pdf` names no file.
    pub fn untranslated(pdf: &str, existing: Option<RecentEntry>) -> Option<Self> {
        let now = now_iso();
        if let Some(entry) = existing {
            return Some(Self { opened_at: now, ..entry });
        }
        Some(Self {
            pdf: pdf.into(),
            out_dir: expected_out_dir(pdf, None)?.to_string_lossy().into_owned(),
            date: now.clone(),
            total_pages: None,
            model: None,
            pages: None,
            status: RecentStatus::New,
            opened_at: now,
            last_page: None,
            last_read_at: None,
            title: None,
            title_vi: None,
            added_at: None,
        })
    }
}

/// Item sent to the UI: with a flag telling whether the file is still on disk.
#[derive(Debug, Serialize, PartialEq)]
pub struct RecentView {
    #[serde(flatten)]
    pub entry: RecentEntry,
    pub pdf_exists: bool,
    pub outputs_exist: bool,
}

fn stem_of(pdf: &Path) -> Option<String> {
    pdf.file_stem().map(|s| s.to_string_lossy().into_owned())
}

/// Maximum length (in characters) of a title stored in the library.
const MAX_TITLE_CHARS: usize = 300;

/// Title read from `result.json` (the translation directory may have been prepared by someone else): strips control characters and bidi
/// override characters (U+202A–202E, U+2066–2069, usable to reorder the displayed text), trims whitespace at both ends, at most 300 characters.
pub fn clean_title(raw: &str) -> Option<String> {
    let bidi = |c: char| ('\u{202A}'..='\u{202E}').contains(&c) || ('\u{2066}'..='\u{2069}').contains(&c);
    let kept: String = raw.chars().map(|c| if c.is_control() { ' ' } else { c }).filter(|&c| !bidi(c)).collect();
    let trimmed: String = kept.trim().chars().take(MAX_TITLE_CHARS).collect();
    let trimmed = trimmed.trim_end();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn title_field(result: &serde_json::Value, key: &str) -> Option<String> {
    result.get(key).and_then(|v| v.as_str()).and_then(clean_title)
}

/// The translation in a directory, according to `result.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultState {
    /// A successful translation in the current format: has `status` `ok`, `finished_at`, and `paragraphs.json` or the reason the map
    /// could not be built (`paragraph_map_error`: the translation is still readable, only cross-highlighting is off).
    Current,
    /// A failed or cancelled translation.
    Failed,
    /// Missing `status`, `finished_at` or the paragraph map with no reason: needs retranslating.
    Outdated,
}

pub fn result_state(out_dir: &Path, result: &serde_json::Value) -> ResultState {
    let finished = result.get("finished_at").is_some_and(|v| v.is_string());
    match result.get("status").and_then(|s| s.as_str()) {
        Some("ok") if finished => {
            let map_error = result.get("paragraph_map_error").and_then(|v| v.as_str()).is_some_and(|s| !s.trim().is_empty());
            if map_error || out_dir.join(sidecar_files::PARAGRAPHS_FILE).is_file() { ResultState::Current } else { ResultState::Outdated }
        }
        Some("error" | "cancelled") => ResultState::Failed,
        _ => ResultState::Outdated,
    }
}

/// `result.json` of `out_dir` (through `read_limited`: regular file, no symlink, at most 1 MB); None if missing or broken.
fn read_result(out_dir: &Path) -> Option<serde_json::Value> {
    let bytes = sidecar_files::read_limited(&out_dir.join(sidecar_files::RESULT_FILE), sidecar_files::MAX_RESULT_BYTES).ok()??;
    let value: serde_json::Value = serde_json::from_slice(sidecar_files::strip_bom(&bytes)).ok()?;
    value.is_object().then_some(value)
}

/// The translated PDF of `stem` in `out_dir`, if it is still on disk.
fn output_in(out_dir: &Path, stem: &str) -> Option<String> {
    let p = out_dir.join(format!("{stem}.vi.mono.pdf"));
    p.is_file().then(|| p.to_string_lossy().into_owned())
}

/// Translation next to `pdf`: a `<name>-vi/` directory with a `result.json` in the current format (`ResultState::Current`) and the
/// translated PDF still on disk. Its path is computed from the current directory, not taken from `outputs` (the directory may have
/// been moved).
pub fn probe(pdf: &Path) -> Option<Probe> {
    let stem = stem_of(pdf)?;
    let out_dir = pdf.parent()?.join(format!("{stem}-vi"));
    let result = read_result(&out_dir)?;
    if result_state(&out_dir, &result) != ResultState::Current {
        return None;
    }
    let mono = output_in(&out_dir, &stem)?;
    Some(Probe { result, out_dir: out_dir.to_string_lossy().into_owned(), mono })
}

/// Contents of `recents.json` as read: the readable items, the items this version cannot read (kept verbatim to be written back), and
/// a flag telling whether the whole file is broken (not a JSON array).
#[derive(Debug, Default)]
struct Stored {
    entries: Vec<RecentEntry>,
    unreadable: Vec<serde_json::Value>,
    damaged: bool,
}

/// Reads `recents.json`. No file: an empty list. File cannot be read (permissions, disk error): an error, so nobody overwrites it.
fn read_stored(path: &Path) -> Result<Stored, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Stored::default()),
        Err(e) => return Err(format!("Không đọc được {}: {e}", path.display())),
    };
    let items = match serde_json::from_slice::<Vec<serde_json::Value>>(sidecar_files::strip_bom(&bytes)) {
        Ok(items) => items,
        Err(e) => {
            eprintln!("cảnh báo: {} hỏng ({e}), bắt đầu với danh sách trống", path.display());
            return Ok(Stored { damaged: true, ..Stored::default() });
        }
    };
    // Each item is read on its own: one item this version cannot read (hand-edited, a newer app version added a state) does not empty the library,
    // and it is written back verbatim on the next write.
    let mut stored = Stored::default();
    for item in items {
        match serde_json::from_value::<RecentEntry>(item.clone()) {
            Ok(entry) => stored.entries.push(entry),
            Err(e) => {
                eprintln!("cảnh báo: bỏ qua một mục không đọc được trong {} ({e}), mục vẫn được giữ trong file", path.display());
                stored.unreadable.push(item);
            }
        }
    }
    Ok(stored)
}

/// Reads the list; a broken or unreadable file gives an empty list and a logged warning, never a broken app.
pub fn read_recents(path: &Path) -> Vec<RecentEntry> {
    read_stored(path).map(|s| s.entries).unwrap_or_else(|e| {
        eprintln!("cảnh báo: {e}");
        Vec::new()
    })
}

#[cfg(test)]
fn write_recents(path: &Path, list: &[RecentEntry]) -> Result<(), String> {
    write_json(path, list)
}

/// Writes the readable items, then the unreadable items still kept. An unreadable item with the same `pdf` as a readable item
/// is dropped: the new item has replaced it.
fn write_stored(path: &Path, entries: &[RecentEntry], unreadable: Vec<serde_json::Value>) -> Result<(), String> {
    let mut items = entries.iter().map(serde_json::to_value).collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    let replaced = |item: &serde_json::Value| item.get("pdf").and_then(|p| p.as_str()).is_some_and(|p| entries.iter().any(|e| e.pdf == p));
    items.extend(unreadable.into_iter().filter(|item| !replaced(item)));
    write_json(path, &items)
}

fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    // Write to a temp file, then rename, so a power loss halfway does not corrupt the list.
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Moves the item to the top, dropping items with the same original path. No limit on the number of items: this list is the app's library (every document
/// translated or opened in the app), and users remove items themselves with the Forget button. The page being read (`last_page`, `last_read_at`) is managed by the app
/// through `set_last_page`: an existing item always keeps its stored values, even when the incoming item carries another page (the UI may send back
/// a copy of the list older than the last `set_last_page`).
pub fn upsert(list: &mut Vec<RecentEntry>, mut entry: RecentEntry) {
    if let Some(old) = list.iter().find(|e| e.pdf == entry.pdf) {
        entry.last_page = old.last_page;
        entry.last_read_at = old.last_read_at.clone();
        entry.added_at = old.added_at.clone();
    } else {
        // One that comes back after it was taken out keeps its date.
        entry.added_at.get_or_insert_with(now_iso);
    }
    list.retain(|e| e.pdf != entry.pdf);
    list.insert(0, entry);
}

/// What `relink` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relink {
    Done,
    /// The item was translated but no translation sits next to the chosen file: nothing changed, the user decides.
    NoTranslation,
}

/// The user points at the new place of an original that was moved. The item keeps its place in the library (when it was added, the page
/// being read, titles); the translation is taken only from `<name>-vi/` next to the new file (`probe`), like any other item. With no
/// translation there, the item becomes "not translated" only when `untranslated` says so.
pub fn relink(list: &mut [RecentEntry], old_pdf: &str, new_pdf: &str, untranslated: bool) -> Result<Relink, String> {
    let new = Path::new(new_pdf);
    if !new.is_absolute() || !new.is_file() || !new.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return Err("Hãy chọn một file PDF.".into());
    }
    if list.iter().any(|e| e.pdf == new_pdf && e.pdf != old_pdf) {
        return Err("File này đã có trong thư viện.".into());
    }
    let found = probe(new);
    let out_dir = expected_out_dir(new_pdf, None).ok_or("Đường dẫn không hợp lệ.")?;
    let entry = list.iter_mut().find(|e| e.pdf == old_pdf).ok_or("Bài này không còn trong thư viện.")?;
    if found.is_none() && entry.status != RecentStatus::New && !untranslated {
        return Ok(Relink::NoTranslation);
    }
    entry.pdf = new_pdf.to_string();
    match found {
        Some(found) => {
            entry.out_dir = found.out_dir;
            entry.status = RecentStatus::Ok;
        }
        None => {
            entry.out_dir = out_dir.to_string_lossy().into_owned();
            entry.status = RecentStatus::New;
            entry.model = None;
            entry.pages = None;
        }
    }
    Ok(Relink::Done)
}

/// Sets the page being read on the item matching `pdf`, clamped to `1..=total_pages`. Without a matching item it does nothing (no new item is created);
/// the order does not change. Returns true if an item was modified.
pub fn set_last_page_in(list: &mut [RecentEntry], pdf: &str, page: u32, now: String) -> bool {
    let Some(entry) = list.iter_mut().find(|e| e.pdf == pdf) else {
        return false;
    };
    let max = entry.total_pages.unwrap_or(u32::MAX).max(1);
    entry.last_page = Some(page.clamp(1, max));
    entry.last_read_at = Some(now);
    true
}

/// State and title taken from the `result.json` currently in the item's `out_dir` (overriding the stored values, since the directory may have
/// been retranslated outside the app); without a `result.json`, keep the stored state (`new`, or `error` when the translation failed before
/// writing `result.json`).
fn view_of(mut entry: RecentEntry) -> RecentView {
    let pdf = PathBuf::from(&entry.pdf);
    let out_dir = PathBuf::from(&entry.out_dir);
    let mut outputs_exist = false;
    if let Some(result) = read_result(&out_dir) {
        entry.status = match result_state(&out_dir, &result) {
            ResultState::Current => {
                outputs_exist = stem_of(&pdf).and_then(|s| output_in(&out_dir, &s)).is_some();
                RecentStatus::Ok
            }
            ResultState::Failed => RecentStatus::Error,
            ResultState::Outdated => RecentStatus::NeedsRetranslate,
        };
        entry.title = title_field(&result, "title").or(entry.title);
        entry.title_vi = title_field(&result, "title_vi").or(entry.title_vi);
    }
    RecentView { pdf_exists: pdf.is_file(), outputs_exist, entry }
}

/// Local time as ISO 8601 with a time zone, as the core writes it (`2026-11-24T13:35:00+07:00`).
pub fn now_iso() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// `out_dir` of a library item coming from the interface: only accepts the directory Rust derives from `pdf` itself (`<name>-vi/` next to the
/// original, like the core) or a directory already known in this session (`known`, not counting `recents.json` itself). A library item makes
/// a directory "known" in later sessions (`sidecar_files::recent_dirs`), so the interface must not get to choose it.
pub fn check_recent_entry(entry: &RecentEntry, known: impl IntoIterator<Item = PathBuf>) -> Result<(), String> {
    let out = Path::new(&entry.out_dir);
    if !Path::new(&entry.pdf).is_absolute() || !out.is_absolute() {
        return Err("Mục thư viện có đường dẫn không hợp lệ.".into());
    }
    let expected = expected_out_dir(&entry.pdf, None);
    if expected.is_some_and(|e| same_dir(&e, out)) || known.into_iter().any(|k| same_dir(&k, out)) {
        return Ok(());
    }
    Err(format!("{} không phải thư mục bản dịch của {}.", entry.out_dir, entry.pdf))
}

/// Same directory: compares canonicalized paths if both are still on disk (`/tmp` and `/private/tmp`, trailing `/`),
/// otherwise compares them verbatim.
fn same_dir(a: &Path, b: &Path) -> bool {
    match (dunce::canonicalize(a), dunce::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Every read-modify-write of `recents.json` goes through this lock: commands run concurrently on background threads and must not overwrite
/// each other or share the temp file at the same time.
static RECENTS_LOCK: Mutex<()> = Mutex::new(());

/// Read-modify-write of `recents.json`. Unreadable items are written back verbatim; a fully broken file is copied to `recents.json.corrupt`
/// before it is replaced (if the copy fails, nothing is written), so the library is never lost to a single write.
fn update_recents(path: &Path, change: impl FnOnce(&mut Vec<RecentEntry>)) -> Result<(), String> {
    let _guard = RECENTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Stored { mut entries, unreadable, damaged } = read_stored(path)?;
    if damaged {
        let backup = path.with_extension("json.corrupt");
        fs::copy(path, &backup).map_err(|e| format!("Không chép được {} hỏng sang {}: {e}", path.display(), backup.display()))?;
    }
    change(&mut entries);
    write_stored(path, &entries, unreadable)
}

/// Shown (as the question's error) when a whole-book question has no original PDF to index.
pub const NO_SOURCE_PDF: &str = "Không mở được file PDF gốc của sách này. Hãy mở lại sách từ file PDF gốc (hoặc từ Thư viện) rồi hỏi lại.";
const MAX_SOURCE_PDFS: usize = 256;

/// (original PDF, translation directory) pairs opened in this session through `probe_translation`. The interface never names the PDF of a
/// whole-book question: Rust takes it from here or from the library, and only when the directory is that PDF's derived `<name>-vi/`.
#[derive(Default)]
pub struct SourcePdfs(Mutex<Vec<(PathBuf, PathBuf)>>);

impl SourcePdfs {
    pub fn remember(&self, pdf: &Path, out_dir: &Path) {
        if !pdf.is_absolute() || !out_dir.is_absolute() {
            return;
        }
        let mut list = self.0.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|(p, _)| p != pdf);
        list.push((pdf.to_path_buf(), out_dir.to_path_buf()));
        if list.len() > MAX_SOURCE_PDFS {
            list.remove(0);
        }
    }

    pub fn snapshot(&self) -> Vec<(PathBuf, PathBuf)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// `pdf` is the original of `out_dir`: an absolute path to an existing file whose derived translation directory (`<name>-vi/` next to it, as
/// `probe` and the core compute it) is `out_dir`.
pub fn is_source_of(pdf: &Path, out_dir: &Path) -> bool {
    pdf.is_absolute() && pdf.is_file() && pdf.to_str().and_then(|p| expected_out_dir(p, None)).is_some_and(|derived| same_dir(&derived, out_dir))
}

/// The first candidate pair naming `out_dir` whose PDF passes `is_source_of`; later pairs are tried when an earlier PDF was moved or deleted.
pub fn pick_source_pdf(candidates: impl IntoIterator<Item = (PathBuf, PathBuf)>, out_dir: &Path) -> Option<PathBuf> {
    candidates.into_iter().filter(|(_, dir)| same_dir(dir, out_dir)).map(|(pdf, _)| pdf).find(|pdf| is_source_of(pdf, out_dir))
}

/// Keeps only items that pass the same check as when they were added (the translation directory must be derived from the PDF or already known).
/// Old items in `recents.json`, hand-edited or written before this check existed, are hidden from the library but not removed from the file.
pub fn trusted(list: Vec<RecentEntry>, known: &[PathBuf]) -> Vec<RecentEntry> {
    list.into_iter().filter(|e| check_recent_entry(e, known.iter().cloned()).is_ok()).collect()
}

impl Backend {
    /// The library as `list_recents` shows it.
    pub(crate) fn trusted_recents(&self) -> Vec<RecentEntry> {
        trusted(read_recents(&self.dirs.recents_file()), &self.known.snapshot())
    }

    /// A probed translation becomes a "known" directory of this session, so the file commands next to the translation accept it; the PDF it
    /// was probed from is remembered as that directory's original (whole-book questions index it).
    pub async fn probe_translation(&self, pdf_path: String) -> Result<Option<Probe>, String> {
        let pdf = PathBuf::from(&pdf_path);
        let found = blocking(move || Ok(probe(Path::new(&pdf_path)))).await?;
        if let Some(found) = &found {
            self.known.remember(Path::new(&found.out_dir));
            self.sources.remember(&pdf, Path::new(&found.out_dir));
        }
        Ok(found)
    }

    /// Original PDF of the translation directory `out_dir` (already checked by `known_out_dir`): this session's probed pairs first, then the
    /// library items.
    pub(crate) fn source_pdf_for(&self, out_dir: &Path) -> Result<PathBuf, String> {
        let session = self.sources.snapshot();
        let library = read_recents(&self.dirs.recents_file()).into_iter().map(|e| (PathBuf::from(e.pdf), PathBuf::from(e.out_dir)));
        pick_source_pdf(session.into_iter().chain(library), out_dir).ok_or_else(|| NO_SOURCE_PDF.to_string())
    }

    pub async fn list_recents(&self) -> Result<Vec<RecentView>, String> {
        let app = self.clone();
        blocking(move || Ok(app.trusted_recents().into_iter().map(view_of).collect())).await
    }

    /// The library item of one document. Reads the files of no other one: they may be in a folder the app is not allowed to read yet.
    pub async fn known_recent(&self, pdf: String) -> Result<Option<RecentEntry>, String> {
        let app = self.clone();
        blocking(move || {
            let list = read_recents(&app.dirs.recents_file()).into_iter().filter(|entry| entry.pdf == pdf).collect();
            Ok(trusted(list, &app.known.snapshot()).into_iter().next().map(|entry| view_of(entry).entry))
        })
        .await
    }

    pub async fn add_recent(&self, mut entry: RecentEntry) -> Result<(), String> {
        entry.title = entry.title.as_deref().and_then(clean_title);
        entry.title_vi = entry.title_vi.as_deref().and_then(clean_title);
        let app = self.clone();
        blocking(move || {
            check_recent_entry(&entry, app.known.snapshot())?;
            update_recents(&app.dirs.recents_file(), |list| upsert(list, entry))
        })
        .await
    }

    pub async fn relink_recent(&self, old_pdf: String, new_pdf: String, untranslated: bool) -> Result<Relink, String> {
        let path = self.dirs.recents_file();
        blocking(move || {
            let mut outcome = Err("Bài này không còn trong thư viện.".to_string());
            update_recents(&path, |list| outcome = relink(list, &old_pdf, &new_pdf, untranslated))?;
            outcome
        })
        .await
    }

    /// Remembers the page being read for an item already in the library. Takes no `out_dir` and creates no new item, so it cannot widen the
    /// set of "known" directories (`recent_dirs`).
    pub async fn set_last_page(&self, pdf: String, page: u32) -> Result<bool, String> {
        let path = self.dirs.recents_file();
        blocking(move || {
            let mut changed = false;
            update_recents(&path, |list| changed = set_last_page_in(list, &pdf, page, now_iso()))?;
            Ok(changed)
        })
        .await
    }

    pub async fn remove_recent(&self, pdf: String) -> Result<(), String> {
        let path = self.dirs.recents_file();
        blocking(move || update_recents(&path, |list| list.retain(|e| e.pdf != pdf))).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("twinlex-recents-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    struct Silent;

    impl crate::assist::Sink for Silent {
        fn event(&self, _: serde_json::Value) {}
        fn state(&self, _: crate::assist::StateMsg) {}
    }

    #[test]
    fn one_document_is_found_without_the_others() {
        let home = scratch("one");
        let dirs = crate::backend::AppDirs { data: home.clone(), local_data: home.join("local"), config: home.join("config") };
        let backend = Backend::new(dirs, std::sync::Arc::new(Silent));
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let disk = if cfg!(windows) { "C:" } else { "" }; // an absolute path names its drive there
        let at = |pdf: &str, out_dir: &str| RecentEntry { out_dir: format!("{disk}{out_dir}"), ..entry(&format!("{disk}{pdf}")) };
        let list = [at("/a.pdf", "/a-vi"), at("/b.pdf", "/b-vi"), at("/c.pdf", "/elsewhere")];
        fs::write(backend.dirs.recents_file(), serde_json::to_vec(&list).unwrap()).unwrap();
        let found = |pdf: &str| runtime.block_on(backend.known_recent(format!("{disk}{pdf}"))).unwrap().map(|entry| entry.pdf);
        assert_eq!(found("/b.pdf"), Some(format!("{disk}/b.pdf")));
        assert_eq!((found("/c.pdf"), found("/d.pdf")), (None, None));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn an_item_is_made_from_the_result_of_a_translation() {
        let mut result = serde_json::json!({
            "out_dir": "/a/b-vi", "finished_at": "2027-01-01T00:00:00Z", "status": "ok", "total_pages": 12, "model": "m", "pages": "1-3", "title": "B",
        });
        let entry = RecentEntry::translated("/a/b.pdf", &result).unwrap();
        assert_eq!((entry.out_dir.as_str(), entry.total_pages, entry.pages.as_deref()), ("/a/b-vi", Some(12), Some("1-3")));
        assert!(entry.status == RecentStatus::Ok && entry.title.as_deref() == Some("B") && entry.title_vi.is_none());
        result["status"] = "error".into();
        assert!(RecentEntry::translated("/a/b.pdf", &result).unwrap().status == RecentStatus::Error);
        result.as_object_mut().unwrap().remove("out_dir");
        assert!(RecentEntry::translated("/a/b.pdf", &result).is_none());
    }

    #[test]
    fn opening_a_pdf_again_keeps_what_the_library_knows() {
        let new = RecentEntry::untranslated("/a/b.pdf", None).unwrap();
        assert!(new.status == RecentStatus::New && new.out_dir.ends_with("b-vi"));
        let known = RecentEntry { last_page: Some(7), opened_at: "2020".into(), ..new };
        let again = RecentEntry::untranslated("/a/b.pdf", Some(known)).unwrap();
        assert_eq!(again.last_page, Some(7));
        assert_ne!(again.opened_at, "2020");
    }

    #[test]
    fn source_pdf_only_from_a_pair_whose_directory_derives_from_the_pdf() {
        let root = scratch("source-pdf");
        let pdf = root.join("sách hay.pdf");
        fs::write(&pdf, b"%PDF-1.7").unwrap();
        let out = root.join("sách hay-vi");
        fs::create_dir_all(&out).unwrap();
        let other = root.join("khác.pdf");
        fs::write(&other, b"%PDF-1.7").unwrap();
        let gone = root.join("đã xóa.pdf");

        assert_eq!(pick_source_pdf([(pdf.clone(), out.clone())], &out), Some(pdf.clone()));
        // a trailing separator or another spelling of the same directory still matches
        assert_eq!(pick_source_pdf([(pdf.clone(), PathBuf::from(format!("{}/", out.display())))], &out), Some(pdf.clone()));
        // a pair naming another PDF for this directory is refused: the directory is not that PDF's `<name>-vi/`
        assert_eq!(pick_source_pdf([(other.clone(), out.clone())], &out), None);
        // a moved or deleted PDF is skipped and the next pair is tried
        assert_eq!(pick_source_pdf([(gone, out.clone()), (pdf.clone(), out.clone())], &out), Some(pdf.clone()));
        // pairs of other directories, relative paths, and no pair at all
        assert_eq!(pick_source_pdf([(other.clone(), root.join("khác-vi"))], &out), None);
        assert_eq!(pick_source_pdf([(PathBuf::from("sách hay.pdf"), out.clone())], &out), None);
        assert_eq!(pick_source_pdf([], &out), None);
        assert!(!is_source_of(&out, &out), "a directory is not a PDF");

        let pairs = SourcePdfs::default();
        pairs.remember(&pdf, &out);
        pairs.remember(&pdf, &out);
        pairs.remember(Path::new("relative.pdf"), &out);
        assert_eq!(pairs.snapshot(), vec![(pdf.clone(), out.clone())]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn upsert_sets_added_at_once_and_leaves_old_items_alone() {
        let mut list = Vec::new();
        upsert(&mut list, entry("/a/x.pdf"));
        let added = list[0].added_at.clone();
        assert!(added.is_some());
        upsert(&mut list, entry("/a/x.pdf"));
        assert_eq!(list[0].added_at, added);
        // written by an older version: no date, and translating again does not invent one
        let mut list = vec![entry("/a/old.pdf")];
        upsert(&mut list, entry("/a/old.pdf"));
        assert_eq!(list[0].added_at, None);
        assert!(!serde_json::to_string(&list[0]).unwrap().contains("added_at"));
    }

    #[test]
    fn relink_takes_only_a_translation_next_to_the_new_file() {
        let root = scratch("relink");
        let moved = root.join("moved");
        fs::create_dir_all(&moved).unwrap();
        let old = root.join("paper.pdf").to_string_lossy().into_owned();
        let new = moved.join("paper.pdf");
        fs::write(&new, b"%PDF-1.7").unwrap();
        let new = new.to_string_lossy().into_owned();
        let other = root.join("other.pdf");
        fs::write(&other, b"%PDF-1.7").unwrap();
        let other = other.to_string_lossy().into_owned();
        let start = || {
            let mut kept = entry(&old);
            kept.last_page = Some(5);
            kept.added_at = Some("2026-01-01T00:00:00+07:00".into());
            vec![kept, entry(&other)]
        };

        // only the PDF was moved: nothing changes until the user says so
        let mut list = start();
        assert_eq!(relink(&mut list, &old, &new, false), Ok(Relink::NoTranslation));
        assert_eq!(list, start());
        assert_eq!(relink(&mut list, &old, &new, true), Ok(Relink::Done));
        assert_eq!((list[0].status, list[0].last_page, list[0].added_at.as_deref()), (RecentStatus::New, Some(5), Some("2026-01-01T00:00:00+07:00")));

        // the translation moved along
        let out = moved.join("paper-vi");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("result.json"), r#"{"status":"ok","finished_at":"2026-11-20T00:00:00+07:00","paragraph_map_error":"x"}"#).unwrap();
        fs::write(out.join("paper.vi.mono.pdf"), b"%PDF-1.7").unwrap();
        let mut list = start();
        assert_eq!(relink(&mut list, &old, &new, false), Ok(Relink::Done));
        assert_eq!((list[0].pdf.as_str(), list[0].status), (new.as_str(), RecentStatus::Ok));
        assert!(same_dir(Path::new(&list[0].out_dir), &out));

        // a file already in the library, a missing file, a file that is no PDF
        assert!(relink(&mut start(), &old, &other, true).is_err());
        assert!(relink(&mut start(), &old, &root.join("gone.pdf").to_string_lossy(), true).is_err());
        assert!(relink(&mut start(), &old, &out.join("result.json").to_string_lossy(), true).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    fn entry(pdf: &str) -> RecentEntry {
        RecentEntry {
            pdf: pdf.into(),
            out_dir: format!("{pdf}-vi"),
            date: "2026-11-20T00:00:00+07:00".into(),
            total_pages: Some(16),
            model: Some("openai/stub".into()),
            pages: None,
            status: RecentStatus::Ok,
            opened_at: "2026-11-20T00:00:00+07:00".into(),
            last_page: None,
            last_read_at: None,
            title: None,
            title_vi: None,
            added_at: None,
        }
    }

    /// A translation in the core's current format: `status`, `finished_at` and `paragraphs.json`.
    fn translated(dir: &Path, status: Option<&str>, files: &[&str]) -> PathBuf {
        write_translation(dir, status, files, serde_json::json!({}))
    }

    fn write_translation(dir: &Path, status: Option<&str>, files: &[&str], extra: serde_json::Value) -> PathBuf {
        let pdf = dir.join("bài báo.pdf");
        fs::write(&pdf, b"%PDF").unwrap();
        let out = dir.join("bài báo-vi");
        fs::create_dir_all(&out).unwrap();
        let mut result = serde_json::json!({"outputs": [], "model": "m", "finished_at": "2026-11-24T10:00:00+07:00"});
        if let Some(s) = status {
            result["status"] = s.into();
        }
        for (k, v) in extra.as_object().unwrap() {
            if v.is_null() {
                result.as_object_mut().unwrap().remove(k);
            } else {
                result[k] = v.clone();
            }
        }
        fs::write(out.join("result.json"), result.to_string()).unwrap();
        fs::write(out.join(sidecar_files::PARAGRAPHS_FILE), r#"{"version":1,"paragraphs":[]}"#).unwrap();
        for f in files {
            fs::write(out.join(f), b"%PDF").unwrap();
        }
        pdf
    }

    #[test]
    fn probe_finds_a_translation_next_to_the_pdf_even_with_accents_and_spaces() {
        let dir = scratch("probe");
        let pdf = translated(&dir, Some("ok"), &["bài báo.vi.mono.pdf"]);
        let p = probe(&pdf).expect("có bản dịch");
        assert!(p.mono.ends_with("bài báo.vi.mono.pdf"));
    }

    #[test]
    fn probe_and_listing_classify_results_by_the_current_format() {
        let mono = ["bài báo.vi.mono.pdf"];
        // Missing status or finished_at: needs retranslating, cannot be opened.
        for (name, status, extra) in [("nostatus", None, serde_json::json!({})), ("nofinish", Some("ok"), serde_json::json!({"finished_at": null}))] {
            let dir = scratch(name);
            let pdf = write_translation(&dir, status, &mono, extra);
            assert!(probe(&pdf).is_none(), "{name}");
            let mut e = entry(&pdf.to_string_lossy());
            e.out_dir = dir.join("bài báo-vi").to_string_lossy().into_owned();
            let v = view_of(e);
            assert_eq!(v.entry.status, RecentStatus::NeedsRetranslate, "{name}");
            assert!(!v.outputs_exist);
        }
        // Missing paragraphs.json: without a reason it needs retranslating; with `paragraph_map_error` it is still readable.
        let dir = scratch("nomap");
        let pdf = translated(&dir, Some("ok"), &mono);
        fs::remove_file(dir.join("bài báo-vi").join(sidecar_files::PARAGRAPHS_FILE)).unwrap();
        assert!(probe(&pdf).is_none());
        let dir = scratch("maperror");
        let pdf = write_translation(&dir, Some("ok"), &mono, serde_json::json!({"paragraph_map_error": "BabelDOC không trả IL"}));
        fs::remove_file(dir.join("bài báo-vi").join(sidecar_files::PARAGRAPHS_FILE)).unwrap();
        assert!(probe(&pdf).is_some());
        // Failed translation: the library item reports an error.
        let dir = scratch("failedrun");
        let pdf = translated(&dir, Some("error"), &mono);
        let mut e = entry(&pdf.to_string_lossy());
        e.out_dir = dir.join("bài báo-vi").to_string_lossy().into_owned();
        assert_eq!(view_of(e).entry.status, RecentStatus::Error);
    }

    #[test]
    fn new_entries_keep_their_status_until_a_result_exists() {
        let dir = scratch("newentry");
        let pdf = dir.join("chưa dịch.pdf");
        fs::write(&pdf, b"%PDF").unwrap();
        let mut e = entry(&pdf.to_string_lossy());
        e.status = RecentStatus::New;
        let v = view_of(e);
        assert_eq!(v.entry.status, RecentStatus::New);
        assert!(v.pdf_exists && !v.outputs_exist);
    }

    #[test]
    fn titles_come_from_the_result_and_are_cleaned() {
        assert_eq!(clean_title("  Attention\u{202E}  Is\nAll  "), Some("Attention  Is All".into()));
        assert_eq!(clean_title("\u{2066}\u{2069}\t"), None);
        assert_eq!(clean_title(&"x".repeat(400)).unwrap().chars().count(), 300);
        let dir = scratch("title");
        let pdf = write_translation(&dir, Some("ok"), &["bài báo.vi.mono.pdf"], serde_json::json!({"title": "BERT\u{202E}: Pre-training", "title_vi": "BERT: Huấn luyện trước"}));
        let mut e = entry(&pdf.to_string_lossy());
        e.out_dir = dir.join("bài báo-vi").to_string_lossy().into_owned();
        e.title = Some("tên cũ".into());
        let v = view_of(e);
        assert_eq!(v.entry.title.as_deref(), Some("BERT: Pre-training"));
        assert_eq!(v.entry.title_vi.as_deref(), Some("BERT: Huấn luyện trước"));
    }

    #[test]
    fn adding_again_after_set_last_page_keeps_the_page() {
        let mut list = vec![entry("/a.pdf"), entry("/b.pdf")];
        assert!(set_last_page_in(&mut list, "/b.pdf", 7, "2026-11-24T10:00:00+07:00".into()));
        assert_eq!(list[1].pdf, "/b.pdf", "đổi trang không đổi thứ tự");
        upsert(&mut list, entry("/b.pdf"));
        assert_eq!(list[0].pdf, "/b.pdf");
        assert_eq!(list[0].last_page, Some(7));
        assert_eq!(list[0].last_read_at.as_deref(), Some("2026-11-24T10:00:00+07:00"));
        // The incoming item carries an older page (the UI's list was not re-read after set_last_page): keep the stored page.
        let mut stale = entry("/b.pdf");
        stale.last_page = Some(2);
        stale.last_read_at = Some("2026-11-20T00:00:00+07:00".into());
        upsert(&mut list, stale);
        assert_eq!(list[0].last_page, Some(7));
        assert_eq!(list[0].last_read_at.as_deref(), Some("2026-11-24T10:00:00+07:00"));
    }

    #[test]
    fn stale_last_page_from_the_interface_does_not_overwrite_the_saved_one_on_disk() {
        let dir = scratch("stalepage");
        let path = dir.join("recents.json");
        update_recents(&path, |list| upsert(list, entry("/a.pdf"))).unwrap();
        update_recents(&path, |list| assert!(set_last_page_in(list, "/a.pdf", 12, "t2".into()))).unwrap();
        let mut stale = entry("/a.pdf");
        stale.last_page = Some(3);
        stale.last_read_at = Some("t1".into());
        update_recents(&path, |list| upsert(list, stale)).unwrap();
        let list = read_recents(&path);
        assert_eq!((list[0].last_page, list[0].last_read_at.as_deref()), (Some(12), Some("t2")));
    }

    #[test]
    fn unreadable_entries_survive_later_writes_unchanged() {
        let dir = scratch("unreadable");
        let path = dir.join("recents.json");
        let future = serde_json::json!({"pdf": "/tương lai.pdf", "out_dir": "/tương lai-vi", "date": "d", "total_pages": 4, "model": null, "pages": null, "status": "queued_remote", "opened_at": "o", "extra": {"x": 1}});
        let good = serde_json::to_value(entry("/a.pdf")).unwrap();
        fs::write(&path, serde_json::to_string(&vec![future.clone(), good]).unwrap()).unwrap();
        assert_eq!(without_added_at(read_recents(&path)), vec![entry("/a.pdf")]);
        update_recents(&path, |list| assert!(set_last_page_in(list, "/a.pdf", 2, "t".into()))).unwrap();
        update_recents(&path, |list| upsert(list, entry("/b.pdf"))).unwrap();
        update_recents(&path, |list| list.retain(|e| e.pdf != "/b.pdf")).unwrap();
        let raw: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw.len(), 2);
        assert!(raw.contains(&future), "mục không đọc được còn nguyên văn");
        assert_eq!(read_recents(&path)[0].last_page, Some(2));
        // Adding the same PDF again as a readable item: the new item replaces the old one instead of becoming two items.
        update_recents(&path, |list| upsert(list, entry("/tương lai.pdf"))).unwrap();
        let raw: Vec<serde_json::Value> = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw.iter().filter(|i| i["pdf"] == "/tương lai.pdf").count(), 1);
        assert!(!raw.contains(&future));
    }

    /// `upsert` stamps the time a new item was added; drop it to compare the rest.
    fn without_added_at(list: Vec<RecentEntry>) -> Vec<RecentEntry> {
        list.into_iter().map(|e| RecentEntry { added_at: None, ..e }).collect()
    }

    #[test]
    fn a_corrupt_file_is_backed_up_before_the_first_write() {
        let dir = scratch("backup");
        let path = dir.join("recents.json");
        fs::write(&path, "[{ hỏng").unwrap();
        update_recents(&path, |list| upsert(list, entry("/a.pdf"))).unwrap();
        assert_eq!(fs::read_to_string(dir.join("recents.json.corrupt")).unwrap(), "[{ hỏng");
        assert_eq!(without_added_at(read_recents(&path)), vec![entry("/a.pdf")]);
    }

    #[test]
    fn set_last_page_clamps_and_never_adds_entries() {
        let mut list = vec![entry("/a.pdf")];
        assert!(!set_last_page_in(&mut list, "/la.pdf", 3, "t".into()));
        assert_eq!(list.len(), 1);
        set_last_page_in(&mut list, "/a.pdf", 99, "t".into());
        assert_eq!(list[0].last_page, Some(16), "chặn ở total_pages");
        set_last_page_in(&mut list, "/a.pdf", 0, "t".into());
        assert_eq!(list[0].last_page, Some(1));
        list[0].total_pages = None;
        set_last_page_in(&mut list, "/a.pdf", 500, "t".into());
        assert_eq!(list[0].last_page, Some(500));
    }

    #[test]
    fn recents_without_the_new_fields_still_load_and_bad_items_are_skipped() {
        let dir = scratch("oldfields");
        let path = dir.join("recents.json");
        let text = r#"[
            {"pdf": "/a.pdf", "out_dir": "/a-vi", "date": "d", "total_pages": 3, "model": null, "pages": null, "status": "ok", "opened_at": "o"},
            {"pdf": "/b.pdf", "out_dir": "/b-vi", "date": "d", "total_pages": null, "model": null, "pages": null, "status": "không rõ", "opened_at": "o"},
            {"pdf": "/c.pdf", "out_dir": "/c-vi", "date": "d", "total_pages": null, "model": null, "pages": null, "status": "new", "opened_at": "o", "last_page": 2}
        ]"#;
        fs::write(&path, text).unwrap();
        let list = read_recents(&path);
        assert_eq!(list.iter().map(|e| e.pdf.as_str()).collect::<Vec<_>>(), ["/a.pdf", "/c.pdf"]);
        assert_eq!((list[0].last_page, list[0].title.clone()), (None, None));
        assert_eq!((list[1].status, list[1].last_page), (RecentStatus::New, Some(2)));
    }

    #[test]
    fn probe_ignores_missing_outputs_and_non_ok_status() {
        let dir = scratch("missing");
        assert!(probe(&translated(&dir, Some("ok"), &[])).is_none(), "thiếu file kết quả");
        let dir = scratch("cancelled");
        assert!(probe(&translated(&dir, Some("cancelled"), &["bài báo.vi.mono.pdf"])).is_none());
        let dir = scratch("none");
        assert!(probe(&dir.join("khong-co.pdf")).is_none());
    }

    #[test]
    fn corrupt_recents_file_gives_an_empty_list_and_can_be_rewritten() {
        let dir = scratch("corrupt");
        let path = dir.join("recents.json");
        fs::write(&path, "{ không phải json").unwrap();
        assert!(read_recents(&path).is_empty());
        let mut list = read_recents(&path);
        upsert(&mut list, entry("/a.pdf"));
        write_recents(&path, &list).unwrap();
        assert_eq!(without_added_at(read_recents(&path)), vec![entry("/a.pdf")]);
    }

    #[test]
    fn upsert_moves_to_front_dedupes_and_keeps_everything() {
        let mut list = Vec::new();
        for i in 0..300 {
            upsert(&mut list, entry(&format!("/{i}.pdf")));
        }
        assert_eq!(list.len(), 300, "thư viện không giới hạn số mục");
        assert_eq!(list[0].pdf, "/299.pdf");
        assert_eq!(list[299].pdf, "/0.pdf", "mục cũ nhất vẫn còn");
        upsert(&mut list, entry("/30.pdf"));
        assert_eq!(list[0].pdf, "/30.pdf");
        assert_eq!(list.len(), 300);
        assert_eq!(list.iter().filter(|e| e.pdf == "/30.pdf").count(), 1);
    }

    #[test]
    fn large_library_round_trips_through_the_file() {
        let dir = scratch("large");
        let path = dir.join("recents.json");
        let list: Vec<RecentEntry> = (0..500).map(|i| entry(&format!("/thư viện/{i}.pdf"))).collect();
        write_recents(&path, &list).unwrap();
        assert_eq!(read_recents(&path), list);
    }

    #[test]
    fn listing_hides_old_entries_that_fail_the_check_without_deleting_them() {
        let dir = scratch("trusted");
        let pdf = translated(&dir, Some("ok"), &["bài báo.vi.mono.pdf"]);
        let mut good = entry(&pdf.to_string_lossy());
        good.out_dir = dir.join("bài báo-vi").to_string_lossy().into_owned();
        let mut planted = entry(&dir.join("khác.pdf").to_string_lossy());
        planted.out_dir = "/".into();
        let mut moved = entry(&dir.join("đã dời.pdf").to_string_lossy());
        moved.out_dir = dir.join("nơi khác").to_string_lossy().into_owned();
        let kept = trusted(vec![planted.clone(), good.clone(), moved.clone()], &[]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].pdf, good.pdf);
        // a directory already known in this session is kept
        assert_eq!(trusted(vec![moved.clone()], &[dir.join("nơi khác")]).len(), 1);
        // listing does not modify the recents.json file
        let path = dir.join("recents.json");
        write_recents(&path, &[planted, good, moved]).unwrap();
        let _ = trusted(read_recents(&path), &[]);
        assert_eq!(read_recents(&path).len(), 3);
    }

    #[test]
    fn recent_entry_only_accepts_the_derived_or_a_known_out_dir() {
        let dir = scratch("check");
        let pdf = translated(&dir, Some("ok"), &["bài báo.vi.mono.pdf"]);
        let mut e = entry(&pdf.to_string_lossy());
        e.out_dir = dir.join("bài báo-vi").to_string_lossy().into_owned();
        assert!(check_recent_entry(&e, vec![]).is_ok(), "thư mục suy ra từ pdf");
        // Same directory, written differently (trailing `/`; `/tmp` is a symlink to `/private/tmp` on macOS).
        e.out_dir = format!("{}/", dir.join("bài báo-vi").display());
        assert!(check_recent_entry(&e, vec![]).is_ok());
        // An arbitrary directory from the interface (for example the user's home directory): rejected, even with an ok result.json.
        let other = dir.join("thư mục lạ");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("result.json"), r#"{"status":"ok"}"#).unwrap();
        e.out_dir = other.to_string_lossy().into_owned();
        assert!(check_recent_entry(&e, vec![]).unwrap_err().contains("không phải thư mục bản dịch"));
        e.out_dir = "/".into();
        assert!(check_recent_entry(&e, vec![]).is_err());
        // A directory already known in this session (for example probed or finished translating) is accepted.
        e.out_dir = other.to_string_lossy().into_owned();
        assert!(check_recent_entry(&e, vec![other.clone()]).is_ok());
        // Relative path: rejected.
        e.out_dir = "bài báo-vi".into();
        assert!(check_recent_entry(&e, vec![PathBuf::from("bài báo-vi")]).is_err());
        let mut rel = entry("bài báo.pdf");
        rel.out_dir = "bài báo-vi".into();
        assert!(check_recent_entry(&rel, vec![]).is_err());
    }

    #[test]
    fn concurrent_updates_do_not_lose_entries() {
        let dir = scratch("concurrent");
        let path = dir.join("recents.json");
        let threads: Vec<_> = (0..16)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || update_recents(&path, |list| upsert(list, entry(&format!("/{i}.pdf")))).unwrap())
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(read_recents(&path).len(), 16);
        update_recents(&path, |list| list.retain(|e| e.pdf != "/3.pdf")).unwrap();
        assert_eq!(read_recents(&path).len(), 15);
    }

    #[test]
    fn view_flags_missing_files() {
        let dir = scratch("view");
        let pdf = translated(&dir, Some("ok"), &["bài báo.vi.mono.pdf"]);
        let mut e = entry(&pdf.to_string_lossy());
        e.out_dir = dir.join("bài báo-vi").to_string_lossy().into_owned();
        let v = view_of(e.clone());
        assert!(v.pdf_exists && v.outputs_exist);
        fs::remove_file(dir.join("bài báo-vi/bài báo.vi.mono.pdf")).unwrap();
        let v = view_of(e);
        assert!(v.pdf_exists && !v.outputs_exist);
        let gone = view_of(entry("/khong/co/file.pdf"));
        assert!(!gone.pdf_exists && !gone.outputs_exist);
    }

    // ----- packages/contracts corpus -----

    use crate::contract_corpus::{assert_decisions, files};

    /// (readable entries, entries kept verbatim, whole file damaged) as `read_stored` sees `bytes`.
    fn stored_of(bytes: &[u8], scratch_name: &str) -> (usize, usize, bool) {
        let path = scratch(scratch_name).join("recents.json");
        fs::write(&path, bytes).unwrap();
        let s = read_stored(&path).unwrap();
        (s.entries.len(), s.unreadable.len(), s.damaged)
    }

    #[test]
    fn library_corpus_is_read_item_by_item_like_before() {
        let decide = |b: &[u8]| stored_of(b, "corpus-recents");
        let decided = [("current.json", (4, 0, false)), ("empty.json", (0, 0, false)), ("older.json", (2, 0, false)), ("unknown-key.json", (1, 0, false))];
        assert_decisions("corpus/recents", &decided, decide);
        assert_decisions("corpus/recents/readable", &[("one-unknown-status.json", (1, 1, false))], decide);
        let decided = [("missing-pdf.json", (0, 1, false)), ("negative-total-pages.json", (0, 1, false)), ("not-an-array.json", (0, 0, true))];
        assert_decisions("corpus-invalid/recents", &decided, decide);
    }

    #[test]
    fn library_file_and_ipc_view_keep_their_bytes() {
        // Read and written back: same bytes (sorted keys, null kept for every unknown value).
        for name in ["current.json", "empty.json"] {
            let bytes = files("corpus/recents")[name].clone();
            let path = scratch("bytes-recents").join("recents.json");
            fs::write(&path, &bytes).unwrap();
            let s = read_stored(&path).unwrap();
            write_stored(&path, &s.entries, s.unreadable).unwrap();
            assert_eq!(String::from_utf8(fs::read(&path).unwrap()).unwrap(), String::from_utf8(bytes).unwrap(), "recents/{name}");
        }
        let mut e = entry("/a.pdf");
        e.total_pages = None;
        e.model = None;
        let path = scratch("bytes-recents-null").join("recents.json");
        write_stored(&path, &[e.clone()], vec![]).unwrap();
        let expected = "[\n  {\n    \"date\": \"2026-11-20T00:00:00+07:00\",\n    \"last_page\": null,\n    \"last_read_at\": null,\n    \"model\": null,\n    \"opened_at\": \"2026-11-20T00:00:00+07:00\",\n    \"out_dir\": \"/a.pdf-vi\",\n    \"pages\": null,\n    \"pdf\": \"/a.pdf\",\n    \"status\": \"ok\",\n    \"title\": null,\n    \"title_vi\": null,\n    \"total_pages\": null\n  }\n]";
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        // What the interface receives: struct order, null for every unknown value, then the two flags.
        let view = RecentView { entry: e, pdf_exists: true, outputs_exist: false };
        let expected = r#"{"pdf":"/a.pdf","out_dir":"/a.pdf-vi","date":"2026-11-20T00:00:00+07:00","total_pages":null,"model":null,"pages":null,"status":"ok","opened_at":"2026-11-20T00:00:00+07:00","last_page":null,"last_read_at":null,"title":null,"title_vi":null,"pdf_exists":true,"outputs_exist":false}"#;
        assert_eq!(serde_json::to_string(&view).unwrap(), expected);
    }

    /// `RecentEntry` stays hand-written (null kept on write); it must still read exactly what the schema's type reads.
    #[test]
    fn hand_written_entry_reads_the_corpus_like_the_generated_type() {
        use crate::contracts::recents as generated;
        let mut compared = 0;
        for rel in ["corpus/recents", "corpus/recents/readable", "corpus-invalid/recents"] {
            for (name, bytes) in files(rel) {
                let Ok(items) = serde_json::from_slice::<Vec<serde_json::Value>>(&bytes) else { continue };
                for item in items {
                    let mine = serde_json::from_value::<RecentEntry>(item.clone()).ok();
                    let theirs = serde_json::from_value::<generated::RecentEntry>(item.clone()).ok().map(|g| {
                        let generated::RecentEntry { date, last_page, last_read_at, model, opened_at, out_dir, pages, pdf, status, title, title_vi, total_pages, added_at } = g;
                        RecentEntry { pdf, out_dir, date, total_pages, model, pages, status, opened_at, last_page, last_read_at, title, title_vi, added_at }
                    });
                    assert_eq!(mine, theirs, "{rel}/{name}: {item}");
                    compared += 1;
                }
            }
        }
        assert!(compared >= 10, "{compared} items");
    }

    #[test]
    fn result_corpus_is_classified_like_before() {
        let dir = scratch("corpus-state");
        let state = |with_map: bool| {
            let dir = dir.clone();
            move |b: &[u8]| {
                let _ = fs::remove_file(dir.join(sidecar_files::PARAGRAPHS_FILE));
                if with_map {
                    fs::write(dir.join(sidecar_files::PARAGRAPHS_FILE), "{}").unwrap();
                }
                serde_json::from_slice::<serde_json::Value>(b).ok().map(|v| result_state(&dir, &v))
            }
        };
        use ResultState::{Current, Failed, Outdated};
        let with_map = [
            ("append.json", Some(Current)),
            ("cancelled.json", Some(Failed)),
            ("error.json", Some(Failed)),
            ("image-pages.json", Some(Current)),
            ("ok.json", Some(Current)),
            ("older-no-segments-source-lang-run-ids.json", Some(Current)),
            ("rebuild-nothing.json", Some(Current)),
            ("rebuild.json", Some(Current)),
            ("scan-figures.json", Some(Current)),
            ("step-errors.json", Some(Current)),
        ];
        assert_decisions("corpus/result", &with_map, state(true));
        assert_decisions("corpus/result/readable", &[("no-status.json", Some(Outdated))], state(true));
        let decided = [("pages-number.json", Some(Current)), ("run-ids-string.json", Some(Current)), ("three-number-figure-box.json", Some(Current)), ("unknown-status.json", Some(Outdated))];
        assert_decisions("corpus-invalid/result", &decided, state(true));
        // Without paragraphs.json only a recorded map error (`step-errors.json`) keeps an ok translation current.
        let without_map = with_map.map(|(n, s)| (n, if s == Some(Current) && n != "step-errors.json" { Some(Outdated) } else { s }));
        assert_decisions("corpus/result", &without_map, state(false));
    }
}
