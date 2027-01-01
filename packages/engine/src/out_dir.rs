//! What the engine reads from the folder of a translation. Files that are missing or damaged count as empty: the folder may hold a
//! translation that has only begun, or one of an older version.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

use crate::paragraphs;
use crate::source_lang::{ENGLISH, JAPANESE};

pub const RESULT_FILE: &str = "result.json";

/// The JSON object in a file.
pub fn read_object(path: &Path) -> Option<Map<String, Value>> {
    match serde_json::from_slice(&fs::read(path).ok()?) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    }
}

pub fn read_result(out_dir: &Path) -> Map<String, Value> {
    read_object(&out_dir.join(RESULT_FILE)).unwrap_or_default()
}

/// The paragraph map, when it has version 1 and a list of paragraphs. Whoever uses a field of a paragraph checks that field.
pub fn read_map(out_dir: &Path) -> Option<Map<String, Value>> {
    read_object(&out_dir.join(paragraphs::FILE_NAME)).filter(|map| map.get("version").and_then(Value::as_f64) == Some(1.0) && map.get("paragraphs").is_some_and(Value::is_array))
}

/// The language the document in `out_dir` was translated from; not named there means English.
pub fn source_lang(out_dir: &Path) -> &'static str {
    if read_result(out_dir).get("source_lang").and_then(Value::as_str) == Some(JAPANESE) { JAPANESE } else { ENGLISH }
}
