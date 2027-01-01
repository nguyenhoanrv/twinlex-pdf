//! What a run writes follows packages/contracts/schema, which the app is made for.

use std::path::Path;

use serde_json::Value;
use twinlex_engine::out_dir::read_object;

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
