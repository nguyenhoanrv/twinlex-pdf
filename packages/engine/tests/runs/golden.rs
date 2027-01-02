//! Everything a run writes, says and asks, compared with what it wrote when the files in `golden/` were recorded.
//!
//! A difference is shown line by line. When it is intended, look at all of it, then record: `INSTA_UPDATE=always cargo test golden`.
//! Times and ids are masked and paths are made short, so the files are the same on every machine and system. What was read from pictures is not
//! quite: `read_documents.rs` says what may differ there.

use std::path::{MAIN_SEPARATOR, Path};

use insta::{Comparator, DefaultComparator};
use serde_json::{Map, Value, json};
use twinlex_engine::json::{indented, line};

use crate::command::{Ended, MODEL, Translate};
use crate::contracts::assert_follow_contract;
use crate::documents::{FIXTURES, Results, names_in, pages_of};
use crate::pictures::READER;
use crate::read_documents::ReadDocument;
use crate::stub::{Provider, Stub};

/// Found in the text by the stand-in, so that the table of terms, its use in prompts and a rebuild because of it have real data.
const TERMS: &[&str] = &["router", "routing", "translation model", "Optimization", "Derivatives", "経路選択器", "翻訳モデル"];
/// Hold a time or a random id, as does every key that ends in `_s`. The key, its place and its type stay.
const MASKED: [&str; 7] = ["elapsed_s", "started_at", "finished_at", "run_id", "run_ids", "ts", "run_started_at"];
/// How the gateway asks for an answer, not what it asks.
const TRANSPORT: [&str; 2] = ["stream", "stream_options"];
/// The log has a time on every line.
const LOG: &str = "run.log";

/// Replaced in this order. A folder with a separator behind it ends in `/`, as the recorded runs have it.
struct Paths([(String, &'static str); 6]);

impl Paths {
    fn of(work: &Path, out: &Path) -> Self {
        let text = |path: &Path| dunce::canonicalize(path).unwrap().to_str().unwrap().to_owned();
        let (out, fixtures, work) = (text(out), text(Path::new(FIXTURES)), text(work));
        let inside = |folder: &str| format!("{folder}{MAIN_SEPARATOR}");
        Self([
            (inside(&out), ""),
            (out, "."),
            (inside(&fixtures), "<fixtures>/"),
            (fixtures, "<fixtures>"),
            (inside(&work), "<work>/"),
            (work, "<work>"),
        ])
    }

    fn shorten(&self, text: &str) -> String {
        self.0.iter().fold(text.replace("\r\n", "\n"), |text, (path, name)| text.replace(path, name))
    }

    fn normal(&self, value: Value) -> Value {
        match value {
            Value::Object(entries) => {
                let normal = |(key, value): (String, Value)| {
                    let is_masked = MASKED.contains(&key.as_str()) || key.ends_with("_s");
                    (key, if is_masked { masked(&value) } else { self.normal(value) })
                };
                Value::Object(entries.into_iter().map(normal).collect())
            }
            Value::Array(values) => values.into_iter().map(|value| self.normal(value)).collect(),
            Value::String(text) => self.shorten(&text).into(),
            other => other,
        }
    }
}

fn masked(value: &Value) -> Value {
    match value {
        Value::Array(values) => values.iter().map(masked).collect(),
        Value::Null => Value::Null,
        Value::String(_) => "<str>".into(),
        Value::Number(number) if number.is_f64() => "<float>".into(),
        Value::Number(_) => "<int>".into(),
        other => panic!("{other} is no time and no id"),
    }
}

/// The boxes of paragraphs, with the last digits that depend on the processor left out.
fn rounded(value: Value) -> Value {
    const PARTS: f64 = 1e4;
    match value {
        Value::Number(number) if number.is_f64() => json!((number.as_f64().unwrap() * PARTS).round() / PARTS),
        Value::Array(values) => values.into_iter().map(rounded).collect(),
        Value::Object(entries) => Value::Object(entries.into_iter().map(|(key, value)| (key, rounded(value))).collect()),
        other => other,
    }
}

/// Requests run at the same time, and what they bring is written as they end: only the order of these is free.
fn sorted(mut values: Vec<Value>) -> Value {
    values.sort_by_cached_key(|value| {
        let mut value = value.clone();
        value.sort_all_objects();
        line(&value)
    });
    values.into()
}

fn file(path: &Path, paths: &Paths) -> String {
    let name = path.file_name().unwrap().to_str().unwrap();
    if Path::new(name).extension().is_some_and(|end| end == "pdf") {
        let lines = |text: &str| text.lines().map(|line| line.trim_end().to_owned() + "\n").collect::<String>();
        return pages_of(path).iter().enumerate().map(|(page, text)| format!("-- page {}\n{}", page + 1, lines(text))).collect();
    }
    let text = std::fs::read_to_string(path).unwrap();
    let Some(kind) = name.rsplit_once(".json").map(|(_, rest)| rest) else { return paths.shorten(&text) };
    if kind == "l" {
        let rows = text.lines().map(|line| paths.normal(serde_json::from_str(line).unwrap())).collect();
        return indented(&if name == "review.jsonl" { sorted(rows) } else { rows.into() }, 1);
    }
    let mut content = paths.normal(serde_json::from_str(&text).unwrap());
    match name {
        "paragraphs.json" => content = rounded(content),
        // pages and paragraphs that are translated at the same time come in the order they end
        "translations.json" => content["items"].as_object_mut().unwrap().sort_keys(),
        "imagepage-cache.json" => content["entries"].as_object_mut().unwrap().sort_keys(),
        _ => {}
    }
    indented(&content, 1)
}

/// The stages in their order, then how the run ended.
fn events(ended: &Ended, paths: &Paths) -> Value {
    let stages = ended.events.iter().filter(|event| event["type"] == "stage").cloned().map(|mut event| {
        event.as_object_mut().unwrap().shift_remove("cost_usd");
        event
    });
    stages.chain([ended.last().clone()]).map(|event| paths.normal(event)).collect()
}

fn request(body: &Value) -> Value {
    let kept = body.as_object().unwrap().iter().filter(|(key, _)| !TRANSPORT.contains(&key.as_str()));
    let mut kept: Map<String, Value> = kept.map(|(key, value)| (key.clone(), value.clone())).collect();
    if let Some(temperature) = kept.get_mut("temperature") {
        *temperature = temperature.as_f64().unwrap().into(); // JavaScript writes no 0.0
    }
    kept.into()
}

/// One run after another, in the same folder.
pub struct Golden {
    fixture: &'static str,
    work: tempfile::TempDir,
    provider: Provider,
    /// Given to every run.
    always: &'static [&'static str],
    /// Its text comes from pictures.
    is_read: bool,
    seen: usize,
}

impl Golden {
    pub fn new(fixture: &'static str) -> Self {
        let provider = Stub { terms: TERMS, ..Stub::default() }.start();
        Self { fixture, work: tempfile::tempdir().unwrap(), provider, always: &[], is_read: false, seen: 0 }
    }

    fn results(&self) -> Results {
        Results::of(&self.work.path().join(format!("{}-vi", self.fixture)), &self.pdf())
    }

    fn pdf(&self) -> std::path::PathBuf {
        Path::new(FIXTURES).join(format!("{}.pdf", self.fixture))
    }

    fn check(&mut self, case: &str, args: &[&str]) {
        let out = self.results().out;
        let run = Translate::at(&self.pdf(), &out, &self.provider.url(), MODEL).args(&["--review-model", MODEL, "--glossary-model", MODEL]);
        // Which batches share a request depends on time, so they are not merged.
        let ended = run.args(args).args(self.always).variables(&[("TWINLEX_MERGE_BATCHES", "1")]).variables(&READER).reviewed().succeed();
        assert_follow_contract(&self.results(), &ended);
        let paths = Paths::of(self.work.path(), &out);
        let bodies = self.provider.bodies();
        let requests = bodies[self.seen..].iter().map(|body| paths.normal(request(body))).collect();
        self.seen = bodies.len();

        let mut parts = vec![("events".to_owned(), indented(&events(&ended, &paths), 1)), ("requests".to_owned(), indented(&sorted(requests), 1))];
        for name in names_in(&out).into_iter().filter(|name| name != LOG) {
            let content = file(&out.join(&name), &paths);
            parts.push((name, content));
        }
        let text: String = parts.iter().map(|(name, content)| format!("==== {name}\n{}\n\n", content.trim_end())).collect();
        let home = std::env::home_dir().unwrap();
        assert!(!text.contains(home.to_str().unwrap()), "a path of this machine");
        let comparator: Box<dyn Comparator> = if self.is_read { Box::new(ReadDocument) } else { Box::new(DefaultComparator) };
        insta::with_settings!({ snapshot_path => "golden", prepend_module_to_snapshot => false, omit_expression => true, comparator => comparator }, {
            insta::assert_snapshot!(format!("{}-{case}", self.fixture), text);
        });
    }

    /// Changes one paragraph and one term, as a user does.
    fn edit(&self, term: (&str, &str)) {
        let results = self.results();
        let records = results.records();
        let is_plain = |record: &&Value| {
            record["dst_raw"].as_str().unwrap_or_default().starts_with("[VI]") && !record["src_raw"].as_str().unwrap().contains("{v")
        };
        let record = records.iter().find(is_plain).unwrap();
        results.edit(&[(record, &record["dst_raw"].as_str().unwrap().replacen("[VI]", "[SUATAY]", 1))]);
        results.edit_terms(&[term]);
    }

    pub fn translate_and_rebuild(mut self, term: (&str, &str)) {
        self.check("translate", &["--ignore-cache"]);
        self.edit(term);
        self.check("rebuild", &["--rebuild"]);
        self.check("rebuild-again", &["--rebuild"]);
    }
}

#[test]
fn golden_text() {
    Golden::new("text").translate_and_rebuild(("router", "bộ định tuyến"));
}

#[test]
fn golden_append() {
    let mut golden = Golden::new("text");
    golden.check("first-page", &["--pages", "1", "--ignore-cache"]);
    golden.check("append", &["--append", "--pages", "2"]);
}

#[test]
fn golden_contents_pages() {
    Golden::new("toc").translate_and_rebuild(("Derivatives", "Đạo hàm"));
}

#[test]
fn golden_slides() {
    Golden { is_read: true, ..Golden::new("slides") }.translate_and_rebuild(("model", "mô hình"));
}

#[test]
fn golden_scan() {
    // one page with few lines looks like a slide
    Golden { always: &["--ocr", "force"], is_read: true, ..Golden::new("scan") }.translate_and_rebuild(("router", "bộ định tuyến"));
}
