//! Reads and writes the files next to a translation (`<name>-vi/`): the only way for the webview to save data to disk.
//!
//! The webview has no permission to write files. Every command here has a fixed file name (never taken from the webview), receives data
//! as a typed struct (Tauri has already rejected malformed JSON before the function is entered), serializes it itself and writes atomically.
//! Format contract: the schemas in `packages/contracts/schema/` (`notes`, `chat`, `overrides`, `paragraphs`, `result`,
//! `review`, `runs`, `translations`, `glossary-user-applied`); the Rust types generated from them live in `crate::contracts`.
//! `glossary-user.csv` is CSV with no schema: its format follows `packages/core/src/twinlex/edits.py`.
//!
//! `out_dir` is accepted only when it is a KNOWN translation directory (`check_out_dir`):
//!   - an absolute path that exists and is a directory (compared after `canonicalize`, so symlinks and `..` cannot get around it);
//!   - equal to a directory the app has seen in this session (through `probe_translation` with a result, or `start_translate`)
//!     or to the `out_dir` of an item in recents;
//!   - it has a `result.json` that is a regular, readable file with `status` `ok`.
//!
//! Each JSON file type has its own version (`SidecarJson::VERSION`): `notes.json` is 2 (highlights with colors), `chat.json` is 2
//! (answers with a scope and citations), `overrides.json` is 1. An older file is upgraded in memory on read (`SidecarJson::upgrade`) and written back, at the current version,
//! only when the user saves. A newer file (written by a newer app) is refused and not overwritten until the user saves again.

use crate::recents;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};

/// Limit for every file the app writes (notes, chat, edits, glossary): anything larger is almost certainly corrupt data.
pub const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// Paragraph map written by the core, holding both the raw and the translated text of every paragraph: a thick book can exceed 8 MB, so the limit is wider.
const MAX_MAP_BYTES: u64 = 64 * 1024 * 1024;
/// The core's `result.json` is only a few KB.
pub(crate) const MAX_RESULT_BYTES: u64 = 1024 * 1024;
/// Number of directories remembered in one session; beyond that the oldest is forgotten (recents still has it).
const MAX_KNOWN_DIRS: usize = 500;

/// Permission of the sidecar files (the same as a file created with the default umask).
const DEFAULT_FILE_MODE: u32 = 0o644;

pub const NOTES_FILE: &str = "notes.json";
pub const CHAT_FILE: &str = "chat.json";
pub const OVERRIDES_FILE: &str = "overrides.json";
pub const USER_GLOSSARY_FILE: &str = "glossary-user.csv";
pub const PARAGRAPHS_FILE: &str = "paragraphs.json";
/// Snapshot of the user glossary at the last successful run (written by the core, `edits.save_applied`).
pub const APPLIED_FILE: &str = "glossary-user.applied.json";
/// The core's translation memory (`memory.py`).
pub const MEMORY_FILE: &str = "translations.json";
pub(crate) const RESULT_FILE: &str = "result.json";
/// The core's review-pass log (append-only; appending and rebuilding append to the old log).
pub const REVIEW_FILE: &str = "review.jsonl";
/// The core's run ledger (`packages/core/src/twinlex/runs.py`).
pub const RUNS_FILE: &str = "runs.jsonl";
/// The two logs above grow with the number of runs: the same wide limit as the paragraph map.
const MAX_LOG_BYTES: u64 = MAX_MAP_BYTES;

/// Translation directories the app has seen in this session. Absolute paths are stored as added; they are compared after
/// `canonicalize` on both sides (a translation's directory may not exist yet when it starts).
#[derive(Default)]
pub struct KnownDirs(Mutex<Vec<PathBuf>>);

impl KnownDirs {
    pub fn remember(&self, dir: &Path) {
        if !dir.is_absolute() {
            return;
        }
        let mut list = self.0.lock().unwrap();
        if !list.iter().any(|d| d == dir) {
            list.push(dir.to_path_buf());
            if list.len() > MAX_KNOWN_DIRS {
                list.remove(0);
            }
        }
    }

    pub fn snapshot(&self) -> Vec<PathBuf> {
        self.0.lock().unwrap().clone()
    }
}

/// Checks that `raw` is a known translation directory (see the top of the file). Returns the canonicalized path, used for every later operation.
pub fn check_out_dir(raw: &str, known: impl IntoIterator<Item = PathBuf>) -> Result<PathBuf, String> {
    if raw.is_empty() || !Path::new(raw).is_absolute() {
        return Err(format!("Đường dẫn thư mục bản dịch \"{raw}\" không hợp lệ."));
    }
    let dir = dunce::canonicalize(raw).map_err(|_| format!("Thư mục bản dịch {raw} không còn tồn tại."))?;
    if !dir.is_dir() {
        return Err(format!("{raw} không phải thư mục."));
    }
    let is_known = known.into_iter().filter_map(|k| dunce::canonicalize(k).ok()).any(|k| k == dir);
    if !is_known {
        return Err(format!("{raw} không phải thư mục bản dịch đã mở trong app."));
    }
    check_result_ok(&dir).map_err(|why| format!("{raw} không phải thư mục bản dịch dùng được: {why}."))?;
    Ok(dir)
}

fn check_result_ok(dir: &Path) -> Result<(), String> {
    let bytes = read_limited(&dir.join(RESULT_FILE), MAX_RESULT_BYTES)?.ok_or("thiếu result.json")?;
    let value: serde_json::Value = serde_json::from_slice(strip_bom(&bytes)).map_err(|_| "result.json hỏng")?;
    let obj = value.as_object().ok_or("result.json sai dạng")?;
    match obj.get("status") {
        Some(serde_json::Value::String(s)) if s == "ok" => Ok(()),
        Some(_) => Err("lần dịch chưa thành công".into()),
        None => Err("result.json thiếu status, cần dịch lại".into()),
    }
}

/// `result.json` of `dir` reports a successful translation (as `check_out_dir` requires).
pub(crate) fn result_ok(dir: &Path) -> bool {
    check_result_ok(dir).is_ok()
}

/// Known directories: this session's set plus the `out_dir` of the recents items.
pub fn known_out_dir(app: &AppHandle, known: &KnownDirs, raw: &str) -> Result<PathBuf, String> {
    check_out_dir(raw, known.snapshot().into_iter().chain(recent_dirs_for(app, raw)))
}

/// `out_dir` of the library items that pass the same check as when they were added (`recents::trusted`), as `list_recents` shows them.
///
/// The check canonicalizes every item's directory, so it is costly with a large library or a sleeping external drive; frequently run commands (saving
/// notes, chat) use `recent_dirs_for`.
pub(crate) fn recent_dirs(app: &AppHandle) -> Vec<PathBuf> {
    let known = app.state::<KnownDirs>().snapshot();
    let list = recents::recents_path(app).map(|p| recents::read_recents(&p)).unwrap_or_default();
    recents::trusted(list, &known).into_iter().map(|e| PathBuf::from(e.out_dir)).collect()
}

/// Like `recent_dirs`, but only considers the items pointing at `raw` (`recent_entries_for`): each command touches the disk only for the directory it needs,
/// not for the whole library.
fn recent_dirs_for(app: &AppHandle, raw: &str) -> Vec<PathBuf> {
    let known = app.state::<KnownDirs>().snapshot();
    let list = recents::recents_path(app).map(|p| recents::read_recents(&p)).unwrap_or_default();
    let canonical = dunce::canonicalize(raw).ok();
    let candidates = recent_entries_for(list, Path::new(raw), canonical.as_deref());
    recents::trusted(candidates, &known).into_iter().map(|e| PathBuf::from(e.out_dir)).collect()
}

/// Library items whose `out_dir` is written exactly like `raw` or like its canonicalized form. Compares path components (a trailing `/`
/// does not count), without touching the disk. The UI sends back exactly the `out_dir` it got from the library, so a verbatim comparison is enough.
fn recent_entries_for(list: Vec<recents::RecentEntry>, raw: &Path, canonical: Option<&Path>) -> Vec<recents::RecentEntry> {
    list.into_iter()
        .filter(|e| {
            let out = Path::new(&e.out_dir);
            out == raw || canonical.is_some_and(|c| out == c)
        })
        .collect()
}

pub(crate) fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix("\u{feff}".as_bytes()).unwrap_or(bytes)
}

/// Reads a regular file of at most `limit` bytes. `None` if the file does not exist. Symlinks are rejected: files next to a translation are always
/// written directly by the core or the app, so a symlink here is something foreign.
///
/// Opens without following links, then checks type and size on the opened file itself: the file cannot be swapped for a symlink between the check and
/// the read. Unix: `O_NOFOLLOW` (opening a symlink reports ELOOP); `O_NONBLOCK` so a FIFO placed here does not hang the open (it is rejected
/// right after), and on regular files this flag has no effect. Windows: `FILE_FLAG_OPEN_REPARSE_POINT` opens the symlink or junction itself
/// instead of its target, and that is not a regular file, so it is rejected at the type check.
pub(crate) fn read_limited(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = match options.open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Err(format!("{} không phải file thường.", path.display())),
        Err(e) => return Err(format!("Không đọc được {}: {e}", path.display())),
    };
    let meta = file.metadata().map_err(|e| format!("Không đọc được {}: {e}", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{} không phải file thường.", path.display()));
    }
    if meta.len() > limit {
        return Err(format!("{} quá lớn ({} MB), không đọc.", path.display(), meta.len() / (1024 * 1024)));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    // Read at most `limit + 1` bytes: a file that grew after `fstat` is still caught.
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|e| format!("Không đọc được {}: {e}", path.display()))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{} quá lớn, không đọc.", path.display()));
    }
    Ok(Some(bytes))
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Atomic write: a unique temp file in the same directory, `fsync`, then rename over the target file. On an error halfway the temp
/// file is deleted; the old target file stays intact. Two concurrent writers: each has its own temp file, and the target is always the complete copy of
/// one of them. If the existing target file is broken (`is_corrupt`), it is first moved to `<name>.hong-<seconds>.bak` so
/// user data that could not be opened is not overwritten and lost.
///
/// `mode` is the Unix permission of the file, set when the temp file is created (before the first byte is written), so a file that
/// holds a key is never readable by others, not even for a moment; Windows has no such bits and ignores it.
pub(crate) fn write_atomic(dir: &Path, name: &str, bytes: &[u8], mode: u32, is_corrupt: impl Fn(&[u8]) -> bool) -> Result<(), String> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("Dữ liệu cho {name} quá lớn ({} MB, tối đa 8 MB).", bytes.len() / (1024 * 1024)));
    }
    let target = dir.join(name);
    let keep_aside = match read_limited(&target, MAX_FILE_BYTES) {
        Ok(None) => false,
        Ok(Some(old)) => is_corrupt(&old),
        // Too large, symlink: keep it. A directory or anything else is left for rename to report the error below, not moved away.
        Err(_) => target.symlink_metadata().is_ok_and(|m| m.file_type().is_file() || m.file_type().is_symlink()),
    };
    if keep_aside {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let backup = dir.join(format!("{name}.hong-{secs}-{}.bak", TMP_COUNTER.fetch_add(1, Ordering::Relaxed)));
        fs::rename(&target, &backup).map_err(|e| format!("Không dời được {} hỏng sang chỗ khác: {e}", target.display()))?;
        eprintln!("cảnh báo: {} hỏng, đã giữ lại ở {}", target.display(), backup.display());
    }
    let tmp = dir.join(format!(".{name}.{}-{}.tmp", std::process::id(), TMP_COUNTER.fetch_add(1, Ordering::Relaxed)));
    let written = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
        #[cfg(not(unix))]
        let _ = mode;
        let mut f = options.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, &target)
    })();
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Không ghi được {}: {e}", target.display()));
    }
    Ok(())
}

// ---------- Data types ----------

// The shape of notes.json, chat.json and overrides.json comes from the schemas (`crate::contracts`, with `deny_unknown_fields`).
// Rules beyond the shape (version, non-empty ids, pages from 1, offsets from -1) and the key order on disk are still hand-written here.
use crate::contracts::chat::{ChatCitation, ChatEntry, ChatFile, ChatRole, ChatScope};
use crate::contracts::glossary_user_applied::AppliedTerm;
use crate::contracts::notes::{Box4, Highlight, HighlightColor, NotesFile, Side};
use crate::contracts::overrides::{OverrideItem, OverridesFile};
use crate::contracts::runs::{PassUsageBilling, RunRecordBilling};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserTerm {
    pub source: String,
    pub target: String,
}

/// A JSON file next to a translation written by the app: fixed name, an empty value when the file does not exist yet, rules beyond the type.
pub trait SidecarJson: DeserializeOwned {
    const FILE: &'static str;
    /// Current format version of this file.
    const VERSION: u32;
    fn empty() -> Self;
    fn version(&self) -> u32;
    fn check_items(&self) -> Result<(), String>;
    /// The value with its keys in the order the app has always written them (see "Key order" below).
    fn in_file_order(&self) -> impl Serialize;
    /// Upgrades the JSON of a file written at version `from` to `from + 1`, in place. Called once per version step on read, before
    /// the value is deserialized; the file on disk is never touched. The default has no step (every version so far is current).
    fn upgrade(from: u32, _value: &mut serde_json::Value) -> Result<(), String> {
        Err(format!("{}: không có bước nâng từ version {from}.", Self::FILE))
    }

    fn validate(&self) -> Result<(), String> {
        if self.version() != Self::VERSION {
            return Err(format!("{}: version phải là {} (nhận {}).", Self::FILE, Self::VERSION, self.version()));
        }
        self.check_items().map_err(|e| format!("{}: {e}", Self::FILE))
    }
}

/// A sidecar file serialized in its on-disk key order. The load commands reply with it, so the web UI receives the same
/// bytes as before the types were generated.
pub struct InFileOrder<T>(pub T);

impl<T: SidecarJson> Serialize for InFileOrder<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.in_file_order().serialize(serializer)
    }
}

fn non_empty(value: &str, what: &str) -> Result<(), String> {
    if value.trim().is_empty() { Err(format!("{what} rỗng")) } else { Ok(()) }
}

impl SidecarJson for NotesFile {
    const FILE: &'static str = NOTES_FILE;
    const VERSION: u32 = 2;
    fn empty() -> Self {
        NotesFile { version: Self::VERSION, highlights: vec![] }
    }
    fn version(&self) -> u32 {
        self.version
    }
    fn check_items(&self) -> Result<(), String> {
        for h in &self.highlights {
            non_empty(&h.id, "id của highlight")?;
            // An empty paragraph_id is valid: a highlight made before there was a paragraph map, or outside every paragraph (the app stores it by page)
            if h.offset < -1 {
                return Err(format!("highlight {} có offset {} (tối thiểu -1)", h.id, h.offset));
            }
            if h.page == 0 {
                return Err(format!("highlight {} có trang 0 (trang đánh số từ 1)", h.id));
            }
        }
        Ok(())
    }
    fn upgrade(from: u32, value: &mut serde_json::Value) -> Result<(), String> {
        match from {
            // Version 2 made `color` required; highlights made before that were all drawn in the default color.
            1 => {
                let list = value.get_mut("highlights").and_then(|h| h.as_array_mut()).ok_or("highlights phải là mảng")?;
                for h in list {
                    if let Some(obj) = h.as_object_mut() {
                        obj.entry("color").or_insert_with(|| "yellow".into());
                    }
                }
                value["version"] = 2.into();
                Ok(())
            }
            _ => Err(format!("{NOTES_FILE}: không có bước nâng từ version {from}.")),
        }
    }
    fn in_file_order(&self) -> impl Serialize {
        let NotesFile { highlights, version } = self;
        NotesOut { version: *version, highlights: highlights.iter().map(HighlightOut::from).collect() }
    }
}

impl SidecarJson for ChatFile {
    const FILE: &'static str = CHAT_FILE;
    const VERSION: u32 = 2;
    fn empty() -> Self {
        ChatFile { version: Self::VERSION, messages: vec![] }
    }
    fn version(&self) -> u32 {
        self.version
    }
    fn check_items(&self) -> Result<(), String> {
        for m in &self.messages {
            non_empty(&m.id, "id của tin nhắn")?;
            for c in &m.citations {
                if c.n == 0 {
                    return Err(format!("tin nhắn {} có trích dẫn số 0 (đánh số từ 1)", m.id));
                }
                if c.page == 0 {
                    return Err(format!("tin nhắn {} có trích dẫn trang 0 (trang đánh số từ 1)", m.id));
                }
                if let Some([x0, y0, x1, y1]) = c.box_
                    && !([x0, y0, x1, y1].iter().all(|v| (0.0..=1.0).contains(v)) && x0 <= x1 && y0 <= y1)
                {
                    return Err(format!("tin nhắn {} có khung trích dẫn ngoài trang", m.id));
                }
            }
        }
        Ok(())
    }
    fn upgrade(from: u32, value: &mut serde_json::Value) -> Result<(), String> {
        match from {
            // Version 2 only added optional fields (`scope`, `citations`): a valid version 1 file is a version 2 file without them.
            1 => {
                value["version"] = 2.into();
                Ok(())
            }
            _ => Err(format!("{CHAT_FILE}: không có bước nâng từ version {from}.")),
        }
    }
    fn in_file_order(&self) -> impl Serialize {
        let ChatFile { messages, version } = self;
        ChatOut { version: *version, messages: messages.iter().map(ChatEntryOut::from).collect() }
    }
}

impl SidecarJson for OverridesFile {
    const FILE: &'static str = OVERRIDES_FILE;
    const VERSION: u32 = 1;
    fn empty() -> Self {
        OverridesFile { version: Self::VERSION, items: BTreeMap::new() }
    }
    fn version(&self) -> u32 {
        self.version
    }
    fn check_items(&self) -> Result<(), String> {
        for (pid, item) in &self.items {
            non_empty(pid, "mã đoạn")?;
            non_empty(&item.source_key, "source_key")?;
        }
        Ok(())
    }
    fn in_file_order(&self) -> impl Serialize {
        let OverridesFile { items, version } = self;
        OverridesOut { version: *version, items: items.iter().map(|(pid, item)| (pid.as_str(), OverrideItemOut::from(item))).collect() }
    }
}

// ---------- Key order ----------
//
// typify emits struct fields sorted by name. The files (and the IPC replies) keep the order the app has always written,
// which is also the `properties` order of each schema (tested against the schema files). Each view destructures the
// generated type completely, so a field added to a schema does not compile until it gets its place here.

#[derive(Serialize)]
struct NotesOut<'a> {
    version: u32,
    highlights: Vec<HighlightOut<'a>>,
}

#[derive(Serialize)]
struct HighlightOut<'a> {
    id: &'a str,
    paragraph_id: &'a str,
    side: Side,
    page: u32,
    color: HighlightColor,
    rects: &'a [Box4],
    text: &'a str,
    offset: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'a str>,
    created_at: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    needs_review: Option<bool>,
}

impl<'a> From<&'a Highlight> for HighlightOut<'a> {
    fn from(h: &'a Highlight) -> Self {
        let Highlight { color, created_at, id, needs_review, note, offset, page, paragraph_id, rects, side, text } = h;
        HighlightOut {
            id,
            paragraph_id,
            side: *side,
            page: *page,
            color: *color,
            rects,
            text,
            offset: *offset,
            note: note.as_deref(),
            created_at,
            needs_review: *needs_review,
        }
    }
}

#[derive(Serialize)]
struct ChatOut<'a> {
    version: u32,
    messages: Vec<ChatEntryOut<'a>>,
}

#[derive(Serialize)]
struct ChatEntryOut<'a> {
    id: &'a str,
    role: ChatRole,
    content: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    paragraph_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quote: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<ChatScope>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    citations: Vec<ChatCitationOut<'a>>,
    created_at: &'a str,
}

impl<'a> From<&'a ChatEntry> for ChatEntryOut<'a> {
    fn from(m: &'a ChatEntry) -> Self {
        let ChatEntry { citations, content, created_at, id, paragraph_id, quote, role, scope } = m;
        ChatEntryOut {
            id,
            role: *role,
            content,
            paragraph_id: paragraph_id.as_deref(),
            quote: quote.as_deref(),
            scope: *scope,
            citations: citations.iter().map(ChatCitationOut::from).collect(),
            created_at,
        }
    }
}

#[derive(Serialize)]
struct ChatCitationOut<'a> {
    n: u32,
    page: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    paragraph_id: Option<&'a str>,
    translated: bool,
    #[serde(rename = "box", skip_serializing_if = "Option::is_none")]
    box_: Option<[f64; 4]>,
}

impl<'a> From<&'a ChatCitation> for ChatCitationOut<'a> {
    fn from(c: &'a ChatCitation) -> Self {
        let ChatCitation { box_, n, page, paragraph_id, translated } = c;
        ChatCitationOut { n: *n, page: *page, paragraph_id: paragraph_id.as_deref(), translated: *translated, box_: *box_ }
    }
}

#[derive(Serialize)]
struct OverridesOut<'a> {
    version: u32,
    /// Sorted by paragraph id, like the `BTreeMap` of the generated type.
    items: BTreeMap<&'a str, OverrideItemOut<'a>>,
}

#[derive(Serialize)]
struct OverrideItemOut<'a> {
    source_key: &'a str,
    src_text: &'a str,
    translation: &'a str,
}

impl<'a> From<&'a OverrideItem> for OverrideItemOut<'a> {
    fn from(item: &'a OverrideItem) -> Self {
        let OverrideItem { source_key, src_text, translation } = item;
        OverrideItemOut { source_key, src_text, translation }
    }
}

fn parse_json<T: SidecarJson>(bytes: &[u8]) -> Result<T, String> {
    let mut json: serde_json::Value = serde_json::from_slice(strip_bom(bytes)).map_err(|e| e.to_string())?;
    // Older files are upgraded in memory one version at a time; newer ones are refused (never downgraded or overwritten).
    if let Some(mut version) = json.get("version").and_then(|v| v.as_u64()) {
        if version > u64::from(T::VERSION) {
            return Err(format!("{}: file được tạo bởi bản Twinlex PDF mới hơn (version {version}), hãy cập nhật app.", T::FILE));
        }
        while version >= 1 && version < u64::from(T::VERSION) {
            T::upgrade(version as u32, &mut json)?;
            let next = json.get("version").and_then(|v| v.as_u64());
            if next != Some(version + 1) {
                return Err(format!("{}: bước nâng từ version {version} không đặt version {}.", T::FILE, version + 1));
            }
            version += 1;
        }
    }
    let value: T = serde_json::from_value(json).map_err(|e| e.to_string())?;
    value.validate()?;
    Ok(value)
}

/// Reads a JSON file next to a translation. Missing: returns the empty value; broken: reports an error and leaves the file alone.
pub fn load_json<T: SidecarJson>(dir: &Path) -> Result<T, String> {
    let path = dir.join(T::FILE);
    match read_limited(&path, MAX_FILE_BYTES)? {
        None => Ok(T::empty()),
        Some(bytes) => parse_json(&bytes).map_err(|e| {
            format!("File {} hỏng ({e}). App không ghi đè lên file này cho tới khi bạn lưu lại; hãy sửa hoặc dời nó đi nếu muốn giữ.", path.display())
        }),
    }
}

pub fn save_json<T: SidecarJson>(dir: &Path, value: &T) -> Result<(), String> {
    value.validate()?;
    // Compact JSON, no pretty-printing: pretty output puts each number of a rectangle on its own indented line, so the notes file balloons
    // several times over and hits `MAX_FILE_BYTES` early. The UI-side limit (`MAX_SAVE_BYTES` in `sidecar-list.ts`) measures exactly
    // this compact form.
    let mut text = serde_json::to_string(&value.in_file_order()).map_err(|e| e.to_string())?;
    text.push('\n');
    write_atomic(dir, T::FILE, text.as_bytes(), DEFAULT_FILE_MODE, |old| parse_json::<T>(old).is_err())
}

// ---------- glossary-user.csv ----------

/// Splits CSV per RFC 4180 (like Python's `csv`): a quoted cell can hold commas, newlines and `""`.
/// Accepts `\n` or `\r\n` line endings. Empty lines are skipped.
pub fn parse_csv(text: &str) -> Result<Vec<Vec<String>>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut at_field_start = true;
    let mut chars = text.chars().peekable();
    let end_row = |row: &mut Vec<String>, field: &mut String, rows: &mut Vec<Vec<String>>| {
        row.push(std::mem::take(field));
        let done = std::mem::take(row);
        if done.iter().any(|f| !f.is_empty()) {
            rows.push(done);
        }
    };
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if at_field_start => {
                in_quotes = true;
                at_field_start = false;
            }
            ',' => {
                row.push(std::mem::take(&mut field));
                at_field_start = true;
            }
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                end_row(&mut row, &mut field, &mut rows);
                at_field_start = true;
            }
            _ => {
                field.push(c);
                at_field_start = false;
            }
        }
    }
    if in_quotes {
        return Err("có ô mở ngoặc kép mà không đóng".into());
    }
    if !field.is_empty() || !row.is_empty() {
        end_row(&mut row, &mut field, &mut rows);
    }
    Ok(rows)
}

fn csv_cell(value: &str) -> String {
    if value.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// Reads the user glossary: the `source` and `target` columns by header row; rows missing either one are skipped (like the core).
pub fn parse_user_glossary(bytes: &[u8]) -> Result<Vec<UserTerm>, String> {
    let text = std::str::from_utf8(strip_bom(bytes)).map_err(|_| "không phải UTF-8".to_string())?;
    let rows = parse_csv(text)?;
    let Some((header, body)) = rows.split_first() else {
        return Ok(vec![]);
    };
    let col = |name: &str| header.iter().position(|h| h == name).ok_or_else(|| format!("thiếu cột {name}"));
    let (si, ti) = (col("source")?, col("target")?);
    Ok(body
        .iter()
        .filter_map(|r| {
            let source = r.get(si)?.trim();
            let target = r.get(ti)?.trim();
            (!source.is_empty() && !target.is_empty()).then(|| UserTerm { source: source.into(), target: target.into() })
        })
        .collect())
}

/// Writes the core's `source,target,tgt_lng` form (`tgt_lng` is always `vi`), with `\r\n` line endings like Python's `csv.writer`.
pub fn render_user_glossary(terms: &[UserTerm]) -> Result<String, String> {
    let mut out = String::from("source,target,tgt_lng\r\n");
    for (i, t) in terms.iter().enumerate() {
        let (source, target) = (t.source.trim(), t.target.trim());
        if source.is_empty() || target.is_empty() {
            return Err(format!("{USER_GLOSSARY_FILE}: thuật ngữ thứ {} thiếu chữ gốc hoặc bản dịch.", i + 1));
        }
        out.push_str(&format!("{},{},vi\r\n", csv_cell(source), csv_cell(target)));
    }
    Ok(out)
}

pub fn load_glossary_file(dir: &Path) -> Result<Vec<UserTerm>, String> {
    let path = dir.join(USER_GLOSSARY_FILE);
    match read_limited(&path, MAX_FILE_BYTES)? {
        None => Ok(vec![]),
        Some(bytes) => parse_user_glossary(&bytes).map_err(|e| {
            format!("File {} hỏng ({e}). App không ghi đè lên file này cho tới khi bạn lưu lại; hãy sửa hoặc dời nó đi nếu muốn giữ.", path.display())
        }),
    }
}

pub fn save_glossary_file(dir: &Path, terms: &[UserTerm]) -> Result<(), String> {
    let text = render_user_glossary(terms)?;
    write_atomic(dir, USER_GLOSSARY_FILE, text.as_bytes(), DEFAULT_FILE_MODE, |old| parse_user_glossary(old).is_err())
}

/// The core's paragraph map (read-only). `None` if the translation does not have one yet; broken or wrong version: an error.
/// Returns the raw JSON after checking its frame (`version` 1, `paragraphs` is an array), because the core owns this format.
pub fn load_map_file(dir: &Path) -> Result<Option<serde_json::Value>, String> {
    let path = dir.join(PARAGRAPHS_FILE);
    let Some(bytes) = read_limited(&path, MAX_MAP_BYTES)? else {
        return Ok(None);
    };
    let value: serde_json::Value =
        serde_json::from_slice(strip_bom(&bytes)).map_err(|e| format!("File {} hỏng ({e}).", path.display()))?;
    if value.get("version").and_then(|v| v.as_u64()).is_some_and(|v| v > 1) {
        return Err(format!("File {} được tạo bởi bản Twinlex PDF mới hơn, hãy cập nhật app.", path.display()));
    }
    let ok = value.get("version").and_then(|v| v.as_u64()) == Some(1) && value.get("paragraphs").is_some_and(|p| p.is_array());
    if !ok {
        return Err(format!("File {} sai dạng hoặc phiên bản (cần version 1 và mảng paragraphs).", path.display()));
    }
    Ok(Some(value))
}

/// Baseline for the UI to count "changes not yet rebuilt": what the core applied in the last successful run. Read-only.
#[derive(Debug, Serialize, PartialEq)]
pub struct RebuildBaseline {
    /// The user glossary the core applied (`glossary-user.applied.json`); None when missing or broken (the core treats it
    /// as empty, `edits.load_applied`).
    pub applied: Option<Vec<UserTerm>>,
    /// `source_key` → the machine translation in the translation memory (`translations.json`); None when missing or broken. The core does not write
    /// hand edits into the memory, so a paragraph whose `dst_raw` differs from the memory with no override left is a paragraph just restored.
    pub memory: Option<BTreeMap<String, String>>,
}

/// Item by item like the core (`edits.load_applied`): an item without both strings is dropped, not the whole file. Only
/// objects are tried, because serde also builds a struct from an array.
fn parse_applied(bytes: &[u8]) -> Option<Vec<UserTerm>> {
    let value: serde_json::Value = serde_json::from_slice(strip_bom(bytes)).ok()?;
    let terms = value
        .as_object()?
        .values()
        .filter(|v| v.is_object())
        .filter_map(|v| AppliedTerm::deserialize(v).ok())
        .map(|AppliedTerm { source, target }| UserTerm { source, target })
        .collect();
    Some(terms)
}

/// Read with key lookups rather than `contracts::translations`: the generated `MemoryItem` also requires `src`, and this
/// reader has only ever needed `out` (an item without `src` is kept). Same for the frame: only `version` 1 and `items`.
fn parse_memory(bytes: &[u8]) -> Option<BTreeMap<String, String>> {
    let value: serde_json::Value = serde_json::from_slice(strip_bom(bytes)).ok()?;
    if value.get("version").and_then(|v| v.as_u64()) != Some(1) {
        return None;
    }
    let items = value.get("items")?.as_object()?;
    Some(items.iter().filter_map(|(k, v)| Some((k.clone(), v.get("out")?.as_str()?.to_string()))).collect())
}

pub fn load_baseline(dir: &Path) -> Result<RebuildBaseline, String> {
    let applied = read_limited(&dir.join(APPLIED_FILE), MAX_FILE_BYTES).ok().flatten().and_then(|b| parse_applied(&b));
    let memory = read_limited(&dir.join(MEMORY_FILE), MAX_MAP_BYTES).ok().flatten().and_then(|b| parse_memory(&b));
    Ok(RebuildBaseline { applied, memory })
}

// ---------- review.jsonl ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewStatus {
    /// The reviewed text (or the verbatim text of a reference entry) was used.
    Changed,
    /// The reviewed text was rejected by the guard, the draft was used.
    Rejected,
}

/// A place the review pass changed or the guard rejected (the `changed`/`rejected` lines of `review.jsonl`). `items` lines (per-batch
/// results, with no `source_key`) do not belong to this type and are skipped.
///
/// Kept hand-written instead of `contracts::review::ReviewEntry`: the generated type also types `src_chars`, which this
/// reader ignores (a line with a malformed `src_chars` would be dropped), and would send `src_chars` to the web UI.
/// The two are tested to accept the same corpus lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewEntry {
    pub run_id: String,
    pub status: ReviewStatus,
    /// Joined with the paragraph in `paragraphs.json`.
    pub source_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    #[serde(default, rename = "final", skip_serializing_if = "Option::is_none")]
    pub final_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Lines of the runs still contributing to the translation (`run_ids`), the newest line per `source_key`, in file order.
/// Broken lines, or lines not of type `ReviewEntry`, are skipped.
pub fn parse_review(bytes: &[u8], run_ids: &HashSet<String>) -> Vec<ReviewEntry> {
    let mut latest: HashMap<String, (usize, ReviewEntry)> = HashMap::new();
    for (i, line) in bytes.split(|&b| b == b'\n').enumerate() {
        let Ok(entry) = serde_json::from_slice::<ReviewEntry>(strip_bom(line)) else {
            continue;
        };
        if run_ids.contains(&entry.run_id) {
            latest.insert(entry.source_key.clone(), (i, entry));
        }
    }
    let mut rows: Vec<(usize, ReviewEntry)> = latest.into_values().collect();
    rows.sort_by_key(|(i, _)| *i);
    rows.into_iter().map(|(_, e)| e).collect()
}

/// `run_ids` of `result.json`: the runs still contributing to the current translation.
fn current_run_ids(dir: &Path) -> Result<HashSet<String>, String> {
    let bytes = read_limited(&dir.join(RESULT_FILE), MAX_RESULT_BYTES)?.ok_or("thiếu result.json")?;
    let value: serde_json::Value = serde_json::from_slice(strip_bom(&bytes)).map_err(|_| "result.json hỏng".to_string())?;
    let ids = value.get("run_ids").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    Ok(ids)
}

pub fn load_review_file(dir: &Path) -> Result<Vec<ReviewEntry>, String> {
    let run_ids = current_run_ids(dir)?;
    if run_ids.is_empty() {
        return Ok(vec![]);
    }
    match read_limited(&dir.join(REVIEW_FILE), MAX_LOG_BYTES)? {
        None => Ok(vec![]),
        Some(bytes) => Ok(parse_review(&bytes, &run_ids)),
    }
}

// ---------- runs.jsonl ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunKind {
    Translate,
    Append,
    Rebuild,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunStatus {
    Ok,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PassUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub calls: u64,
    /// null when the provider reports no price.
    pub cost_usd: Option<f64>,
    /// Who paid the calls; missing in lines written before 2026-12-24 (which means an API key).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<PassUsageBilling>,
}

/// One line of `runs.jsonl` (schema `packages/contracts/schema/runs.schema.json`, written in `packages/core/src/twinlex/runs.py`).
///
/// Kept hand-written instead of `contracts::runs::RunRecord`: the generated `source_lang` is an `en`/`ja` enum (this
/// reader keeps any string and forwards it), and generated optional fields are left out when `None` where the web UI
/// receives `null` today (`model`, `review_model`, `cost_usd`). The two are tested to accept the same corpus lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunRecord {
    /// Source language of the run; missing in old lines (which means English).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_lang: Option<String>,
    pub run_id: String,
    pub kind: RunKind,
    pub status: RunStatus,
    pub started_at: String,
    pub finished_at: String,
    pub model: Option<String>,
    /// null when the review pass is off.
    pub review_model: Option<String>,
    pub pages: String,
    pub page_count: u32,
    pub chars: u64,
    /// Per pass: `glossary`, `draft`, `review`.
    pub usage: BTreeMap<String, PassUsage>,
    /// null when some pass has an unknown price or was paid by a plan.
    pub cost_usd: Option<f64>,
    /// `plan` when some pass was paid by a subscription; missing in lines written before 2026-12-24.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<RunRecordBilling>,
    /// `ocr_s`, `glossary_s`, `translate_s`, `map_s` (null when that step did not run) plus the other measured steps.
    pub timing: BTreeMap<String, Option<f64>>,
    pub reviewed_items: u64,
    pub changed_items: u64,
}

/// Broken or malformed lines are skipped.
pub fn parse_runs(bytes: &[u8]) -> Vec<RunRecord> {
    bytes.split(|&b| b == b'\n').filter_map(|line| serde_json::from_slice::<RunRecord>(strip_bom(line)).ok()).collect()
}

/// One run together with its document.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DocRun {
    pub pdf: String,
    pub out_dir: String,
    #[serde(flatten)]
    pub run: RunRecord,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunStats {
    pub runs: Vec<DocRun>,
    /// Number of documents whose `runs.jsonl` could not be read (too large, symlink, not a regular file…).
    pub skipped: u32,
}

/// `runs.jsonl` already read per directory, keyed by `(mtime, size)` at read time: the file is only ever appended to by the core, so as long as both numbers are unchanged
/// the file has not changed.
#[derive(Default)]
pub struct RunStatsCache(Mutex<HashMap<PathBuf, CachedRuns>>);

struct CachedRuns {
    mtime: SystemTime,
    len: u64,
    runs: Arc<Vec<RunRecord>>,
}

impl RunStatsCache {
    fn runs_of(&self, dir: &Path) -> Result<Arc<Vec<RunRecord>>, String> {
        let path = dir.join(RUNS_FILE);
        let stamp = fs::symlink_metadata(&path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if let Some((mtime, len)) = stamp
            && let Some(cached) = self.0.lock().unwrap_or_else(|e| e.into_inner()).get(dir)
            && cached.mtime == mtime
            && cached.len == len
        {
            return Ok(cached.runs.clone());
        }
        let runs = Arc::new(read_limited(&path, MAX_LOG_BYTES)?.map(|b| parse_runs(&b)).unwrap_or_default());
        if let Some((mtime, len)) = stamp {
            self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(dir.to_path_buf(), CachedRuns { mtime, len, runs: runs.clone() });
        }
        Ok(runs)
    }

    fn retain(&self, dirs: &HashSet<PathBuf>) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).retain(|d, _| dirs.contains(d));
    }
}

/// Merges the run ledgers of the documents in the library. A translation directory prepared by someone else may also carry a `runs.jsonl`: the
/// numbers are only used for statistics and estimates and grant no extra permissions.
pub fn collect_run_stats(entries: &[recents::RecentEntry], cache: &RunStatsCache) -> RunStats {
    let mut runs = Vec::new();
    let mut skipped = 0;
    let mut seen = HashSet::new();
    for entry in entries {
        let dir = PathBuf::from(&entry.out_dir);
        if !seen.insert(dir.clone()) {
            continue;
        }
        match cache.runs_of(&dir) {
            Ok(list) => runs.extend(list.iter().map(|run| DocRun { pdf: entry.pdf.clone(), out_dir: entry.out_dir.clone(), run: run.clone() })),
            Err(e) => {
                eprintln!("cảnh báo: bỏ qua sổ lần chạy của {}: {e}", entry.out_dir);
                skipped += 1;
            }
        }
    }
    cache.retain(&seen);
    RunStats { runs, skipped }
}

// ---------- Tauri commands ----------

/// Runs disk reads and writes off Tauri's async thread.
async fn on_dir<T: Send + 'static>(
    app: AppHandle,
    known: State<'_, KnownDirs>,
    out_dir: String,
    work: impl FnOnce(&Path) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let snapshot = known.snapshot();
    tauri::async_runtime::spawn_blocking(move || {
        let dirs = recent_dirs_for(&app, &out_dir);
        let dir = check_out_dir(&out_dir, snapshot.into_iter().chain(dirs))?;
        work(&dir)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn load_notes(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String) -> Result<InFileOrder<NotesFile>, String> {
    on_dir(app, known, out_dir, |d| load_json::<NotesFile>(d).map(InFileOrder)).await
}

#[tauri::command]
pub async fn save_notes(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String, notes: NotesFile) -> Result<(), String> {
    on_dir(app, known, out_dir, move |d| save_json(d, &notes)).await
}

#[tauri::command]
pub async fn load_chat(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String) -> Result<InFileOrder<ChatFile>, String> {
    on_dir(app, known, out_dir, |d| load_json::<ChatFile>(d).map(InFileOrder)).await
}

#[tauri::command]
pub async fn save_chat(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String, chat: ChatFile) -> Result<(), String> {
    on_dir(app, known, out_dir, move |d| save_json(d, &chat)).await
}

#[tauri::command]
pub async fn load_overrides(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String) -> Result<InFileOrder<OverridesFile>, String> {
    on_dir(app, known, out_dir, |d| load_json::<OverridesFile>(d).map(InFileOrder)).await
}

#[tauri::command]
pub async fn save_overrides(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String, overrides: OverridesFile) -> Result<(), String> {
    on_dir(app, known, out_dir, move |d| save_json(d, &overrides)).await
}

#[tauri::command]
pub async fn load_user_glossary(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String) -> Result<Vec<UserTerm>, String> {
    on_dir(app, known, out_dir, load_glossary_file).await
}

#[tauri::command]
pub async fn save_user_glossary(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String, terms: Vec<UserTerm>) -> Result<(), String> {
    on_dir(app, known, out_dir, move |d| save_glossary_file(d, &terms)).await
}

#[tauri::command]
pub async fn load_paragraph_map(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String) -> Result<Option<serde_json::Value>, String> {
    on_dir(app, known, out_dir, load_map_file).await
}

#[tauri::command]
pub async fn load_rebuild_baseline(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String) -> Result<RebuildBaseline, String> {
    on_dir(app, known, out_dir, load_baseline).await
}

/// Review-pass log of the open translation, filtered by `run_ids` (see `parse_review`).
#[tauri::command]
pub async fn load_review(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String) -> Result<Vec<ReviewEntry>, String> {
    on_dir(app, known, out_dir, load_review_file).await
}

/// Every run of the documents in the library (items passing `recents::trusted`, like `list_recents`), for Statistics and estimates.
#[tauri::command]
pub async fn list_run_stats(app: AppHandle) -> Result<RunStats, String> {
    let path = recents::recents_path(&app)?;
    let known = app.state::<KnownDirs>().snapshot();
    tauri::async_runtime::spawn_blocking(move || {
        let entries = recents::trusted(recents::read_recents(&path), &known);
        Ok(collect_run_stats(&entries, &app.state::<RunStatsCache>()))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("twinlex-sidecar-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dunce::canonicalize(dir).unwrap()
    }

    /// A valid translation directory: has a result.json with `status`.
    fn translation(dir: &Path, status: Option<&str>) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let mut result = serde_json::json!({"outputs": [], "model": "m"});
        if let Some(s) = status {
            result["status"] = s.into();
        }
        fs::write(dir.join(RESULT_FILE), result.to_string()).unwrap();
        dir.to_path_buf()
    }

    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    fn leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".tmp")).collect()
    }

    fn highlight(id: &str) -> Highlight {
        Highlight {
            id: id.into(),
            paragraph_id: "p1-01-aaaaaa".into(),
            side: Side::Dst,
            page: 2,
            color: HighlightColor::Yellow,
            rects: vec![Box4([0.1, 0.2, 0.3, 0.25]), Box4([0.1, 0.26, 0.5, 0.3])],
            text: "tự chú ý, \"đa đầu\"\nxuống dòng".into(),
            offset: 17,
            note: Some("ghi chú có <b>HTML</b> và 😀".into()),
            created_at: "2026-11-21T10:00:00+07:00".into(),
            needs_review: None,
        }
    }

    // ----- out_dir -----

    #[test]
    fn known_translation_dir_is_accepted_and_canonicalized() {
        let root = scratch("known");
        let out = translation(&root.join("bài báo-vi"), Some("ok"));
        assert_eq!(check_out_dir(&s(&out), [out.clone()]).unwrap(), out);
        // `..` going around and back into the same known directory is still that directory.
        fs::create_dir_all(out.join("sub")).unwrap();
        assert_eq!(check_out_dir(&format!("{}/sub/..", s(&out)), [out.clone()]).unwrap(), out);
        // `result.json` missing `status`: not a usable translation.
        let missing = translation(&root.join("thiếu-vi"), None);
        assert!(check_out_dir(&s(&missing), [missing.clone()]).unwrap_err().contains("thiếu status"));
    }

    #[cfg(unix)]
    fn recent(pdf: &Path, out_dir: &str) -> recents::RecentEntry {
        recents::RecentEntry {
            pdf: s(pdf),
            out_dir: out_dir.into(),
            date: "d".into(),
            total_pages: None,
            model: None,
            pages: None,
            status: recents::RecentStatus::Ok,
            opened_at: "o".into(),
            last_page: None,
            last_read_at: None,
            title: None,
            title_vi: None,
            added_at: None,
        }
    }

    #[test]
    #[cfg(unix)]
    fn only_library_entries_for_the_requested_dir_are_checked() {
        let root = scratch("recentfor");
        let out = translation(&root.join("bài báo-vi"), Some("ok"));
        let raw = s(&out);
        let mine = recent(&root.join("bài báo.pdf"), &raw);
        // Items of other documents, some on a drive no longer mounted: must not be touched when checking this document's directory.
        let others = [recent(Path::new("/Volumes/o-ngu/sach.pdf"), "/Volumes/o-ngu/sach-vi"), recent(&root.join("khác.pdf"), &s(&root.join("khác-vi")))];
        let list = || others.iter().cloned().chain([mine.clone()]).collect::<Vec<_>>();
        let canonical = dunce::canonicalize(&raw).ok();
        assert_eq!(recent_entries_for(list(), Path::new(&raw), canonical.as_deref()), vec![mine.clone()]);
        // A trailing `/` is still the same directory.
        assert_eq!(recent_entries_for(list(), Path::new(&format!("{raw}/")), canonical.as_deref()), vec![mine.clone()]);
        // The item is stored canonicalized, the UI sends a differently written path pointing at the same place.
        let alias = root.join("lối tắt-vi");
        symlink(&out, &alias).unwrap();
        assert_eq!(recent_entries_for(list(), &alias, dunce::canonicalize(&alias).ok().as_deref()), vec![mine.clone()]);
        // A directory with no items: no candidates left, the check rejects it as before.
        let stray = translation(&root.join("lạ-vi"), Some("ok"));
        let none = recent_entries_for(list(), &stray, dunce::canonicalize(&stray).ok().as_deref());
        assert!(none.is_empty());
        assert!(check_out_dir(&s(&stray), recents::trusted(none, &[]).into_iter().map(|e| PathBuf::from(e.out_dir))).is_err());
        // Candidates still go through the library's own check: an item pointing at a directory not derived from the PDF is dropped.
        let planted = recent(&root.join("giả.pdf"), &s(&stray));
        assert!(recents::trusted(recent_entries_for(vec![planted], &stray, None), &[]).is_empty());
        let dirs: Vec<PathBuf> = recents::trusted(recent_entries_for(list(), Path::new(&raw), canonical.as_deref()), &[]).into_iter().map(|e| PathBuf::from(e.out_dir)).collect();
        assert_eq!(check_out_dir(&raw, dirs).unwrap(), out);
    }

    #[test]
    #[cfg(unix)]
    fn strange_dirs_are_rejected() {
        let root = scratch("strange");
        let out = translation(&root.join("doc-vi"), Some("ok"));
        let known = || vec![out.clone(), PathBuf::from("/etc")];
        // /etc has no result.json, even when slipped into the known list.
        assert!(check_out_dir("/etc", known()).is_err());
        // An ordinary directory (like ~/Documents) has no result.json.
        let docs = root.join("Documents");
        fs::create_dir_all(&docs).unwrap();
        assert!(check_out_dir(&s(&docs), [docs.clone()]).unwrap_err().contains("thiếu result.json"));
        // Has a valid result.json, but the app has never seen it.
        let other = translation(&root.join("other-vi"), Some("ok"));
        assert!(check_out_dir(&s(&other), known()).unwrap_err().contains("không phải thư mục bản dịch đã mở"));
        // `..` escaping from a known directory into a foreign one.
        assert!(check_out_dir(&format!("{}/../other-vi", s(&out)), known()).is_err());
        // A symlink inside a known directory pointing outside.
        symlink("/etc", out.join("ra-ngoai")).unwrap();
        assert!(check_out_dir(&s(&out.join("ra-ngoai")), known()).is_err());
        symlink(&other, out.join("sang-ban-khac")).unwrap();
        assert!(check_out_dir(&s(&out.join("sang-ban-khac")), known()).is_err());
        // Relative, empty, nonexistent path.
        for raw in ["", "doc-vi", "./doc-vi", "/khong/co/thu-muc-vi"] {
            assert!(check_out_dir(raw, known()).is_err(), "{raw:?}");
        }
        // Failed translation, broken result.json, result.json is a symlink.
        let failed = translation(&root.join("failed-vi"), Some("error"));
        assert!(check_out_dir(&s(&failed), [failed.clone()]).unwrap_err().contains("chưa thành công"));
        let broken = root.join("broken-vi");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join(RESULT_FILE), "{ hỏng").unwrap();
        assert!(check_out_dir(&s(&broken), [broken.clone()]).is_err());
        let linked = root.join("linked-vi");
        fs::create_dir_all(&linked).unwrap();
        symlink(out.join(RESULT_FILE), linked.join(RESULT_FILE)).unwrap();
        assert!(check_out_dir(&s(&linked), [linked.clone()]).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn symlinked_known_dir_matches_after_canonicalize() {
        let root = scratch("symknown");
        let out = translation(&root.join("doc-vi"), Some("ok"));
        let alias = root.join("alias-vi");
        symlink(&out, &alias).unwrap();
        // Recents stores the path through a symlink, the webview sends the real path (and the other way round).
        assert_eq!(check_out_dir(&s(&out), [alias.clone()]).unwrap(), out);
        assert_eq!(check_out_dir(&s(&alias), [out.clone()]).unwrap(), out);
    }

    #[test]
    fn known_dirs_ignore_relative_paths_and_dedupe() {
        let k = KnownDirs::default();
        let root = Path::new(if cfg!(windows) { "C:\\" } else { "/" });
        k.remember(Path::new("tuong-doi-vi"));
        k.remember(&root.join("a-vi"));
        k.remember(&root.join("a-vi"));
        assert_eq!(k.snapshot(), vec![root.join("a-vi")]);
        for i in 0..MAX_KNOWN_DIRS + 5 {
            k.remember(&root.join(format!("d{i}")));
        }
        assert_eq!(k.snapshot().len(), MAX_KNOWN_DIRS);
    }

    // ----- JSON -----

    #[test]
    fn json_files_round_trip_and_missing_gives_empty() {
        let dir = scratch("roundtrip");
        assert_eq!(load_json::<NotesFile>(&dir).unwrap(), NotesFile::empty());
        assert_eq!(load_json::<ChatFile>(&dir).unwrap(), ChatFile::empty());
        assert_eq!(load_json::<OverridesFile>(&dir).unwrap(), OverridesFile::empty());

        let mut done = highlight("h2");
        done.note = None;
        done.needs_review = Some(true);
        let notes = NotesFile { version: 2, highlights: vec![highlight("h1"), done] };
        save_json(&dir, &notes).unwrap();
        assert_eq!(load_json::<NotesFile>(&dir).unwrap(), notes);
        let text = fs::read_to_string(dir.join(NOTES_FILE)).unwrap();
        assert!(!text.contains("\"note\": null"), "trường tùy chọn trống không được ghi null");

        let chat = ChatFile {
            version: 2,
            messages: vec![
                ChatEntry {
                    id: "m1".into(),
                    role: ChatRole::User,
                    content: "Câu hỏi?\n```json\n{\"a\":1}\n```".into(),
                    paragraph_id: Some("p1".into()),
                    quote: Some("trích".into()),
                    scope: None,
                    citations: vec![],
                    created_at: "t".into(),
                },
                ChatEntry {
                    id: "m2".into(),
                    role: ChatRole::Assistant,
                    content: "Trả lời [1]".into(),
                    paragraph_id: None,
                    quote: None,
                    scope: Some(ChatScope::Book),
                    citations: vec![ChatCitation { box_: None, n: 1, page: 51, paragraph_id: None, translated: false }],
                    created_at: "t".into(),
                },
            ],
        };
        save_json(&dir, &chat).unwrap();
        assert_eq!(load_json::<ChatFile>(&dir).unwrap(), chat);

        let mut items = BTreeMap::new();
        items.insert("p1-01-aaaaaa".to_string(), OverrideItem { source_key: "k1".into(), src_text: "Hello {v1}".into(), translation: "Xin chào {v1} <style id='2'>x</style>".into() });
        let overrides = OverridesFile { version: 1, items };
        save_json(&dir, &overrides).unwrap();
        assert_eq!(load_json::<OverridesFile>(&dir).unwrap(), overrides);
        // Readable by the core: the form {"version":1,"items":{pid:{source_key,src_text,translation}}}.
        let raw: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join(OVERRIDES_FILE)).unwrap()).unwrap();
        assert_eq!(raw["items"]["p1-01-aaaaaa"]["source_key"], "k1");
        assert!(leftovers(&dir).is_empty());
    }

    #[test]
    fn corrupt_file_is_reported_and_left_untouched_on_load() {
        let dir = scratch("corrupt");
        let path = dir.join(NOTES_FILE);
        fs::write(&path, "{ \"version\": 2, \"highlights\": [ hỏng").unwrap();
        let err = load_json::<NotesFile>(&dir).unwrap_err();
        assert!(err.contains("hỏng") && err.contains(NOTES_FILE), "{err}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "{ \"version\": 2, \"highlights\": [ hỏng", "đọc không được sửa file");
        // Wrong version, wrong type, unknown field: also broken.
        for bad in [r#"{"version":0,"highlights":[]}"#, r#"{"version":3,"highlights":[]}"#, r#"{"version":2,"highlights":{}}"#, r#"{"version":2,"highlights":[],"x":1}"#, "[]"] {
            fs::write(&path, bad).unwrap();
            assert!(load_json::<NotesFile>(&dir).is_err(), "{bad}");
        }
        // Saving (on the user's own action) over a broken old file: the old file is kept as .bak, not lost.
        fs::write(&path, "{ hỏng").unwrap();
        save_json(&dir, &NotesFile::empty()).unwrap();
        assert_eq!(load_json::<NotesFile>(&dir).unwrap(), NotesFile::empty());
        let backups: Vec<_> = fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with("notes.json.hong-")).collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read_to_string(backups[0].path()).unwrap(), "{ hỏng");
        // A BOM at the start of the file (hand-edited in a text editor) is still readable.
        fs::write(&path, "\u{feff}{\"version\":2,\"highlights\":[]}").unwrap();
        assert_eq!(load_json::<NotesFile>(&dir).unwrap(), NotesFile::empty());
    }

    #[test]
    fn malformed_payloads_are_rejected_before_writing() {
        // Tauri deserializes arguments with serde: malformed JSON cannot become the struct.
        for bad in [
            r#"{"version":2,"highlights":[{"id":"h"}]}"#,
            r#"{"version":2,"highlights":[{"id":"h","paragraph_id":"p","side":"left","page":1,"color":"yellow","rects":[],"text":"","offset":0,"created_at":"t"}]}"#,
            r#"{"version":2,"highlights":[{"id":"h","paragraph_id":"p","side":"src","page":1,"color":"yellow","rects":[[0,0,1]],"text":"","offset":0,"created_at":"t"}]}"#,
            r#"{"version":2,"highlights":[{"id":"h","paragraph_id":"p","side":"src","page":1,"color":"yellow","rects":[],"text":"","offset":1.5,"created_at":"t"}]}"#,
            r#"{"version":2,"highlights":[],"path":"/etc/passwd"}"#,
            // Missing color, or a color outside the four colors.
            r#"{"version":2,"highlights":[{"id":"h","paragraph_id":"p","side":"src","page":1,"rects":[],"text":"","offset":0,"created_at":"t"}]}"#,
            r#"{"version":2,"highlights":[{"id":"h","paragraph_id":"p","side":"src","page":1,"color":"purple","rects":[],"text":"","offset":0,"created_at":"t"}]}"#,
        ] {
            assert!(serde_json::from_str::<NotesFile>(bad).is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<ChatFile>(r#"{"version":1,"messages":[{"id":"m","role":"system","content":"x","created_at":"t"}]}"#).is_err());
        // Right type but breaking the rules: nothing is written.
        let dir = scratch("malformed");
        assert!(save_json(&dir, &NotesFile { version: 1, highlights: vec![] }).unwrap_err().contains("version phải là 2"));
        assert!(save_json(&dir, &ChatFile { version: 1, messages: vec![] }).unwrap_err().contains("version phải là 2"));
        assert!(save_json(&dir, &ChatFile { version: 3, messages: vec![] }).unwrap_err().contains("version phải là 2"));
        assert!(save_json(&dir, &OverridesFile { version: 2, items: BTreeMap::new() }).unwrap_err().contains("version phải là 1"));
        let mut h = highlight("h");
        h.page = 0;
        assert!(save_json(&dir, &NotesFile { version: 2, highlights: vec![h] }).is_err());
        assert!(save_json(&dir, &NotesFile { version: 2, highlights: vec![highlight(" ")] }).is_err());
        let mut items = BTreeMap::new();
        items.insert("p".to_string(), OverrideItem { source_key: "".into(), src_text: "".into(), translation: "x".into() });
        assert!(save_json(&dir, &OverridesFile { version: 1, items }).is_err());
        assert!(!dir.join(NOTES_FILE).exists() && !dir.join(OVERRIDES_FILE).exists());
        assert!(leftovers(&dir).is_empty());
    }

    #[test]
    fn highlight_without_paragraph_is_saved_like_the_app_writes_it() {
        // The app stores a highlight outside every paragraph (or made before there was a map) with an empty paragraph_id and offset -1 (state/notes.ts).
        let dir = scratch("nopara");
        let raw = r#"{"version":2,"highlights":[{"id":"h","paragraph_id":"","side":"dst","page":3,"color":"green","rects":[[0.1,0.1,0.2,0.2]],"text":"chữ","offset":-1,"created_at":"t"}]}"#;
        let notes: NotesFile = serde_json::from_str(raw).unwrap();
        save_json(&dir, &notes).unwrap();
        assert_eq!(load_json::<NotesFile>(&dir).unwrap(), notes);
        let mut bad = notes.clone();
        bad.highlights[0].offset = -2;
        assert!(save_json(&dir, &bad).unwrap_err().contains("offset"));
    }

    #[test]
    fn oversized_data_is_refused_both_ways() {
        let dir = scratch("size");
        let mut h = highlight("h");
        h.note = Some("x".repeat(MAX_FILE_BYTES as usize + 1));
        let err = save_json(&dir, &NotesFile { version: 2, highlights: vec![h] }).unwrap_err();
        assert!(err.contains("quá lớn"), "{err}");
        assert!(!dir.join(NOTES_FILE).exists());
        assert!(leftovers(&dir).is_empty());
        // File too large on disk: reports an error, not read.
        let f = fs::File::create(dir.join(CHAT_FILE)).unwrap();
        f.set_len(MAX_FILE_BYTES + 1).unwrap();
        assert!(load_json::<ChatFile>(&dir).unwrap_err().contains("quá lớn"));
    }

    #[test]
    fn notes_are_written_compactly_so_many_rects_stay_small() {
        let dir = scratch("compact");
        let mut h = highlight("nhiều-hình");
        h.rects = (0..500).map(|i| Box4([0.123456789, 0.2 + i as f64 / 10_000.0, 0.876543211, 0.3])).collect();
        let notes = NotesFile { version: 2, highlights: vec![h] };
        save_json(&dir, &notes).unwrap();
        let text = fs::read_to_string(dir.join(NOTES_FILE)).unwrap();
        // Pretty-printing puts each number on its own indented line (more than 40 KB for 500 shapes); the compact form is about half.
        assert_eq!(text.lines().count(), 1, "một dòng JSON gọn");
        assert!(text.len() < 45_000, "{} byte", text.len());
        // Approximate comparison: serde_json (without `float_roundtrip`) may read a float back off by the last bit.
        let back = load_json::<NotesFile>(&dir).unwrap();
        assert_eq!(back.highlights.len(), 1);
        let (a, b) = (&back.highlights[0].rects, &notes.highlights[0].rects);
        assert_eq!(a.len(), 500);
        assert!(a.iter().zip(b).all(|(x, y)| x.iter().zip(y.iter()).all(|(p, q)| (p - q).abs() < 1e-12)));
    }

    #[test]
    fn failed_write_leaves_no_temp_file_and_keeps_old_content() {
        let dir = scratch("failwrite");
        save_json(&dir, &NotesFile { version: 2, highlights: vec![highlight("cũ")] }).unwrap();
        // The target is a directory: rename fails after the temp file has been written.
        let blocked = scratch("failwrite-dir");
        fs::create_dir_all(blocked.join(CHAT_FILE).join("x")).unwrap();
        assert!(save_json(&blocked, &ChatFile::empty()).is_err());
        assert!(leftovers(&blocked).is_empty());
        assert_eq!(load_json::<NotesFile>(&dir).unwrap().highlights[0].id, "cũ");
    }

    #[test]
    #[cfg(unix)]
    fn symlinked_sidecar_file_is_not_followed() {
        let dir = scratch("symfile");
        let secret = dir.join("bi-mat.txt");
        fs::write(&secret, "{\"version\":1,\"highlights\":[]}").unwrap();
        symlink(&secret, dir.join(NOTES_FILE)).unwrap();
        assert!(load_json::<NotesFile>(&dir).unwrap_err().contains("không phải file thường"));
        // Saving replaces the symlink itself (moved to .bak), never writing through the symlink into its target.
        save_json(&dir, &NotesFile { version: 2, highlights: vec![highlight("h")] }).unwrap();
        assert_eq!(fs::read_to_string(&secret).unwrap(), "{\"version\":1,\"highlights\":[]}");
        assert!(!dir.join(NOTES_FILE).symlink_metadata().unwrap().file_type().is_symlink());
    }

    #[test]
    #[cfg(unix)]
    fn read_limited_refuses_symlinks_fifos_and_oversized_files_without_hanging() {
        let dir = scratch("readlimited");
        assert_eq!(read_limited(&dir.join("khong-co.json"), 10).unwrap(), None);
        fs::write(dir.join("vua.json"), b"0123456789").unwrap();
        assert_eq!(read_limited(&dir.join("vua.json"), 10).unwrap().unwrap(), b"0123456789");
        assert!(read_limited(&dir.join("vua.json"), 9).unwrap_err().contains("quá lớn"));
        // A symlink to a regular file, a dangling symlink: not followed.
        symlink(dir.join("vua.json"), dir.join("lien-ket.json")).unwrap();
        assert!(read_limited(&dir.join("lien-ket.json"), 10).unwrap_err().contains("không phải file thường"));
        symlink(dir.join("mat-tich"), dir.join("treo.json")).unwrap();
        assert!(read_limited(&dir.join("treo.json"), 10).unwrap_err().contains("không phải file thường"));
        // A directory, a FIFO (with no writer: a normal open would hang).
        fs::create_dir_all(dir.join("thu-muc.json")).unwrap();
        assert!(read_limited(&dir.join("thu-muc.json"), 10).unwrap_err().contains("không phải file thường"));
        let fifo = dir.join("ong.json");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: the path is a valid C string inside the test's temp directory.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(read_limited(&fifo, 10).unwrap_err().contains("không phải file thường"));
    }

    #[test]
    fn concurrent_writers_never_corrupt_the_file() {
        let dir = scratch("concurrent");
        let a = NotesFile { version: 2, highlights: (0..200).map(|i| highlight(&format!("a{i}"))).collect() };
        let b = NotesFile { version: 2, highlights: (0..150).map(|i| highlight(&format!("b{i}"))).collect() };
        let handles: Vec<_> = [a.clone(), b.clone()]
            .into_iter()
            .map(|notes| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    for _ in 0..40 {
                        save_json(&dir, &notes).unwrap();
                        let now = load_json::<NotesFile>(&dir).expect("file luôn đọc được giữa các lần ghi");
                        assert!(now.highlights.len() == 200 || now.highlights.len() == 150);
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let last = load_json::<NotesFile>(&dir).unwrap();
        assert!(last == a || last == b);
        assert!(leftovers(&dir).is_empty());
        assert!(!fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains(".bak")));
    }

    // ----- glossary-user.csv -----

    fn term(s: &str, t: &str) -> UserTerm {
        UserTerm { source: s.into(), target: t.into() }
    }

    #[test]
    fn glossary_round_trips_tricky_cells() {
        let dir = scratch("glossary");
        assert!(load_glossary_file(&dir).unwrap().is_empty());
        let terms = vec![
            term("self-attention", "tự chú ý"),
            term("encoder, decoder", "bộ mã hóa, bộ giải mã"),
            term("the \"BERT\" model", "mô hình \"BERT\""),
            term("multi\nline", "nhiều\r\ndòng"),
            term("Đ ư ợ c", "tiếng Việt có dấu ỡ ữ"),
        ];
        save_glossary_file(&dir, &terms).unwrap();
        assert_eq!(load_glossary_file(&dir).unwrap(), terms);
        let raw = fs::read_to_string(dir.join(USER_GLOSSARY_FILE)).unwrap();
        assert!(raw.starts_with("source,target,tgt_lng\r\nself-attention,tự chú ý,vi\r\n"), "{raw}");
        assert!(raw.contains("\"encoder, decoder\",\"bộ mã hóa, bộ giải mã\",vi"));
        assert!(raw.contains("\"the \"\"BERT\"\" model\""));
        assert!(leftovers(&dir).is_empty());
    }

    #[test]
    fn glossary_reads_python_and_excel_variants() {
        // BOM, \n instead of \r\n, columns in another order, empty lines, rows missing the translation, extra whitespace.
        let text = "\u{feff}tgt_lng,target,source\n\nvi,  tự chú ý ,self-attention\nvi,,bỏ qua\n\"vi\",\"a, b\",\"x\"\"y\"\n";
        assert_eq!(parse_user_glossary(text.as_bytes()).unwrap(), vec![term("self-attention", "tự chú ý"), term("x\"y", "a, b")]);
        assert!(parse_user_glossary(b"").unwrap().is_empty());
        assert!(parse_user_glossary("source,target,tgt_lng\r\n".as_bytes()).unwrap().is_empty());
        // No line ending at the end of the file.
        assert_eq!(parse_user_glossary(b"source,target\nlayer,l\xe1\xbb\x9bp").unwrap(), vec![term("layer", "lớp")]);
        // Broken: missing column, unclosed quote, not UTF-8.
        assert!(parse_user_glossary(b"src,dst\na,b\n").unwrap_err().contains("thiếu cột"));
        assert!(parse_user_glossary(b"source,target\n\"a,b\n").is_err());
        assert!(parse_user_glossary(b"source,target\n\xff\xfe,x\n").is_err());
    }

    #[test]
    fn glossary_rejects_empty_terms_and_corrupt_file_is_kept() {
        let dir = scratch("glossary-bad");
        assert!(save_glossary_file(&dir, &[term("  ", "x")]).is_err());
        assert!(save_glossary_file(&dir, &[term("x", "")]).is_err());
        assert!(!dir.join(USER_GLOSSARY_FILE).exists());
        fs::write(dir.join(USER_GLOSSARY_FILE), "source,target\n\"không đóng").unwrap();
        assert!(load_glossary_file(&dir).unwrap_err().contains("hỏng"));
        assert_eq!(fs::read_to_string(dir.join(USER_GLOSSARY_FILE)).unwrap(), "source,target\n\"không đóng");
    }

    // ----- paragraphs.json -----

    #[test]
    fn paragraph_map_is_read_only_and_checked() {
        let dir = scratch("parmap");
        assert_eq!(load_map_file(&dir).unwrap(), None);
        let map = serde_json::json!({"version": 1, "source_pdf": "a.pdf", "run_started_at": "t", "paragraphs": [{"id": "p1-01-aaaaaa", "page": 1}]});
        fs::write(dir.join(PARAGRAPHS_FILE), map.to_string()).unwrap();
        assert_eq!(load_map_file(&dir).unwrap(), Some(map));
        fs::write(dir.join(PARAGRAPHS_FILE), r#"{"version":2,"paragraphs":[]}"#).unwrap();
        assert!(load_map_file(&dir).is_err());
        fs::write(dir.join(PARAGRAPHS_FILE), "không phải json").unwrap();
        assert!(load_map_file(&dir).unwrap_err().contains("hỏng"));
    }

    // ----- rebuild baseline -----

    #[test]
    #[cfg(unix)]
    fn rebuild_baseline_reads_core_files_leniently() {
        let dir = scratch("baseline");
        assert_eq!(load_baseline(&dir).unwrap(), RebuildBaseline { applied: None, memory: None });
        // Exactly the form the core writes (edits.save_applied, memory.save).
        fs::write(dir.join(APPLIED_FILE), r#"{"self-attention": {"source": "Self-Attention", "target": "tự chú ý"}, "hỏng": {"source": 1}}"#).unwrap();
        fs::write(dir.join(MEMORY_FILE), r#"{"version": 1, "items": {"abc": {"src": "Hello {v1}", "out": "Xin chào {v1}"}, "x": {"src": "y"}}}"#).unwrap();
        let b = load_baseline(&dir).unwrap();
        assert_eq!(b.applied, Some(vec![term("Self-Attention", "tự chú ý")]));
        assert_eq!(b.memory, Some(BTreeMap::from([("abc".to_string(), "Xin chào {v1}".to_string())])));
        // Broken or wrong version: treated as missing, no error.
        fs::write(dir.join(APPLIED_FILE), "[1, 2]").unwrap();
        fs::write(dir.join(MEMORY_FILE), r#"{"version": 2, "items": {}}"#).unwrap();
        assert_eq!(load_baseline(&dir).unwrap(), RebuildBaseline { applied: None, memory: None });
        fs::write(dir.join(MEMORY_FILE), "{ hỏng").unwrap();
        assert_eq!(load_baseline(&dir).unwrap().memory, None);
        // Symlinks are not followed.
        fs::remove_file(dir.join(APPLIED_FILE)).unwrap();
        let secret = dir.join("ngoai.json");
        fs::write(&secret, r#"{"a": {"source": "a", "target": "b"}}"#).unwrap();
        symlink(&secret, dir.join(APPLIED_FILE)).unwrap();
        assert_eq!(load_baseline(&dir).unwrap().applied, None);
    }

    // ----- notes.json version 2 -----

    #[test]
    fn notes_v2_round_trip_with_colors() {
        let dir = scratch("notesv2");
        let mut blue = highlight("xanh");
        blue.color = HighlightColor::Blue;
        let notes = NotesFile { version: 2, highlights: vec![highlight("vàng"), blue] };
        save_json(&dir, &notes).unwrap();
        assert_eq!(load_json::<NotesFile>(&dir).unwrap(), notes);
        let raw: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join(NOTES_FILE)).unwrap()).unwrap();
        assert_eq!((raw["version"].as_u64(), raw["highlights"][1]["color"].as_str()), (Some(2), Some("blue")));
        // chat.json is version 2, overrides.json is still version 1.
        save_json(&dir, &ChatFile::empty()).unwrap();
        assert!(fs::read_to_string(dir.join(CHAT_FILE)).unwrap().contains("\"version\":2"));
        assert_eq!(OverridesFile::empty().version, 1);
    }

    // ----- format versions -----

    fn version_fixture(stem: &str, version: u32) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/sidecar-versions/{stem}.v{version}.json"));
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("thiếu file mẫu {}: {e}", path.display()))
    }

    /// Every released version of `T` has a sample file that still loads at the current version, and loading never writes.
    fn assert_every_version_loads<T: SidecarJson + std::fmt::Debug>() {
        let stem = T::FILE.trim_end_matches(".json");
        for version in 1..=T::VERSION {
            let dir = scratch(&format!("versions-{stem}-{version}"));
            let raw = version_fixture(stem, version);
            fs::write(dir.join(T::FILE), &raw).unwrap();
            let loaded = load_json::<T>(&dir).unwrap_or_else(|e| panic!("{stem} v{version}: {e}"));
            assert_eq!(loaded.version(), T::VERSION, "{stem} v{version}");
            assert_eq!(fs::read_to_string(dir.join(T::FILE)).unwrap(), raw, "đọc {stem} v{version} không được sửa file");
            // Saving writes the current version.
            save_json(&dir, &loaded).unwrap();
            let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join(T::FILE)).unwrap()).unwrap();
            assert_eq!(saved["version"].as_u64(), Some(u64::from(T::VERSION)), "{stem} v{version}");
        }
    }

    #[test]
    fn every_released_version_of_each_sidecar_file_loads() {
        assert_every_version_loads::<NotesFile>();
        assert_every_version_loads::<ChatFile>();
        assert_every_version_loads::<OverridesFile>();
    }

    #[test]
    fn notes_v1_gets_the_default_color_and_keeps_every_highlight() {
        let dir = scratch("notesv1");
        fs::write(dir.join(NOTES_FILE), version_fixture("notes", 1)).unwrap();
        let notes = load_json::<NotesFile>(&dir).unwrap();
        assert_eq!(notes.highlights.len(), 2);
        assert!(notes.highlights.iter().all(|h| h.color == HighlightColor::Yellow));
        assert_eq!(notes.highlights[1].note.as_deref(), Some("ghi chú"));
        save_json(&dir, &notes).unwrap();
        assert_eq!(load_json::<NotesFile>(&dir).unwrap(), notes);
        let backups = fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().contains(".hong-")).count();
        assert_eq!(backups, 0, "file cũ đọc được thì không bị coi là hỏng");
    }

    #[test]
    fn chat_v1_loads_unchanged_and_is_only_rewritten_on_save() {
        let dir = scratch("chatv1");
        let raw = version_fixture("chat", 1);
        fs::write(dir.join(CHAT_FILE), &raw).unwrap();
        let chat = load_json::<ChatFile>(&dir).unwrap();
        assert_eq!(chat.version, 2);
        assert_eq!(chat.messages.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["Câu hỏi?", "Trả lời"]);
        assert!(chat.messages.iter().all(|m| m.scope.is_none() && m.citations.is_empty()));
        assert_eq!(fs::read_to_string(dir.join(CHAT_FILE)).unwrap(), raw, "chỉ đọc thì không ghi lại file");
        save_json(&dir, &chat).unwrap();
        assert!(fs::read_to_string(dir.join(CHAT_FILE)).unwrap().starts_with("{\"version\":2,"));
        assert_eq!(load_json::<ChatFile>(&dir).unwrap(), chat);
    }

    #[test]
    fn chat_citations_numbered_and_paged_from_one() {
        let dir = scratch("chatcite");
        let answer = |n: u32, page: u32| ChatFile {
            version: 2,
            messages: vec![ChatEntry {
                id: "a".into(),
                role: ChatRole::Assistant,
                content: "x".into(),
                paragraph_id: None,
                quote: None,
                scope: Some(ChatScope::Book),
                citations: vec![ChatCitation { box_: None, n, page, paragraph_id: None, translated: false }],
                created_at: "t".into(),
            }],
        };
        assert!(save_json(&dir, &answer(0, 3)).unwrap_err().contains("số 0"));
        assert!(save_json(&dir, &answer(1, 0)).unwrap_err().contains("trang 0"));
        let boxed = |b: [f64; 4]| {
            let mut file = answer(1, 3);
            file.messages[0].citations[0].box_ = Some(b);
            file
        };
        assert!(save_json(&dir, &boxed([0.1, 0.2, 1.5, 0.4])).unwrap_err().contains("ngoài trang"));
        assert!(save_json(&dir, &boxed([0.9, 0.2, 0.1, 0.4])).unwrap_err().contains("ngoài trang"));
        assert!(!dir.join(CHAT_FILE).exists());
        save_json(&dir, &boxed([0.1, 0.2, 0.9, 0.4])).unwrap();
        assert!(std::fs::read_to_string(dir.join(CHAT_FILE)).unwrap().contains(r#""translated":false,"box":[0.1,0.2,0.9,0.4]}"#));
        save_json(&dir, &answer(1, 3)).unwrap();
        assert!(serde_json::from_str::<ChatFile>(r#"{"version":2,"messages":[{"id":"a","role":"assistant","content":"x","citations":[{"n":1,"page":1,"translated":true,"text":"đoạn sách"}],"created_at":"t"}]}"#).is_err(), "không lưu đoạn trích sách");
        assert!(serde_json::from_str::<ChatFile>(r#"{"version":2,"messages":[{"id":"a","role":"assistant","content":"x","scope":"library","created_at":"t"}]}"#).is_err());
    }

    /// The citation table costs little: the longest history the app keeps (1000 messages), each answer with 20 citations, fits the limit.
    #[test]
    fn chat_with_a_full_history_of_cited_answers_fits_the_file_limit() {
        let dir = scratch("chatsize");
        let citations: Vec<ChatCitation> = (1..=20).map(|n| ChatCitation { box_: Some([0.1, 0.2, 0.9, 0.4]), n, page: 1000 + n, paragraph_id: Some(format!("p{n}-01-3f9a1c")), translated: n % 2 == 0 }).collect();
        let messages = (0..1000)
            .map(|i| ChatEntry {
                id: format!("c{i:04}"),
                role: ChatRole::Assistant,
                content: "Câu trả lời có trích dẫn [1] ".repeat(60),
                paragraph_id: None,
                quote: None,
                scope: Some(ChatScope::Book),
                citations: citations.clone(),
                created_at: "2026-12-03T10:00:00.000Z".into(),
            })
            .collect();
        let chat = ChatFile { version: 2, messages };
        save_json(&dir, &chat).unwrap();
        let size = fs::metadata(dir.join(CHAT_FILE)).unwrap().len();
        assert!(size < MAX_FILE_BYTES, "{size} byte");
        assert_eq!(load_json::<ChatFile>(&dir).unwrap(), chat);
    }

    #[test]
    fn file_newer_than_the_app_is_refused_with_a_clear_message_and_kept() {
        let dir = scratch("newer");
        let newer = r#"{"version":3,"highlights":[],"future":true}"#;
        fs::write(dir.join(NOTES_FILE), newer).unwrap();
        let err = load_json::<NotesFile>(&dir).unwrap_err();
        assert!(err.contains("mới hơn") && err.contains("cập nhật"), "{err}");
        assert_eq!(fs::read_to_string(dir.join(NOTES_FILE)).unwrap(), newer);
    }

    // ----- review.jsonl -----

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    /// Copy of a sample directory in a temp directory (to add symlinks, FIFOs, oversized files).
    fn copy_fixture(name: &str, scratch_name: &str) -> PathBuf {
        let dir = scratch(scratch_name);
        for entry in fs::read_dir(fixture(name)).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
        }
        dir
    }

    #[test]
    fn review_keeps_current_runs_and_the_newest_line_per_source_key() {
        let rows = load_review_file(&fixture("review/bai-bao-vi")).unwrap();
        let keys: Vec<_> = rows.iter().map(|r| (r.source_key.as_str(), r.run_id.as_str())).collect();
        // k-old belongs to a run no longer in run_ids; the items line and the broken line are skipped; k1 takes the rebuild's line.
        assert_eq!(keys, [("k2", "20261028T091500-a1b2c3"), ("k1", "20261102T140000-d4e5f6")]);
        assert_eq!(rows[0].status, ReviewStatus::Rejected);
        assert_eq!(rows[0].reason.as_deref(), Some("mất placeholder {v1}"));
        assert_eq!(rows[1].final_text.as_deref(), Some("Mô hình được tiền huấn luyện"));
        let out = serde_json::to_value(&rows[1]).unwrap();
        assert_eq!(out["final"], "Mô hình được tiền huấn luyện");
        assert!(out.get("reason").is_none(), "trường trống không gửi");
    }

    #[test]
    fn review_without_log_or_run_ids_is_empty() {
        let dir = copy_fixture("review/bai-bao-vi", "review-empty");
        fs::remove_file(dir.join(REVIEW_FILE)).unwrap();
        assert!(load_review_file(&dir).unwrap().is_empty());
        let dir = copy_fixture("review/bai-bao-vi", "review-noids");
        fs::write(dir.join(RESULT_FILE), r#"{"status":"ok","finished_at":"t"}"#).unwrap();
        assert!(load_review_file(&dir).unwrap().is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn review_refuses_oversized_symlinked_and_fifo_logs() {
        let dir = copy_fixture("review/bai-bao-vi", "review-big");
        let f = fs::OpenOptions::new().write(true).open(dir.join(REVIEW_FILE)).unwrap();
        f.set_len(MAX_LOG_BYTES + 1).unwrap();
        assert!(load_review_file(&dir).unwrap_err().contains("quá lớn"));

        let dir = copy_fixture("review/bai-bao-vi", "review-link");
        let outside = dir.join("ngoai.jsonl");
        fs::rename(dir.join(REVIEW_FILE), &outside).unwrap();
        symlink(&outside, dir.join(REVIEW_FILE)).unwrap();
        assert!(load_review_file(&dir).unwrap_err().contains("không phải file thường"));

        let dir = copy_fixture("review/bai-bao-vi", "review-fifo");
        fs::remove_file(dir.join(REVIEW_FILE)).unwrap();
        let c = std::ffi::CString::new(dir.join(REVIEW_FILE).to_str().unwrap()).unwrap();
        // SAFETY: the path is a valid C string inside the test's temp directory.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(load_review_file(&dir).unwrap_err().contains("không phải file thường"));
    }

    // ----- runs.jsonl -----

    #[test]
    fn parse_runs_reads_lines_with_and_without_source_lang() {
        let base = r#""run_id":"r1","kind":"translate","status":"ok","started_at":"2026-11-27T10:00:00+07:00","finished_at":"2026-11-27T10:05:00+07:00","model":"m","review_model":"m","pages":"1-4","page_count":4,"chars":12889,"usage":{},"cost_usd":0.05,"timing":{"translate_s":70.0},"reviewed_items":3,"changed_items":1"#;
        let bytes = format!("{{{base}}}\n{{\"source_lang\":\"ja\",{base}}}\n{{\"source_lang\":null,{base}}}\n").into_bytes();
        let runs = parse_runs(&bytes);
        assert_eq!(runs.len(), 3, "dòng cũ không có source_lang vẫn đọc được");
        assert_eq!(runs[0].source_lang, None);
        assert_eq!(runs[1].source_lang.as_deref(), Some("ja"));
        assert_eq!(runs[2].source_lang, None);
        let json = serde_json::to_string(&runs[0]).unwrap();
        assert!(!json.contains("source_lang"), "dòng cũ không được thêm khóa khi gửi cho webview: {json}");
        assert!(serde_json::to_string(&runs[1]).unwrap().contains("\"source_lang\":\"ja\""));
    }

    fn library_entry(pdf: &str, out_dir: &Path) -> recents::RecentEntry {
        recents::RecentEntry {
            pdf: pdf.into(),
            out_dir: s(out_dir),
            date: "d".into(),
            total_pages: None,
            model: None,
            pages: None,
            status: recents::RecentStatus::Ok,
            opened_at: "o".into(),
            last_page: None,
            last_read_at: None,
            title: None,
            title_vi: None,
            added_at: None,
        }
    }

    #[test]
    fn run_stats_gather_translate_rebuild_append_and_failed_runs() {
        let cache = RunStatsCache::default();
        let entries = [library_entry("/a/bai-bao.pdf", &fixture("run-stats/bai-bao-vi")), library_entry("/a/sach.pdf", &fixture("run-stats/sach-vi"))];
        let stats = collect_run_stats(&entries, &cache);
        assert_eq!(stats.skipped, 0);
        let kinds: Vec<_> = stats.runs.iter().map(|r| (r.pdf.as_str(), r.run.kind, r.run.status)).collect();
        assert_eq!(
            kinds,
            [
                ("/a/bai-bao.pdf", RunKind::Translate, RunStatus::Ok),
                ("/a/bai-bao.pdf", RunKind::Rebuild, RunStatus::Ok),
                ("/a/sach.pdf", RunKind::Translate, RunStatus::Ok),
                ("/a/sach.pdf", RunKind::Append, RunStatus::Error),
                ("/a/sach.pdf", RunKind::Append, RunStatus::Ok),
            ],
            "dòng hỏng bị bỏ"
        );
        let failed = &stats.runs[3].run;
        assert_eq!((failed.cost_usd, failed.timing["translate_s"]), (Some(0.08), None));
        assert_eq!(stats.runs[4].run.review_model, None);
        let out = serde_json::to_value(&stats.runs[0]).unwrap();
        assert_eq!((out["pdf"].as_str(), out["kind"].as_str(), out["usage"]["review"]["cost_usd"].as_f64()), (Some("/a/bai-bao.pdf"), Some("translate"), Some(0.13)));
    }

    #[test]
    #[cfg(unix)]
    fn run_stats_skip_unreadable_ledgers_and_follow_appends() {
        let cache = RunStatsCache::default();
        let live = copy_fixture("run-stats/bai-bao-vi", "runs-live");
        let linked = scratch("runs-link");
        symlink(fixture("run-stats/sach-vi/runs.jsonl"), linked.join(RUNS_FILE)).unwrap();
        let empty = scratch("runs-none");
        let entries = [library_entry("/a.pdf", &live), library_entry("/b.pdf", &linked), library_entry("/c.pdf", &empty), library_entry("/d.pdf", &live)];
        let first = collect_run_stats(&entries, &cache);
        assert_eq!((first.runs.len(), first.skipped), (2, 1), "symlink bị bỏ qua, thư mục chưa có sổ không tính, thư mục trùng đọc một lần");
        // The core appends a line: the next read sees the new line (the file size changed) instead of using the cached copy.
        let line = fs::read_to_string(fixture("run-stats/sach-vi/runs.jsonl")).unwrap().lines().next().unwrap().to_string();
        let mut f = fs::OpenOptions::new().append(true).open(live.join(RUNS_FILE)).unwrap();
        writeln!(f, "{line}").unwrap();
        assert_eq!(collect_run_stats(&entries, &cache).runs.len(), 3);
    }

    // ----- packages/contracts corpus: same decisions and same bytes as the hand-written types had -----

    use crate::contract_corpus::{assert_decisions, assert_in_order, files, lines, schema_order, Keys};

    /// Bytes `save_json` writes for `bytes` once parsed (the corpus files are formatted like the app writes them).
    fn rewritten<T: SidecarJson>(bytes: &[u8], scratch_name: &str) -> Vec<u8> {
        let dir = scratch(scratch_name);
        save_json(&dir, &parse_json::<T>(bytes).unwrap()).unwrap();
        fs::read(dir.join(T::FILE)).unwrap()
    }

    #[test]
    fn app_written_corpus_files_are_rewritten_byte_for_byte() {
        for (name, bytes) in files("corpus/notes") {
            assert_eq!(String::from_utf8(rewritten::<NotesFile>(&bytes, "bytes-notes")).unwrap(), String::from_utf8(bytes).unwrap(), "notes/{name}");
        }
        for (name, bytes) in files("corpus/chat") {
            assert_eq!(String::from_utf8(rewritten::<ChatFile>(&bytes, "bytes-chat")).unwrap(), String::from_utf8(bytes).unwrap(), "chat/{name}");
        }
        for (name, bytes) in files("corpus/overrides") {
            assert_eq!(String::from_utf8(rewritten::<OverridesFile>(&bytes, "bytes-overrides")).unwrap(), String::from_utf8(bytes).unwrap(), "overrides/{name}");
        }
    }

    /// What the web UI sends, keys in any order: the file always gets the same bytes.
    #[test]
    fn saved_notes_chat_and_overrides_have_fixed_bytes() {
        let notes = r#"{"highlights":[{"created_at":"2026-11-21T10:00:00+07:00","note":"ghi chú có <b>HTML</b> và 😀","offset":17,"text":"tự chú ý, \"đa đầu\"\nxuống dòng","rects":[[0.1,0.2,0.3,0.25],[0.1,0.26,0.5,0.3]],"color":"yellow","page":2,"side":"dst","paragraph_id":"p1-01-aaaaaa","id":"h1"},{"needs_review":true,"id":"h2","paragraph_id":"","side":"src","page":1,"color":"red","rects":[[0,0,1,1]],"text":"","offset":-1,"created_at":"t"}],"version":2}"#;
        let expected = "{\"version\":2,\"highlights\":[{\"id\":\"h1\",\"paragraph_id\":\"p1-01-aaaaaa\",\"side\":\"dst\",\"page\":2,\"color\":\"yellow\",\"rects\":[[0.1,0.2,0.3,0.25],[0.1,0.26,0.5,0.3]],\"text\":\"tự chú ý, \\\"đa đầu\\\"\\nxuống dòng\",\"offset\":17,\"note\":\"ghi chú có <b>HTML</b> và 😀\",\"created_at\":\"2026-11-21T10:00:00+07:00\"},{\"id\":\"h2\",\"paragraph_id\":\"\",\"side\":\"src\",\"page\":1,\"color\":\"red\",\"rects\":[[0.0,0.0,1.0,1.0]],\"text\":\"\",\"offset\":-1,\"created_at\":\"t\",\"needs_review\":true}]}\n";
        assert_eq!(String::from_utf8(rewritten::<NotesFile>(notes.as_bytes(), "fixed-notes")).unwrap(), expected);
        let chat = r#"{"messages":[{"created_at":"t","quote":"trích","paragraph_id":"p1","content":"Câu hỏi?\n```json\n{\"a\":1}\n```","role":"user","id":"m1"},{"citations":[{"translated":true,"paragraph_id":"p3","page":3,"n":1},{"translated":false,"page":51,"n":2}],"role":"assistant","scope":"book","id":"m2","content":"Trả lời [1] [2]","created_at":"t"}],"version":2}"#;
        let expected = "{\"version\":2,\"messages\":[{\"id\":\"m1\",\"role\":\"user\",\"content\":\"Câu hỏi?\\n```json\\n{\\\"a\\\":1}\\n```\",\"paragraph_id\":\"p1\",\"quote\":\"trích\",\"created_at\":\"t\"},{\"id\":\"m2\",\"role\":\"assistant\",\"content\":\"Trả lời [1] [2]\",\"scope\":\"book\",\"citations\":[{\"n\":1,\"page\":3,\"paragraph_id\":\"p3\",\"translated\":true},{\"n\":2,\"page\":51,\"translated\":false}],\"created_at\":\"t\"}]}\n";
        assert_eq!(String::from_utf8(rewritten::<ChatFile>(chat.as_bytes(), "fixed-chat")).unwrap(), expected);
        let overrides = r#"{"items":{"p2":{"translation":"Hai","src_text":"Two","source_key":"k2"},"p1":{"translation":"Xin chào {v1} <style id='2'>x</style>","source_key":"k1","src_text":"Hello {v1}"}},"version":1}"#;
        let expected = "{\"version\":1,\"items\":{\"p1\":{\"source_key\":\"k1\",\"src_text\":\"Hello {v1}\",\"translation\":\"Xin chào {v1} <style id='2'>x</style>\"},\"p2\":{\"source_key\":\"k2\",\"src_text\":\"Two\",\"translation\":\"Hai\"}}}\n";
        assert_eq!(String::from_utf8(rewritten::<OverridesFile>(overrides.as_bytes(), "fixed-overrides")).unwrap(), expected);
    }

    #[test]
    fn saved_files_follow_the_key_order_of_the_schemas() {
        let notes = Keys::parse(&rewritten::<NotesFile>(&files("corpus/notes")["current.json"], "order-notes"));
        assert_in_order(&notes, &schema_order("notes", None), "notes.json");
        let item_order = schema_order("notes", Some("Highlight"));
        notes.get("highlights").items().iter().for_each(|h| assert_in_order(h, &item_order, "a highlight"));
        let chat = Keys::parse(&rewritten::<ChatFile>(&files("corpus/chat")["current.json"], "order-chat"));
        assert_in_order(&chat, &schema_order("chat", None), "chat.json");
        let item_order = schema_order("chat", Some("ChatEntry"));
        chat.get("messages").items().iter().for_each(|m| assert_in_order(m, &item_order, "a chat message"));
        let citation_order = schema_order("chat", Some("ChatCitation"));
        let citations: Vec<&Keys> = chat.get("messages").items().iter().filter(|m| m.names().contains(&"citations")).flat_map(|m| m.get("citations").items()).collect();
        assert!(!citations.is_empty(), "corpus/chat/current.json phải có trích dẫn");
        citations.iter().for_each(|c| assert_in_order(c, &citation_order, "a citation"));
        let overrides = Keys::parse(&rewritten::<OverridesFile>(&files("corpus/overrides")["current.json"], "order-overrides"));
        assert_in_order(&overrides, &schema_order("overrides", None), "overrides.json");
        let item_order = schema_order("overrides", Some("OverrideItem"));
        match overrides.get("items") {
            Keys::Object(items) => items.iter().for_each(|(_, item)| assert_in_order(item, &item_order, "an override")),
            other => panic!("items: {other:?}"),
        }
    }

    #[test]
    fn app_file_parsers_accept_and_refuse_the_corpus_like_before() {
        let ok = |b: &[u8]| parse_json::<NotesFile>(b).is_ok();
        assert_decisions("corpus/notes", &[("current.json", true), ("empty.json", true)], ok);
        assert_decisions("corpus/notes/readable", &[("one-broken-item.json", false), ("v1.json", true)], ok);
        let refused = [
            "fractional-page.json",
            "missing-created-at.json",
            "negative-page.json",
            "offset-below-minus-one.json",
            "three-number-box.json",
            "unknown-color.json",
            "unknown-key.json",
            "unknown-side.json",
            "unknown-top-key.json",
            "version-string.json",
        ];
        assert_decisions("corpus-invalid/notes", &refused.map(|n| (n, false)), ok);
        // `offset` below -1 has the shape of an `i64`: only the hand-written rule refuses it.
        let below = &files("corpus-invalid/notes")["offset-below-minus-one.json"];
        assert!(serde_json::from_slice::<NotesFile>(below).is_ok() && parse_json::<NotesFile>(below).unwrap_err().contains("offset"));

        let ok = |b: &[u8]| parse_json::<ChatFile>(b).is_ok();
        assert_decisions("corpus/chat", &[("current.json", true), ("empty.json", true)], ok);
        assert_decisions("corpus/chat/readable", &[("one-broken-item.json", false)], ok);
        let refused = [
            "citation-with-excerpt.json",
            "citation-without-page.json",
            "missing-content.json",
            "negative-version.json",
            "unknown-key.json",
            "unknown-role.json",
            "unknown-scope.json",
        ];
        assert_decisions("corpus-invalid/chat", &refused.map(|n| (n, false)), ok);

        let ok = |b: &[u8]| parse_json::<OverridesFile>(b).is_ok();
        assert_decisions("corpus/overrides", &[("current.json", true), ("empty.json", true)], ok);
        assert_decisions("corpus/overrides/readable", &[("one-broken-item.json", false)], ok);
        let refused = ["items-array.json", "missing-src-text.json", "unknown-key.json", "version-string.json"];
        assert_decisions("corpus-invalid/overrides", &refused.map(|n| (n, false)), ok);
    }

    /// Files of `rel` copied, one at a time, into a translation directory as `name`; `decide` sees the directory.
    fn in_dir<T>(name: &str, scratch_name: &str, decide: impl Fn(&Path) -> T) -> impl Fn(&[u8]) -> T {
        let dir = scratch(scratch_name);
        let name = name.to_string();
        move |bytes| {
            fs::write(dir.join(&name), bytes).unwrap();
            decide(&dir)
        }
    }

    #[test]
    fn core_written_files_are_read_leniently_like_before() {
        // paragraphs.json: passed through after checking `version` 1 and the `paragraphs` array only.
        let map = || in_dir(PARAGRAPHS_FILE, "corpus-map", |d| load_map_file(d).map(|v| v.is_some()).unwrap_or(false));
        assert_decisions("corpus/paragraphs", &[("current.json", true), ("older-no-layout-label-book-rev.json", true)], map());
        assert_decisions("corpus/paragraphs/readable", &[("one-broken-record.json", true)], map());
        let decided = [("page-zero.json", true), ("paragraphs-object.json", false), ("unknown-kind.json", true), ("version-string.json", false)];
        assert_decisions("corpus-invalid/paragraphs", &decided, map());

        // result.json: only `status` decides whether the directory is usable; `run_ids` only feeds the review filter.
        let usable = || in_dir(RESULT_FILE, "corpus-result", |d| (check_result_ok(d).is_ok(), current_run_ids(d).map(|ids| ids.len()).ok()));
        let decided = [
            ("append.json", (true, Some(2))),
            ("cancelled.json", (false, Some(1))),
            ("error.json", (false, Some(1))),
            ("image-pages.json", (true, Some(1))),
            ("ok.json", (true, Some(1))),
            ("older-no-segments-source-lang-run-ids.json", (true, Some(0))),
            ("rebuild-nothing.json", (true, Some(2))),
            ("rebuild.json", (true, Some(2))),
            ("scan-figures.json", (true, Some(1))),
            ("step-errors.json", (true, Some(1))),
        ];
        assert_decisions("corpus/result", &decided, usable());
        assert_decisions("corpus/result/readable", &[("no-status.json", (false, Some(0)))], usable());
        let decided = [
            ("pages-number.json", (true, Some(1))),
            ("run-ids-string.json", (true, Some(0))),
            ("three-number-figure-box.json", (true, Some(1))),
            ("unknown-status.json", (false, Some(1))),
        ];
        assert_decisions("corpus-invalid/result", &decided, usable());

        // runs.jsonl: lines kept out of all lines.
        let kept = |b: &[u8]| (parse_runs(b).len(), lines(b).len());
        assert_decisions("corpus/runs", &[("current.jsonl", (3, 3)), ("older-no-source-lang.jsonl", (1, 1))], kept);
        assert_decisions("corpus/runs/readable", &[("one-broken-line.jsonl", (2, 4))], kept);
        let refused = ["missing-usage.jsonl", "negative-page-count.jsonl", "null-chars.jsonl", "unknown-kind.jsonl"];
        assert_decisions("corpus-invalid/runs", &refused.map(|n| (n, (0, 1))), kept);

        // review.jsonl: lines kept one at a time, every run counted as current.
        let kept = |b: &[u8]| {
            let ids: HashSet<String> = lines(b).iter().filter_map(|l| serde_json::from_slice::<serde_json::Value>(l).ok()?.get("run_id")?.as_str().map(String::from)).collect();
            lines(b).iter().map(|l| parse_review(l, &ids).len()).collect::<Vec<_>>()
        };
        assert_decisions("corpus/review", &[("current.jsonl", vec![0, 1, 1, 1])], kept);
        assert_decisions("corpus/review/readable", &[("older-and-broken.jsonl", vec![0, 0, 0, 1])], kept);
        assert_decisions("corpus-invalid/review", &[("missing-source-key.jsonl", vec![0]), ("unknown-status.jsonl", vec![0])], kept);

        // translations.json and glossary-user.applied.json: whole file or nothing for the frame, item by item inside.
        let memory = |b: &[u8]| parse_memory(b).map(|m| m.len());
        assert_decisions("corpus/translations", &[("current.json", Some(2)), ("older-no-source-lang.json", Some(2))], memory);
        assert_decisions("corpus/translations/readable", &[("one-broken-item.json", Some(2))], memory);
        assert_decisions("corpus-invalid/translations", &[("items-array.json", None), ("version-string.json", None)], memory);
        let applied = |b: &[u8]| parse_applied(b).map(|t| t.len());
        assert_decisions("corpus/glossary-user-applied", &[("current.json", Some(2)), ("empty.json", Some(0))], applied);
        assert_decisions("corpus/glossary-user-applied/readable", &[("one-broken-item.json", Some(2))], applied);
        assert_decisions("corpus-invalid/glossary-user-applied", &[("array.json", None), ("item-string.json", Some(0))], applied);
        // An applied item given as an array is not a term (the old key lookup never read arrays either).
        assert_eq!(parse_applied(br#"{"a": ["Self-Attention", "t"], "b": {"source": "s", "target": "t", "x": 1}}"#), Some(vec![term("s", "t")]));
    }

    /// The web UI's payloads go through the same generated types (Tauri deserializes from a JSON value): the negative corpus
    /// never reaches the disk.
    #[test]
    fn negative_corpus_payloads_are_refused_before_writing() {
        fn refused<T: SidecarJson>(rel: &str) {
            for (name, bytes) in files(rel) {
                let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                let checked = serde_json::from_value::<T>(value).map_err(|e| e.to_string()).and_then(|v| v.validate());
                assert!(checked.is_err(), "{rel}/{name}");
                let dir = scratch("negative-save");
                if let Ok(v) = serde_json::from_slice::<T>(&bytes) {
                    assert!(save_json(&dir, &v).is_err() && !dir.join(T::FILE).exists(), "{rel}/{name}");
                }
            }
        }
        refused::<NotesFile>("corpus-invalid/notes");
        refused::<NotesFile>("corpus/notes/readable");
        refused::<ChatFile>("corpus-invalid/chat");
        refused::<ChatFile>("corpus/chat/readable");
        refused::<OverridesFile>("corpus-invalid/overrides");
        refused::<OverridesFile>("corpus/overrides/readable");
    }

    #[test]
    fn load_replies_carry_the_file_bytes() {
        for (name, bytes) in files("corpus/notes") {
            let reply = serde_json::to_string(&InFileOrder(parse_json::<NotesFile>(&bytes).unwrap())).unwrap() + "\n";
            assert_eq!(reply.as_bytes(), &bytes[..], "notes/{name}");
        }
        for (name, bytes) in files("corpus/chat") {
            let reply = serde_json::to_string(&InFileOrder(parse_json::<ChatFile>(&bytes).unwrap())).unwrap() + "\n";
            assert_eq!(reply.as_bytes(), &bytes[..], "chat/{name}");
        }
        for (name, bytes) in files("corpus/overrides") {
            let reply = serde_json::to_string(&InFileOrder(parse_json::<OverridesFile>(&bytes).unwrap())).unwrap() + "\n";
            assert_eq!(reply.as_bytes(), &bytes[..], "overrides/{name}");
        }
    }

    /// Every line of the corpus, as hand-written and as generated type: accepted by both or by neither.
    fn same_lines_accepted<Mine: DeserializeOwned, Theirs: DeserializeOwned>(dirs: &[&str]) {
        let mut compared = 0;
        for rel in dirs {
            for (name, bytes) in files(rel) {
                for line in lines(&bytes) {
                    let (mine, theirs) = (serde_json::from_slice::<Mine>(line).is_ok(), serde_json::from_slice::<Theirs>(line).is_ok());
                    assert_eq!(mine, theirs, "{rel}/{name}: {}", String::from_utf8_lossy(line));
                    compared += 1;
                }
            }
        }
        assert!(compared >= 8, "{compared} lines");
    }

    /// `RunRecord` and `ReviewEntry` stay hand-written (see their docs); they must read what the schema's types read, and
    /// differ only where the doc says.
    #[test]
    fn hand_written_log_lines_read_the_corpus_like_the_generated_types() {
        use crate::contracts::{review, runs};
        same_lines_accepted::<RunRecord, runs::RunRecord>(&["corpus/runs", "corpus/runs/readable", "corpus-invalid/runs"]);
        same_lines_accepted::<ReviewEntry, review::ReviewEntry>(&["corpus/review", "corpus/review/readable", "corpus-invalid/review"]);

        let line = String::from_utf8(lines(&files("corpus/runs")["current.jsonl"])[1].to_vec()).unwrap();
        // Unknown source language: kept and forwarded as written, where the generated enum refuses the line.
        let other = line.replace(r#""source_lang": "ja""#, r#""source_lang": "fr""#);
        assert_ne!(other, line);
        assert_eq!(parse_runs(other.as_bytes())[0].source_lang.as_deref(), Some("fr"));
        assert!(serde_json::from_str::<runs::RunRecord>(&other).is_err());
        // The web UI gets null for an unknown model or cost, not a missing key.
        let ipc = serde_json::to_value(&parse_runs(line.as_bytes())[0]).unwrap();
        assert!(ipc["review_model"].is_null() && ipc.as_object().unwrap().contains_key("review_model"));
        assert!(ipc["usage"]["draft"].as_object().unwrap().contains_key("cost_usd") && ipc.as_object().unwrap().contains_key("cost_usd"));
        // Who paid reaches the web UI: without it a run paid by a plan shows as "unknown price".
        assert_eq!((&ipc["billing"], &ipc["usage"]["draft"]["billing"]), (&"plan".into(), &"plan".into()));
        let generated = serde_json::to_value(serde_json::from_str::<runs::RunRecord>(&line).unwrap()).unwrap();
        assert!(!generated.as_object().unwrap().contains_key("review_model"), "why RunRecord is not the generated type");

        // `src_chars` is ignored by the review reader, whatever its value; the generated type checks it.
        let line = r#"{"ts": 1.0, "status": "changed", "source_key": "k", "final": "x", "src_chars": "many", "run_id": "r"}"#;
        assert_eq!(parse_review(line.as_bytes(), &HashSet::from(["r".to_string()])).len(), 1);
        assert!(serde_json::from_str::<review::ReviewEntry>(line).is_err());
    }
}
