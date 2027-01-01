//! What a run writes follows packages/contracts/schema, which the app is made for.

use std::path::Path;

use serde_json::{Value, json};
use twinlex_engine::edits::{load_applied, load_overrides};
use twinlex_engine::memory::Memory;
use twinlex_engine::out_dir::{read_map, read_object};

use crate::command::Ended;
use crate::documents::Results;
use crate::server::contracts;

const FILES: [(&str, &str); 5] = [
    ("result.json", "result"),
    ("paragraphs.json", "paragraphs"),
    ("translations.json", "translations"),
    ("overrides.json", "overrides"),
    ("glossary-user.applied.json", "glossary-user-applied"),
];

fn schema(name: &str) -> Value {
    serde_json::from_slice(&std::fs::read(contracts(&format!("schema/{name}.schema.json"))).unwrap()).unwrap()
}

fn assert_valid(name: &str, values: &[Value]) {
    let result = schema("result"); // the last event holds it
    let known = jsonschema::Registry::new().add(result["$id"].as_str().unwrap(), &result).unwrap().prepare().unwrap();
    let validator = jsonschema::options().with_registry(&known).build(&schema(name)).unwrap();
    for value in values {
        let errors: Vec<String> = validator.iter_errors(value).map(|error| format!("{}: {error}", error.instance_path())).collect();
        assert!(errors.is_empty(), "{name}: {errors:#?}");
    }
}

/// The edits of the user need not be there; every other file must be.
pub fn assert_follow_contract(results: &Results, ended: &Ended) {
    for (name, schema) in FILES {
        let path: &Path = &results.path(name);
        match read_object(path) {
            Some(content) => assert_valid(schema, &[content.into()]),
            None => assert!(name == "overrides.json" && !path.exists(), "{name}"),
        }
    }
    for (name, schema) in [("runs.jsonl", "runs"), ("review.jsonl", "review")] {
        let lines = results.lines(name);
        assert!(!lines.is_empty(), "{name}");
        assert_valid(schema, &lines);
    }
    assert_valid("progress-event", &ended.events);
}

/// Files of other versions of the app and files somebody has changed are read as far as they make sense; the app reads the same ones
/// (`packages/desktop-core/src/sidecar_files.rs`). Broken notes and questions are tested beside the code that reads them.
#[test]
fn damaged_files_are_read_as_far_as_they_make_sense() {
    const FIRST: (&str, &str) = ("3f9a1c0d2b4e6f70", "Định tuyến thưa {v1} giảm chi phí.");
    const SECOND: (&str, &str) = ("77ab02e1c3d5f709", "Kết quả");
    let folder = tempfile::tempdir().unwrap();
    let put = |file: &str, name: &str| std::fs::copy(contracts(file), folder.path().join(name)).unwrap();

    for (file, accepted, refused) in [
        ("corpus/overrides/readable/one-broken-item.json", vec![SECOND], json!([{"id": "p1-02-3f9a1c", "reason": "mục sai dạng"}])),
        ("corpus-invalid/overrides/items-array.json", vec![], json!([])),
        ("corpus-invalid/overrides/missing-src-text.json", vec![FIRST, SECOND], json!([])),
        ("corpus-invalid/overrides/unknown-key.json", vec![FIRST, SECOND], json!([])),
        ("corpus-invalid/overrides/version-string.json", vec![FIRST, SECOND], json!([])),
    ] {
        put(file, "overrides.json");
        let (found, rejected) = load_overrides(folder.path(), |_| None);
        let wanted = accepted.iter().map(|(key, text)| ((*key).to_owned(), (*text).to_owned())).collect();
        assert_eq!((found, Value::from(rejected)), (wanted, refused), "{file}");
    }

    for (file, count) in [("corpus/glossary-user-applied/readable/one-broken-item.json", 2), ("corpus-invalid/glossary-user-applied/array.json", 0)] {
        put(file, "glossary-user.applied.json");
        assert_eq!(load_applied(folder.path()).len(), count, "{file}");
    }

    for (file, count) in [
        ("corpus/translations/current.json", Some(2)),
        ("corpus/translations/older-no-source-lang.json", Some(2)),
        ("corpus-invalid/translations/items-array.json", None),
        ("corpus-invalid/translations/version-string.json", None),
    ] {
        put(file, "translations.json");
        let mut memory = Memory::new(Some(folder.path().join("translations.json")), "en");
        assert_eq!(memory.load(None).then(|| memory.len()), count, "{file}");
    }

    for (file, is_read) in [
        ("corpus/paragraphs/current.json", true),
        ("corpus/paragraphs/readable/one-broken-record.json", true),
        ("corpus-invalid/paragraphs/page-zero.json", true),
        ("corpus-invalid/paragraphs/unknown-kind.json", true),
        ("corpus-invalid/paragraphs/paragraphs-object.json", false),
        ("corpus-invalid/paragraphs/version-string.json", false),
    ] {
        put(file, "paragraphs.json");
        assert_eq!(read_map(folder.path()).is_some(), is_read, "{file}");
    }
}
