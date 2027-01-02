//! What the user changed, applied on every run: translations of paragraphs (`overrides.json`) and terms (`glossary-user.csv`).
//!
//! Only the app writes these two files. They lie next to the translation, so neither the glossary step nor a translation from scratch
//! replaces them.
//!
//!   overrides.json     {"version": 1, "items": {paragraph id: {"source_key", "src_text", "translation"}}}
//!   glossary-user.csv  source,target,tgt_lng; each row is a term the user edited or added
//!   glossary-user.applied.json  the user's table at the last finished run, to know which terms changed since

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::path::Path;

use serde_json::{Map, Value, json};
use twinlex_contracts::term_match::contains;

use crate::files::write_atomic;
use crate::glossary::table::{Terms, read_terms, write_rows};
use crate::json::{indented, text};
use crate::memory::Memory;
use crate::review::guards::override_problem;
use crate::text::strip;

pub const OVERRIDES_FILE: &str = "overrides.json";
pub const USER_GLOSSARY_FILE: &str = "glossary-user.csv";
pub const APPLIED_FILE: &str = "glossary-user.applied.json";

/// Translations by source key.
pub type Overrides = HashMap<String, String>;

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn override_items(out_dir: &Path) -> Map<String, Value> {
    match read_json(&out_dir.join(OVERRIDES_FILE)).as_mut().and_then(|data| data.get_mut("items")).map(Value::take) {
        Some(Value::Object(items)) => items,
        _ => Map::new(),
    }
}

/// The user's translations, and those that cannot be used as `{"id", "reason"}`. `source` gives the source text of a key; without one the
/// edit is taken as it is (the app checked it before saving).
pub fn load_overrides(out_dir: &Path, source: impl Fn(&str) -> Option<String>) -> (Overrides, Vec<Value>) {
    let (mut accepted, mut rejected) = (Overrides::new(), Vec::new());
    for (id, item) in override_items(out_dir) {
        let field = |name| item.get(name).and_then(Value::as_str);
        let (Some(key), Some(translation)) = (field("source_key"), field("translation").map(strip)) else {
            rejected.push(json!({"id": id, "reason": "mục sai dạng"}));
            continue;
        };
        match override_problem(source(key).as_deref(), translation) {
            Some(reason) => rejected.push(json!({"id": id, "reason": reason})),
            None => drop(accepted.insert(key.to_owned(), translation.to_owned())),
        }
    }
    (accepted, rejected)
}

/// The paragraph id the user knows an edit by, for each source key.
pub fn ids_by_key(out_dir: &Path) -> HashMap<String, String> {
    let items = override_items(out_dir).into_iter();
    items.filter_map(|(id, item)| Some((item.get("source_key")?.as_str()?.to_owned(), id))).collect()
}

/// The edits of paragraphs on `pages` (from 0) that are not among `records`, as `{"id", "reason"}`. The id says where the paragraph was.
pub fn unplaced(out_dir: &Path, records: &[Value], pages: &BTreeSet<usize>) -> Vec<Value> {
    let known: HashSet<&str> = records.iter().filter_map(|record| record["source_key"].as_str()).collect();
    let find = |(id, item): (String, Value)| {
        let page = id.strip_prefix('p')?.split('-').next()?.parse::<usize>().ok()?;
        let is_lost = page > 0 && pages.contains(&(page - 1)) && !known.contains(item.get("source_key")?.as_str()?);
        is_lost.then(|| json!({"id": id, "reason": format!("trang {page}: không tìm lại được chắc chắn đoạn đã sửa, câu sửa vẫn được giữ trong {OVERRIDES_FILE}")}))
    };
    override_items(out_dir).into_iter().filter_map(find).collect()
}

/// The user's terms; none when the file is missing or broken.
pub fn load_user_glossary(out_dir: &Path) -> Terms {
    read_terms(&out_dir.join(USER_GLOSSARY_FILE)).unwrap_or_default()
}

/// Writes the table in use: the document's, with the user's rows in place of the same terms and after them.
pub fn merge_glossary(base: &Path, user: &Terms, out: &Path) -> io::Result<()> {
    let mut rows = match read_terms(base) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        rows => rows.unwrap_or_default(),
    };
    rows.extend(user.clone());
    write_rows(out, rows.values())
}

/// The source terms that are new, have another translation, or are gone since the last finished run.
pub fn changed_terms(current: &Terms, applied: &Terms) -> Vec<String> {
    let changed = current.iter().filter(|(key, (_, target))| applied.get(*key).is_none_or(|(_, before)| before != target));
    let removed = applied.iter().filter(|(key, _)| !current.contains_key(*key));
    changed.chain(removed).map(|(_, (source, _))| source.clone()).collect()
}

/// The source keys of the paragraphs whose translation in the PDF is not what it should be, by the same rule as the app's list of changes
/// waiting for a rebuild (`changes` of apps/desktop/src/edits/pending.rs):
///
/// - a paragraph with an edit that the map does not have yet;
/// - one without an edit any more, where no place has the translation of the memory. Places with the same source can differ: BabelDOC asked
///   for both at once. So one that has it is enough;
/// - one without an edit that the memory does not know: it had an edit when it was last translated, and a model has to be asked now. One that
///   stands there in the source language is none of these: no model would translate it;
/// - one with a term that changed since the last finished run.
///
/// An edit the guards refuse does not count: a rebuild could not apply it either.
pub fn pending_keys(out_dir: &Path, records: &[Value], memory: &Memory) -> HashSet<String> {
    let mut by_key: HashMap<&str, Vec<&Value>> = HashMap::new();
    for record in records {
        by_key.entry(record["source_key"].as_str().unwrap_or_default()).or_default().push(record);
    }
    let is_drawn = |record: &&Value, translation: &str| strip(record["dst_raw"].as_str().unwrap_or_default()) == strip(translation);
    let (edits, _) = load_overrides(out_dir, |key| memory.source(key));
    let edited = ids_by_key(out_dir);
    let terms = changed_terms(&load_user_glossary(out_dir), &load_applied(out_dir));
    let is_pending = |key: &str, records: &[&Value]| {
        edits.get(key).is_some_and(|edit| !records.iter().all(|record| is_drawn(record, edit)))
            || !edited.contains_key(key)
                && memory.get(key).map_or_else(
                    || !records.iter().any(|record| is_in_source(record)),
                    |machine| !records.iter().any(|record| is_drawn(record, &machine)),
                )
            || !terms.is_empty() && contains(records[0]["src_raw"].as_str().unwrap_or_default(), &terms)
    };
    by_key.iter().filter(|(key, records)| is_pending(key, records)).map(|(key, _)| (*key).to_owned()).collect()
}

/// Whether a paragraph of the map stands there in the source language: no model translated it.
pub fn is_in_source(record: &Value) -> bool {
    let text = |name: &str| strip(record[name].as_str().unwrap_or_default()).to_owned();
    text("dst_raw") == text("src_raw")
}

/// The paragraphs of the map that neither the memory nor an edit of the user can give again.
pub fn lost_keys(out_dir: &Path, records: &[Value], memory: &Memory) -> HashSet<String> {
    let (edits, _) = load_overrides(out_dir, |_| None);
    let keys = records.iter().filter(|record| !is_in_source(record)).filter_map(|record| record["source_key"].as_str());
    keys.filter(|key| !edits.contains_key(*key) && memory.source(key).is_none()).map(str::to_owned).collect()
}

/// The pages (from 0) to lay out again: those of every paragraph in [`pending_keys`]. An edit belongs to a text, so the other places with
/// the same text, such as running heads, are included.
pub fn affected_pages(out_dir: &Path, records: &[Value], memory: &Memory) -> BTreeSet<usize> {
    let keys = pending_keys(out_dir, records, memory);
    let is_pending = |record: &&Value| record["source_key"].as_str().is_some_and(|key| keys.contains(key));
    records.iter().filter(is_pending).filter_map(|record| (record["page"].as_u64()? as usize).checked_sub(1)).collect()
}

/// The user's table at the last finished run.
pub fn load_applied(out_dir: &Path) -> Terms {
    let Some(Value::Object(rows)) = read_json(&out_dir.join(APPLIED_FILE)) else { return Terms::new() };
    rows.into_iter().filter_map(|(key, row)| Some((key, (text(row.get("source")?), text(row.get("target")?))))).collect()
}

pub fn save_applied(out_dir: &Path, current: &Terms) -> io::Result<()> {
    let rows: Map<String, Value> =
        current.iter().map(|(key, (source, target))| (key.clone(), json!({"source": source, "target": target}))).collect();
    write_atomic(&out_dir.join(APPLIED_FILE), &indented(&rows.into(), 1))
}
