//! Compares the recorded run of a document that was read from pictures. What the models find in a picture differs a little between processors:
//! a paragraph is found a hair's breadth away, and a line of the page then has room for one word more or less. All the rest is exact.

use insta::{Comparator, Snapshot, internals::SnapshotContents};
use serde_json::Value;

/// How far apart two edges of a box may be, as a part of the page: about 4 points, a third of a line.
const DISTANCE: f64 = 0.005;
/// The places of a paragraph in `paragraphs.json`.
const BOXES: [&str; 2] = ["src_box", "dst_boxes"];

#[derive(Clone)]
pub struct ReadDocument;

impl Comparator for ReadDocument {
    fn matches(&self, recorded: &Snapshot, new: &Snapshot) -> bool {
        let (SnapshotContents::Text(recorded), SnapshotContents::Text(new)) = (recorded.contents(), new.contents()) else { return false };
        let difference = difference(&recorded.to_string(), &new.to_string());
        if let Some(difference) = &difference {
            eprintln!("{difference} (the lines below also show what may differ)");
        }
        difference.is_none()
    }

    fn dyn_clone(&self) -> Box<dyn Comparator> {
        Box::new(self.clone())
    }
}

/// The files of a run with their names, as `golden.rs` writes them one after another.
fn parts(run: &str) -> Vec<(&str, &str)> {
    run.trim_start_matches("==== ").split("\n==== ").map(|part| part.split_once('\n').unwrap_or((part, ""))).collect()
}

/// The first thing that is not as it was.
fn difference(recorded: &str, new: &str) -> Option<String> {
    let (recorded, new) = (parts(recorded), parts(new));
    let names = |parts: &[(&str, &str)]| parts.iter().map(|(name, _)| (*name).to_owned()).collect::<Vec<_>>();
    if names(&recorded) != names(&new) {
        return Some(format!("other files: {:?}, not {:?}", names(&new), names(&recorded)));
    }
    recorded.iter().zip(new).find_map(|((name, old), (_, new))| match *name {
        "paragraphs.json" => {
            let value = |text| serde_json::from_str::<Value>(text).unwrap();
            difference_of(&value(old), &value(new), false).map(|place| format!("{name}{place}"))
        }
        // the words in their order, wherever a line ends
        pdf if pdf.ends_with(".pdf") => (!old.split_whitespace().eq(new.split_whitespace())).then(|| format!("the text of {name}")),
        _ => (old.trim_end() != new.trim_end()).then(|| (*name).to_owned()),
    })
}

/// Where two values differ, and how.
fn difference_of(old: &Value, new: &Value, is_place: bool) -> Option<String> {
    match (old, new) {
        (Value::Object(old), Value::Object(new)) if old.keys().eq(new.keys()) => old
            .iter()
            .zip(new.values())
            .find_map(|((key, old), new)| difference_of(old, new, is_place || BOXES.contains(&key.as_str())).map(|place| format!(".{key}{place}"))),
        (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
            old.iter().zip(new).enumerate().find_map(|(n, (old, new))| difference_of(old, new, is_place).map(|place| format!("[{n}]{place}")))
        }
        (Value::Number(a), Value::Number(b)) if is_place && (a.as_f64()? - b.as_f64()?).abs() <= DISTANCE => None,
        // equal objects may have their fields in another order, and those did not get past the first line
        _ => (old.is_object() || old != new).then(|| format!(": {new}, not {old}")),
    }
}

#[test]
fn only_places_and_line_ends_may_differ() {
    const RUN: &str = r#"==== paragraphs.json
{"paragraphs": [{"id": "a", "page": 1, "src_box": [0.1, 0.8695, 0.3, 0.4], "dst_boxes": [[0.1, 0.2, 0.3, 0.4]], "src_text": "one"}]}

==== result.json
{"cost_usd": 0.0034, "model": "stub"}

==== scan.pdf
-- page 1
We update W
with plain gradient"#;
    let changed = |from: &str, to: &str| {
        assert!(RUN.contains(from), "{from}");
        difference(RUN, &RUN.replacen(from, to, 1))
    };
    assert_eq!(difference(RUN, RUN), None);
    assert_eq!(changed("0.8695", "0.8714"), None);
    assert_eq!(changed("W\nwith plain", "W with\nplain"), None);

    for (from, to, place) in [
        ("0.8695", "0.8795", "paragraphs.json.paragraphs[0].src_box[1]"),
        ("[[0.1, 0.2, 0.3, 0.4]]", "[[0.1, 0.2, 0.3, 0.4], [0.1, 0.2, 0.3, 0.4]]", "paragraphs.json.paragraphs[0].dst_boxes"),
        ("\"page\": 1", "\"page\": 1.001", "paragraphs.json.paragraphs[0].page"),
        ("\"one\"", "\"on\"", "paragraphs.json.paragraphs[0].src_text"),
        ("\"id\": \"a\", \"page\": 1", "\"page\": 1, \"id\": \"a\"", "paragraphs.json.paragraphs[0]"),
        ("}]}", "}, {}]}", "paragraphs.json.paragraphs"),
        ("0.0034", "0.0035", "result.json"),
        ("plain gradient", "gradient plain", "the text of scan.pdf"),
        ("-- page 1", "-- page 2", "the text of scan.pdf"),
        ("==== result.json", "==== results.json", "other files"),
    ] {
        let found = changed(from, to).unwrap_or_else(|| panic!("{to} passes"));
        assert!(found.starts_with(place), "{to}: {found}");
    }
}
