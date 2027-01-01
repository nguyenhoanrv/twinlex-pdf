//! What the user changed, applied on every run: translations of paragraphs (`overrides.json`) and terms (`glossary-user.csv`).
//!
//! Only the app writes these two files. They lie next to the translation, so neither the glossary step nor a translation from scratch
//! replaces them.
//!
//!   overrides.json     {"version": 1, "items": {paragraph id: {"source_key", "src_text", "translation"}}}
//!   glossary-user.csv  source,target,tgt_lng; each row is a term the user edited or added
//!   glossary-user.applied.json  the user's table at the last finished run, to know which terms changed since

use std::collections::HashMap;
use std::io;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::files::write_atomic;
use crate::glossary::table::{Terms, read_terms, write_rows};
use crate::json::{indented, text};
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
