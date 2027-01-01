use std::path::Path;

use serde_json::{Value, json};

use crate::files::write_atomic;
use crate::memory::{Memory, source_key};

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn at(path: &Path) -> Memory {
    Memory::new(Some(path.to_owned()), "en")
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = folder.read_dir().unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn a_key_does_not_depend_on_the_spaces_around_the_text() {
    assert_eq!(source_key(" abc \n"), source_key("abc"));
    assert_eq!(source_key("abc"), "a9993e364706816a", "the same as the Python core's: notes and edits are found by it");
    assert_ne!(source_key("abc"), source_key("abd"));
}

#[test]
fn what_was_put_is_read_again_and_written_only_when_it_changed() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("mem/translations.json");
    let memory = at(&path);
    memory.save(false).unwrap();
    assert!(!path.exists() && memory.is_empty(), "nothing to write yet");
    memory.put("k1", "Self-Attention layer", "lớp tự chú ý");
    memory.put("k2", "Other", "Khác");
    memory.save(false).unwrap();
    assert_eq!(names(path.parent().unwrap()), ["translations.json"], "no file is left over");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "{\"version\": 1, \"model\": null, \"source_lang\": \"en\", \"items\": {\"k1\": {\"src\": \"Self-Attention layer\", \"out\": \
         \"lớp tự chú ý\"}, \"k2\": {\"src\": \"Other\", \"out\": \"Khác\"}}}",
        "the bytes of the Python core"
    );

    let mut again = at(&path);
    assert!(again.load(None) && again.get("k1").as_deref() == Some("lớp tự chú ý") && again.len() == 2);
    std::fs::remove_file(&path).unwrap();
    again.put("k2", "Other", "Khác");
    again.save(false).unwrap();
    assert!(!path.exists(), "the same value again is no change");
    assert_eq!(again.drop_matching(&["self-attention".into()]), 1);
    assert_eq!(again.drop_matching(&["".into(), "  ".into()]), 0);
    again.save(false).unwrap();
    assert_eq!(read(&path)["items"].as_object().unwrap().len(), 1);
    std::fs::remove_file(&path).unwrap();
    again.save(true).unwrap();
    assert!(path.is_file(), "forced");
}

#[test]
fn many_threads_lose_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("race.json");
    let mut memory = at(&path);
    memory.model = Some("openai/m".into());
    std::thread::scope(|scope| {
        for thread in 0..8 {
            let memory = &memory;
            scope.spawn(move || {
                for i in 0..40 {
                    memory.put(&format!("k{thread}-{i}"), "src", "out");
                    memory.save(false).unwrap();
                }
            });
        }
    });
    assert_eq!(read(&path)["items"].as_object().unwrap().len(), 320);
    let mut same_model = at(&path);
    assert!(same_model.load(Some("openai/m")) && same_model.model.as_deref() == Some("openai/m"));
    assert!(!at(&path).load(Some("openai/other")) && at(&path).load(None));
    assert!(!Memory::new(Some(path), "ja").load(None), "another source language");
}

#[test]
fn broken_files_and_entries() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("translations.json");
    for (content, good) in [
        ("{hỏng".to_owned(), None),
        (json!({"version": 2, "items": {}}).to_string(), None),
        (json!({"version": 1, "items": {"a": {"src": "s", "out": "o"}, "b": {"src": 1}, "c": "x"}}).to_string(), Some(1)),
    ] {
        std::fs::write(&path, content).unwrap();
        let mut memory = at(&path);
        assert_eq!(memory.load(None).then(|| memory.len()), good);
    }
    assert!(!at(&folder.path().join("none.json")).load(None) && !Memory::new(None, "en").load(None));
    Memory::new(None, "en").save(true).unwrap();

    let unwritable = at(&path.join("inside-a-file.json"));
    unwritable.put("a", "s", "o");
    assert!(unwritable.save(false).is_err() && unwritable.save(false).is_err(), "a failed write is tried again");
}

#[test]
fn a_file_is_replaced_in_one_step() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("atomic.txt");
    write_atomic(&path, "một").unwrap();
    write_atomic(&path, "hai").unwrap();
    assert_eq!((std::fs::read_to_string(&path).unwrap().as_str(), names(folder.path()).len()), ("hai", 1));
}

#[test]
fn the_glossary_it_was_made_with_is_kept() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("translations.json");
    let mut memory = at(&path);
    memory.glossary = Some("h1".into());
    memory.put("k", "a", "b");
    memory.save(false).unwrap();
    let mut again = at(&path);
    assert!(again.load(None) && again.glossary.as_deref() == Some("h1"));
    again.clear();
    assert!(again.is_empty() && again.get("k").is_none());
}
