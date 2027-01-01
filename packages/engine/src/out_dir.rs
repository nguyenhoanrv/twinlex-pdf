//! What the engine reads from the folder of a translation. Files that are missing or damaged count as empty: the folder may hold a
//! translation that has only begun, or one of an older version.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

pub const RESULT_FILE: &str = "result.json";
pub const MAP_FILE: &str = "paragraphs.json";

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
    read_object(&out_dir.join(MAP_FILE)).filter(|map| map.get("version").and_then(Value::as_f64) == Some(1.0) && map.get("paragraphs").is_some_and(Value::is_array))
}

/// The language a document is translated from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceLang {
    #[default]
    English,
    Japanese,
}

impl SourceLang {
    /// Of the translation in `out_dir`; not named there means English.
    pub fn of(out_dir: &Path) -> Self {
        if read_result(out_dir).get("source_lang").and_then(Value::as_str) == Some("ja") { Self::Japanese } else { Self::English }
    }

    /// For a Vietnamese text.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "tiếng Anh",
            Self::Japanese => "tiếng Nhật",
        }
    }

    pub fn english_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Japanese => "Japanese",
        }
    }
}
