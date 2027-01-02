use std::sync::Arc;

use serde_json::json;

use super::models::{Script, answers, batch, batch_of, echo, error, key, outputs, single};
use crate::edits::Overrides;
use crate::json::line;
use crate::memory::Memory;
use crate::merge::Merger;
use crate::resume::Resume;
use crate::review::requests::{split_batch, with_items};
use crate::former_paragraphs::FormerParagraphs;
use crate::translator::{Former, Setup, Translator};

fn edit(source: &str, translation: &str) -> Overrides {
    Overrides::from([(key(source), translation.to_owned())])
}

#[test]
fn a_batch_goes_to_the_model_and_into_the_memory() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("memory.json");
    let (model, prompts) = echo(&[]);
    let setup = Setup { memory: Arc::new(Memory::new(Some(path.clone()), "en")), ..Setup::new(model, None) };
    let translator = Translator::new(setup);
    for times in 1..=2 {
        assert_eq!(outputs(&translator.answer(&batch(&["alpha", "beta"])).unwrap()), ["VI:alpha", "VI:beta"]);
        assert_eq!(prompts.lock().unwrap().len(), times, "without replay the memory does not answer");
    }
    assert_eq!((translator.stat("llm_items"), translator.stat("memory"), translator.memory().len()), (4, 0, 2));
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(saved["items"][key("alpha")], json!({"src": "alpha", "out": "VI:alpha"}), "written after the request");
}

#[test]
fn only_paragraphs_the_memory_lacks_are_sent() {
    let (model, prompts) = echo(&[]);
    let memory = Arc::new(Memory::new(None, "en"));
    memory.put(&key("alpha"), "alpha", "VI:alpha");
    memory.put(&key("beta"), "beta", "VI:beta");
    let translator = Translator::new(Setup { memory: memory.clone(), replay: true, ..Setup::new(model, None) });
    assert_eq!(outputs(&translator.answer(&batch(&["alpha", "beta"])).unwrap()), ["VI:alpha", "VI:beta"]);
    assert!(prompts.lock().unwrap().is_empty() && translator.stat("memory") == 2 && translator.stat("llm_items") == 0);

    let mixed = json!([{"id": 5, "input": "alpha"}, {"id": 6, "input": "gamma"}, {"id": 7, "input": "beta"}]);
    let answer = translator.answer(&batch_of(&mixed)).unwrap();
    let wanted = json!([{"id": 5, "output": "VI:alpha"}, {"id": 6, "output": "VI:gamma"}, {"id": 7, "output": "VI:beta"}]);
    assert_eq!(answer, line(&wanted));
    let sent = prompts.lock().unwrap()[0].clone();
    assert!(sent.contains("gamma") && !sent.contains("alpha") && !sent.contains("beta"));
    assert_eq!(memory.get(&key("gamma")).as_deref(), Some("VI:gamma"));

    translator.answer(&single("  hello world  ")).unwrap();
    assert_eq!(memory.get(&key("hello world")).as_deref(), Some("VI:hello world"));
    assert_eq!(translator.answer(&single("hello world")).unwrap(), "VI:hello world");
    assert_eq!(translator.answer("hi").unwrap(), "ok", "a request for something else goes through");
    assert!(prompts.lock().unwrap().len() == 3 && memory.len() == 4);
}

#[test]
fn an_edit_of_the_user_wins() {
    let memory = Arc::new(Memory::new(None, "en"));
    memory.put(&key("alpha"), "alpha", "TỪ BỘ NHỚ");
    for replay in [false, true] {
        let setup = Setup { overrides: edit("alpha", "SỬA"), memory: memory.clone(), replay, ..Setup::new(echo(&[]).0, None) };
        let translator = Translator::new(setup);
        assert_eq!(outputs(&translator.answer(&batch(&["alpha", "beta two"])).unwrap()), ["SỬA", "VI:beta two"]);
        assert_eq!(translator.stat("override"), 1);
        assert_eq!(translator.answer(&single("alpha")).unwrap(), "SỬA");
    }
}

#[test]
fn an_edit_that_lost_something_is_not_used() {
    let source = "{v1}Value is 3.5 <style id='2'>here</style>";
    for (translation, problem) in [
        ("Giá trị 3.5 đây", Some("placeholder hoặc thẻ khác chữ nguồn")),
        ("{v1}Giá trị 4 <style id='2'>đây</style>", Some("số khác chữ nguồn")),
        ("{v1}Giá trị 3,5 <style id='2'>đây</style>", None),
    ] {
        let translator = Translator::new(Setup { overrides: edit(source, translation), ..Setup::new(echo(&[]).0, None) });
        let answer = outputs(&translator.answer(&batch(&[source])).unwrap());
        assert_eq!(answer, [if problem.is_some() { format!("VI:{source}") } else { translation.to_owned() }]);
        let rejected: Vec<_> = problem.map(|problem| (key(source), problem)).into_iter().collect();
        assert_eq!(translator.rejected_edits(), rejected);
    }
}

#[test]
fn answers_that_cannot_be_used_are_not_remembered() {
    let broken = Translator::new(Setup::new(Script::new([Err(error("hỏng", "internal"))]).model(), None));
    assert!(broken.answer(&batch(&["x"])).is_err() && broken.stat("errors") == 1 && broken.memory().is_empty());

    let memory = Arc::new(Memory::new(None, "en"));
    memory.put(&key("alpha"), "alpha", "VI:alpha");
    let setup = |model| Setup { memory: memory.clone(), replay: true, ..Setup::new(model, None) };
    let garbage = Translator::new(setup(Script::of(&["không phải JSON"]).model()));
    assert_eq!(garbage.answer(&batch(&["alpha", "zeta"])).unwrap(), "không phải JSON");
    assert_eq!(memory.get(&key("zeta")), None);

    // the model left a paragraph out: no empty one may reach the page, so BabelDOC gets the incomplete answer and asks again
    let gap = Translator::new(setup(echo(&["6"]).0));
    let items = json!([{"id": 5, "input": "alpha"}, {"id": 6, "input": "gamma"}, {"id": 7, "input": "delta"}]);
    assert_eq!(outputs(&gap.answer(&batch_of(&items)).unwrap()), ["VI:delta"]);
    assert_eq!((memory.get(&key("delta")).as_deref(), memory.get(&key("gamma"))), (Some("VI:delta"), None));
}

#[test]
fn unusual_batches() {
    let translator = Translator::new(Setup::new(echo(&[]).0, None));
    let answer = translator.answer(&batch_of(&json!([{"id": "a", "input": "one"}, {"id": "b", "input": "two"}]))).unwrap();
    assert_eq!(answer, r#"[{"id": "a", "output": "VI:one"}, {"id": "b", "output": "VI:two"}]"#);
    assert!(translator.answer("## Here is the input:\n[{\"id\": 1, \"input\": \"x\"").is_ok(), "a list that cannot be read");

    let request = batch(&["a", "b"]) + "\n\nGhi chú sau mảng";
    let fewer = with_items(&request, &[json!({"id": 1, "input": "b"})]);
    let parts = split_batch(&fewer).unwrap();
    assert!(parts.items.len() == 1 && parts.items[0]["id"] == 1 && parts.tail == "\n\nGhi chú sau mảng");
}

#[test]
fn the_memory_holds_what_babeldoc_gets() {
    let reviewer = Script::of(&[&answers(&["SOÁT:a whole sentence"])]);
    let translator = Translator::new(Setup::new(Script::of(&[&answers(&["VI:a whole sentence"])]).model(), Some(reviewer.model())));
    assert_eq!(outputs(&translator.answer(&batch(&["a whole sentence"])).unwrap()), ["SOÁT:a whole sentence"]);
    assert_eq!(translator.memory().get(&key("a whole sentence")).as_deref(), Some("SOÁT:a whole sentence"));
}

#[test]
fn each_paragraph_of_a_merged_call_is_remembered() {
    let (model, prompts) = echo(&[]);
    let translator = Translator::new(Setup { merger: Some(Merger::new(2, 3)), ..Setup::new(model, None) });
    std::thread::scope(|scope| {
        for text in ["x", "y", "z"] {
            let translator = &translator;
            scope.spawn(move || assert_eq!(outputs(&translator.answer(&batch(&[text])).unwrap()), [format!("VI:{text}")]));
        }
    });
    assert_eq!((prompts.lock().unwrap().len(), translator.memory().len(), translator.stat("llm_items")), (1, 3, 3));
}

#[test]
fn a_cut_answer_is_no_translation() {
    let model = Script::new([Ok("Câu trọn vẹn.".into()), Err(error("câu trả lời bị cắt", "truncated"))]);
    let translator = Translator::new(Setup::new(model.model(), None));
    translator.answer(&single("A whole one.")).unwrap();
    assert!(translator.answer(&single("A very long one.")).is_err());
    assert_eq!(translator.memory().len(), 1);
    assert!(translator.failure().is_none(), "the document can be finished although one paragraph is always cut");
    assert_eq!(translator.stat("truncated"), 1);

    let nothing = Translator::new(Setup::new(Script::new([Err(error("bị cắt", "truncated"))]).model(), None));
    nothing.answer(&single("A very long one.")).unwrap_err();
    assert_eq!(nothing.failure().unwrap().code.as_deref(), Some("truncated"), "nothing could be translated at all");
}

#[test]
fn a_cut_review_keeps_the_draft() {
    let model = Script::new([Ok("Bản nháp đầy đủ.".into()), Err(error("bị cắt", "truncated"))]);
    let translator = Translator::new(Setup::new(model.model(), Some(model.model())));
    assert_eq!(translator.answer(&single("A sentence.")).unwrap(), "Bản nháp đầy đủ.");
}

#[test]
fn work_an_unfinished_run_paid_for_is_newer_than_the_memory() {
    let home = tempfile::tempdir().unwrap();
    let resume = Arc::new(Resume::new(home.path(), json!({})));
    resume.put(&key("alpha"), "alpha", "MỚI", vec![]);
    let memory = Arc::new(Memory::new(None, "en"));
    memory.put(&key("alpha"), "alpha", "CŨ");
    let (model, prompts) = echo(&[]);
    let translator = Translator::new(Setup { memory: memory.clone(), resume: Some(resume), replay: true, ..Setup::new(model, None) });
    assert_eq!(translator.answer(&single("alpha")).unwrap(), "MỚI");
    assert!(memory.get(&key("alpha")).as_deref() == Some("MỚI") && prompts.lock().unwrap().is_empty());
}

/// A book with a translation of "alpha", and of "edited" only by the user, is changed.
fn changed(is_rebuild: bool, answers: impl IntoIterator<Item = Result<String, crate::llm::LlmError>>) -> Translator {
    let memory = Memory::new(None, "en");
    memory.put(&key("alpha"), "alpha", "CŨ");
    let former = Former { memory, translated: [key("alpha"), key("edited")].into(), paragraphs: FormerParagraphs::default(), is_rebuild };
    Translator::new(Setup { former: Some(former), ..Setup::new(Script::new(answers).model(), None) })
}

/// A paragraph that is translated again, and refused now, keeps the translation it had.
#[test]
fn what_the_provider_refuses_keeps_its_former_translation() {
    for (code, kept) in [("bad_request", true), ("truncated", true), ("network", false)] {
        let refused = || Err(error("không", code));
        let translator = changed(false, [Ok("một câu".into()), refused(), refused(), refused()]);
        translator.answer(&single("something else")).unwrap();
        assert_eq!(translator.answer(&single("alpha")).ok(), kept.then(|| "CŨ".to_owned()), "{code}");
        assert_eq!(translator.memory().get(&key("alpha")).is_some(), kept);
        assert_eq!(translator.failure().is_none(), kept, "{code}: a run without it can be repeated");
        assert!(translator.answer(&single("never translated")).is_err());
        assert_eq!(translator.translate_lines(&["alpha"], "titles").unwrap(), kept.then(|| vec!["CŨ".to_owned()]), "{code}");
        assert_eq!(translator.failure().is_none(), kept);
    }
}

/// Whether a run ends well whose only answer is that the provider cannot translate `source`.
fn ends_well(is_rebuild: bool, source: &str, code: &str) -> bool {
    let translator = changed(is_rebuild, [Err(error("không", code))]);
    let _ = translator.answer(&single(source));
    translator.failure().is_none()
}

#[test]
fn a_refused_paragraph_does_not_stand_in_the_way_of_other_changes() {
    for code in ["bad_request", "truncated"] {
        assert!(ends_well(true, "never translated", code), "a rebuild for an edit beside it");
        assert!(!ends_well(false, "never translated", code), "pages are added and nothing at all came back");
        assert!(!ends_well(true, "edited", code), "the page shows a translation, which would be lost");
    }
    assert!(ends_well(true, "alpha", "truncated"));
    assert!(!ends_well(true, "alpha", "bad_request"), "a term was changed, and the model does nothing: it may be the wrong one");
}

/// As when the provider is down while the titles of a contents page are asked for.
#[test]
fn titles_without_an_answer_are_gaps() {
    let translator = Translator::new(Setup::new(Script::new([Ok("một câu".into()), Err(error("sập", "internal"))]).model(), None));
    translator.answer(&single("something else")).unwrap();
    assert_eq!(translator.translate_lines(&["Introduction", "Methods"], "titles").unwrap(), None);
    let failure = translator.failure().unwrap();
    assert!(failure.message.starts_with("2 đoạn chưa dịch được") && failure.code.as_deref() == Some("internal"), "{failure}");
}
