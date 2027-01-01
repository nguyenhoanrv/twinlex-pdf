use serde_json::{Value, json};

use crate::memory::source_key;
use crate::resume::Resume;

fn fingerprint(pdf: &str, model: &str, review: Option<&str>) -> Value {
    json!({"pdf": pdf, "model": model, "review_model": review, "glossary_model": model})
}

fn first() -> Value {
    fingerprint("p", "openai/a", None)
}

fn other() -> Value {
    fingerprint("p", "claude/b", Some("claude/b"))
}

fn pairs() -> Vec<(String, String)> {
    vec![("router".into(), "bộ định tuyến".into())]
}

/// The work of a run that ended, with the error `code` when there was one.
fn stopped(home: &std::path::Path, code: Option<&str>) {
    let store = Resume::new(home, first());
    store.open(false).unwrap();
    store.put("k1", "One.", "Một.", vec![]);
    store.put_chunk("chunk", &pairs());
    store.put_summary(r#"{"domain": "AI"}"#);
    if let Some(code) = code {
        store.stop(code);
    }
    store.save(true).unwrap();
}

#[test]
fn the_same_run_takes_everything_over() {
    let home = tempfile::tempdir().unwrap();
    let store = Resume::new(home.path(), first());
    assert!(store.open(false).unwrap() == 0 && !store.path.exists());
    stopped(home.path(), None);
    assert_eq!(store.open(false).unwrap(), 1);
    assert_eq!(store.get("k1").as_deref(), Some("Một."));
    assert_eq!((store.chunk("chunk"), store.summary().as_deref()), (Some(pairs()), Some(r#"{"domain": "AI"}"#)));
    assert!(Resume::new(home.path(), first()).open(true).unwrap() == 0 && !store.path.exists(), "from scratch");
    std::fs::write(&store.path, "{hỏng").unwrap();
    assert!(store.open(false).unwrap() == 0 && !store.path.exists(), "a broken file");
}

#[test]
fn the_file_is_that_of_the_python_core() {
    let home = tempfile::tempdir().unwrap();
    stopped(home.path(), Some("billing"));
    let saved = std::fs::read_to_string(home.path().join(".resume.json")).unwrap();
    assert_eq!(
        saved,
        "{\"version\": 1, \"fingerprint\": {\"pdf\": \"p\", \"model\": \"openai/a\", \"review_model\": null, \"glossary_model\": \
         \"openai/a\"}, \"items\": {\"k1\": {\"src\": \"One.\", \"out\": \"Một.\"}}, \"summary\": \"{\\\"domain\\\": \\\"AI\\\"}\", \
         \"chunks\": {\"6df3a36b71cb8b3dd70a07dee9d57b2c0bb5c5a8\": [[\"router\", \"bộ định tuyến\"]]}, \"stopped\": \"billing\", \
         \"models\": []}"
            .replace("6df3a36b71cb8b3dd70a07dee9d57b2c0bb5c5a8", &crate::memory::sha1_hex("chunk"))
    );
}

#[test]
fn other_models_go_on_after_a_failed_call() {
    for code in ["plan_limit", "billing", "auth", "network", "rate_limit"] {
        let home = tempfile::tempdir().unwrap();
        stopped(home.path(), Some(code));
        let store = Resume::new(home.path(), other());
        assert!(store.open(false).unwrap() == 1 && store.chunk("chunk") == Some(pairs()), "{code}");
        assert_eq!(store.all_models(), ["openai/a", "claude/b"]);
        store.put("k2", "Two.", "Hai.", vec![]);
        store.save(true).unwrap();

        let again = Resume::new(home.path(), other());
        assert_eq!((again.open(false).unwrap(), again.earlier_models()), (2, vec!["openai/a".to_owned()]));
    }
}

#[test]
fn what_is_not_taken_over() {
    for (what, code, now) in [
        ("cancelled, then another model", None, other()),
        ("no quota left, but another PDF", Some("plan_limit"), fingerprint("q", "claude/b", None)),
    ] {
        let home = tempfile::tempdir().unwrap();
        stopped(home.path(), code);
        let store = Resume::new(home.path(), now);
        assert!(store.open(false).unwrap() == 0 && store.earlier_models().is_empty() && !store.path.exists(), "{what}");
    }
}

#[test]
fn the_work_of_several_models_survives_another_change() {
    let home = tempfile::tempdir().unwrap();
    stopped(home.path(), Some("plan_limit"));
    let second = Resume::new(home.path(), other());
    second.open(false).unwrap();
    second.put("k2", "Two.", "Hai.", vec![]);
    second.save(true).unwrap(); // cancelled: no reason is noted

    let first_again = Resume::new(home.path(), first());
    assert_eq!(first_again.open(false).unwrap(), 2);
    assert_eq!(first_again.all_models(), ["claude/b", "openai/a"], "the model of this run comes last");
    first_again.stop("x");
    first_again.save(true).unwrap();
    let third = Resume::new(home.path(), fingerprint("p", "gemini/c", Some("gemini/r")));
    assert!(third.open(false).unwrap() == 2 && third.all_models().last().unwrap() == "gemini/c");
    assert_eq!(Resume::new(home.path(), fingerprint("q", "openai/a", None)).open(false).unwrap(), 0);
}

#[test]
fn review_lines_stay_with_their_translation() {
    let home = tempfile::tempdir().unwrap();
    let store = Resume::new(home.path(), first());
    let (key, review) = (source_key("Body."), json!({"status": "changed"}));
    store.put(&key, "Body.", "Thân bài.", vec![review.clone()]);
    store.put(&key, "Body.", "Thân bài.", vec![]);
    assert_eq!(store.reviews(&key), [review]);
    store.put(&key, "Body.", "Bản dịch khác", vec![]);
    assert!(store.reviews(&key).is_empty(), "another translation");

    let saved = json!({
        "version": 1,
        "fingerprint": first(),
        "items": {
            "k": {"src": "a", "out": "b", "reviews": "hỏng"},
            "j": {"src": "c", "out": "d", "reviews": [1, {"status": "changed", "run_id": "x"}]},
            "i": {"src": "c"},
        },
    });
    std::fs::write(&store.path, saved.to_string()).unwrap();
    assert_eq!(store.open(false).unwrap(), 2);
    assert!(store.reviews("k").is_empty());
    assert_eq!(store.reviews("j"), [json!({"status": "changed"})], "without the run it came from");
}
