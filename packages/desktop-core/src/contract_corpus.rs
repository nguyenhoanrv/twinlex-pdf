//! Test-only access to `packages/contracts`: the synthetic corpus every reader is checked against, and the `properties`
//! order of the schemas (the key order the writers emit).

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::PathBuf;

/// `packages/contracts/<rel>`.
pub fn contracts_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../contracts").join(rel)
}

/// Regular files directly in `packages/contracts/<rel>`, by name. Panics when the directory is missing: a test that reads
/// no file proves nothing.
pub fn files(rel: &str) -> BTreeMap<String, Vec<u8>> {
    let dir = contracts_path(rel);
    let entries = fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let found: BTreeMap<String, Vec<u8>> = entries
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().unwrap().is_file())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap()))
        .collect();
    assert!(!found.is_empty(), "no file in {}", dir.display());
    found
}

/// Non-empty lines of a `.jsonl` file.
pub fn lines(bytes: &[u8]) -> Vec<&[u8]> {
    bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()).collect()
}

/// Runs `decide` on every file of `rel` and compares with `expected`, which must name exactly those files (a file added
/// to the corpus needs an expectation here).
pub fn assert_decisions<T: PartialEq + fmt::Debug>(rel: &str, expected: &[(&str, T)], decide: impl Fn(&[u8]) -> T) {
    let found = files(rel);
    let names: Vec<&str> = found.keys().map(String::as_str).collect();
    let mut wanted: Vec<&str> = expected.iter().map(|(n, _)| *n).collect();
    wanted.sort_unstable();
    assert_eq!(names, wanted, "files of {rel}");
    for (name, want) in expected {
        assert_eq!(&decide(&found[*name]), want, "{rel}/{name}");
    }
}

/// A JSON value reduced to the key order of its objects (serde_json's `Value` sorts keys).
#[derive(Debug, PartialEq)]
pub enum Keys {
    Object(Vec<(String, Keys)>),
    Array(Vec<Keys>),
    Other,
}

impl Keys {
    pub fn parse(bytes: &[u8]) -> Keys {
        serde_json::from_slice(bytes).unwrap()
    }

    pub fn names(&self) -> Vec<&str> {
        match self {
            Keys::Object(fields) => fields.iter().map(|(k, _)| k.as_str()).collect(),
            _ => panic!("not an object: {self:?}"),
        }
    }

    pub fn get(&self, key: &str) -> &Keys {
        match self {
            Keys::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v).unwrap_or_else(|| panic!("no key {key}")),
            _ => panic!("not an object: {self:?}"),
        }
    }

    pub fn items(&self) -> &[Keys] {
        match self {
            Keys::Array(items) => items,
            _ => panic!("not an array: {self:?}"),
        }
    }
}

impl<'de> Deserialize<'de> for Keys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct KeysVisitor;
        impl<'de> Visitor<'de> for KeysVisitor {
            type Value = Keys;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Keys, A::Error> {
                let mut fields = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    fields.push((key, map.next_value::<Keys>()?));
                }
                Ok(Keys::Object(fields))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Keys, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element::<Keys>()? {
                    items.push(item);
                }
                Ok(Keys::Array(items))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Keys, E> {
                Ok(Keys::Other)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Keys, E> {
                Ok(Keys::Other)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Keys, E> {
                Ok(Keys::Other)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Keys, E> {
                Ok(Keys::Other)
            }
            fn visit_str<E>(self, _: &str) -> Result<Keys, E> {
                Ok(Keys::Other)
            }
            fn visit_unit<E>(self) -> Result<Keys, E> {
                Ok(Keys::Other)
            }
        }
        deserializer.deserialize_any(KeysVisitor)
    }
}

/// `properties` order of a schema: the root object when `definition` is None, else `definitions.<definition>`.
pub fn schema_order(schema: &str, definition: Option<&str>) -> Vec<String> {
    let keys = Keys::parse(&fs::read(contracts_path(&format!("schema/{schema}.schema.json"))).unwrap());
    let node = match definition {
        None => &keys,
        Some(d) => keys.get("definitions").get(d),
    };
    node.get("properties").names().into_iter().map(String::from).collect()
}

/// Asserts that the keys of `object` come in the order of `order` (keys absent from the object are skipped).
pub fn assert_in_order(object: &Keys, order: &[String], what: &str) {
    let names = object.names();
    let expected: Vec<&str> = order.iter().map(String::as_str).filter(|k| names.contains(k)).collect();
    assert_eq!(names, expected, "key order of {what}");
}
