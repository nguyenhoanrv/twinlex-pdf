use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::models::{Script, batch_of, key, outputs, single};
use crate::json::line;
use crate::resume::Resume;
use crate::translator::{Setup, Translator};

const REFERENCE: &str = "Jacob Devlin, Ming-Wei Chang, and Kenton Lee. 2019. BERT: Pre-training of deep bidirectional transformers. In \
                         Proceedings of NAACL, pages 4171–4186.";
const BODY: &str = "We train the model for 3 epochs with a batch size of 32 on the corpus.";
const GOOD_EDIT: &str = "Chúng tôi huấn luyện mô hình 3 epoch với lô cỡ 32 trên kho ngữ liệu.";
const BAD_EDIT: &str = "Chúng tôi huấn luyện mô hình 4 epoch với lô cỡ 32 trên kho ngữ liệu.";

fn lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn marked(lines: &[Value]) -> Vec<(String, String, Option<String>)> {
    let field = |line: &Value, name: &str| line.get(name).and_then(Value::as_str).map(str::to_owned);
    let marked = lines.iter().filter(|line| line["status"] != "items");
    let mut marked: Vec<_> =
        marked.map(|line| (field(line, "status").unwrap(), field(line, "source_key").unwrap(), field(line, "reason"))).collect();
    marked.sort();
    marked
}

fn request(inputs: &[(u32, &str)]) -> String {
    batch_of(&inputs.iter().map(|(id, text)| json!({"id": id, "input": text, "layout_label": "text"})).collect())
}

fn answer(outputs: &[(u32, &str)]) -> String {
    line(&outputs.iter().map(|(id, text)| json!({"id": id, "output": text})).collect())
}

#[test]
fn every_change_and_refusal_is_logged_with_its_run_and_paragraph() {
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("review.jsonl");
    let (third, fourth) = (BODY.replace("the corpus", "corpus three"), "This paragraph is reviewed and kept exactly as the draft.");
    let (first_single, second_single) = (format!("{BODY} Single."), format!("{BODY} Second single."));
    let same = "Đoạn bốn giữ nguyên như bản nháp của người dịch.";
    let drafts = [(2, "Nháp 3 epoch lô 32 kho ngữ liệu."), (3, "Nháp 3 epoch lô 32 đoạn ba."), (4, same)];
    let draft = Script::of(&[&answer(&drafts), "Nháp 3 epoch lô 32.", "Nháp 3 epoch lô 32 nữa."]);
    let review = Script::of(&[&answer(&[(2, GOOD_EDIT), (3, BAD_EDIT), (4, same)]), BAD_EDIT, GOOD_EDIT]);
    let setup = Setup { review_log: Some(log.clone()), run_id: "run-a".into(), ..Setup::new(draft.model(), Some(review.model())) };
    let translator = Translator::new(setup);

    let whole = translator.answer(&request(&[(1, REFERENCE), (2, BODY), (3, &third), (4, fourth)])).unwrap();
    assert_eq!(outputs(&whole), [REFERENCE, GOOD_EDIT, "Nháp 3 epoch lô 32 đoạn ba.", same], "a reference entry stays as it is");
    for text in [&first_single, &second_single, REFERENCE] {
        translator.answer(&single(text)).unwrap();
    }
    let lines = lines(&log);
    assert!(lines.iter().all(|line| line["run_id"] == "run-a"));
    let mut wanted = vec![
        ("changed".into(), key(BODY), None),
        ("rejected".into(), key(&third), Some("numbers".into())),
        ("rejected".into(), key(&first_single), Some("numbers".into())),
        ("changed".into(), key(&second_single), None),
    ];
    wanted.sort();
    assert_eq!(marked(&lines), wanted);
    let stats = translator.stats();
    for (counter, count) in
        [("reviewed", 3), ("rejected", 1), ("changed", 2), ("reference", 2), ("reviewed_items", 5), ("changed_items", 2), ("requests", 4)]
    {
        assert_eq!(stats[counter], count, "{counter}");
    }
    assert_eq!((draft.calls(), review.calls()), (3, 3), "a reference entry is no reason to call a model");
    let first = std::fs::read_to_string(&log).unwrap().lines().next().unwrap().to_owned();
    let names: Vec<String> = serde_json::from_str::<Value>(&first).unwrap().as_object().unwrap().keys().cloned().collect();
    assert_eq!(names, ["ts", "status", "source_key", "draft", "final", "src_chars", "run_id"], "as the Python core writes them");
}

#[test]
fn the_next_run_logs_the_reviews_of_the_work_it_takes_over() {
    let home = tempfile::tempdir().unwrap();
    let log = home.path().join("review.jsonl");
    let open = || {
        let resume = Arc::new(Resume::new(home.path(), json!({"model": "m"})));
        let count = resume.open(false).unwrap();
        (resume, count)
    };
    let (second, third) = (BODY.replace("the corpus", "corpus two"), "This paragraph is reviewed and kept.");
    let whole = request(&[(1, BODY), (2, &second), (3, third)]);
    let (one, two, kept) = ("Nháp 3 epoch lô 32 kho ngữ liệu.", "Nháp 3 epoch lô 32 đoạn hai.", "Đoạn ba giữ nguyên.");
    let draft = Script::of(&[&answer(&[(1, one), (2, two), (3, kept)])]);
    let review = Script::of(&[&answer(&[(1, GOOD_EDIT), (2, "Nháp 4 epoch lô 32 đoạn hai."), (3, kept)])]);
    let setup = |draft: &Arc<Script>, review: &Arc<Script>, resume: &Arc<Resume>, run: &str| Setup {
        review_log: Some(log.clone()),
        run_id: run.into(),
        resume: Some(resume.clone()),
        ..Setup::new(draft.model(), Some(review.model()))
    };
    let (first, _) = open();
    Translator::new(setup(&draft, &review, &first, "run-1")).answer(&whole).unwrap();
    first.save(true).unwrap();
    let old = marked(&lines(&log));
    assert_eq!(old.len(), 2);

    let (again, count) = open();
    assert_eq!((count, again.reviews(&key(&second)).len(), again.reviews(&key(third)).len()), (3, 1, 0));
    assert!(again.reviews(&key(BODY))[0].get("run_id").is_none());
    let nobody = Script::of(&[]);
    let translator = Translator::new(setup(&nobody, &nobody, &again, "run-2"));
    translator.answer(&whole).unwrap();
    translator.answer(&whole).unwrap();
    translator.answer(&single(BODY)).unwrap();
    assert_eq!((translator.stat("resume"), translator.stat("llm_items")), (7, 0));
    let new: Vec<Value> = lines(&log).into_iter().filter(|line| line["run_id"] == "run-2").collect();
    assert_eq!(marked(&new), old, "each line once, although the paragraphs were asked for again");
}

#[test]
fn finished_work_is_used_before_the_model_and_grows() {
    let home = tempfile::tempdir().unwrap();
    let resume = Arc::new(Resume::new(home.path(), json!({"model": "m"})));
    resume.put(&key("Done paragraph one."), "Done paragraph one.", "VI một (dở dang)", vec![]);
    let model = Script::of(&[r#"[{"id": 2, "output": "VI hai"}]"#]);
    let setup = Setup { replay: true, resume: Some(resume.clone()), ..Setup::new(model.model(), None) };
    setup.memory.put(&key("Memory paragraph."), "Memory paragraph.", "VI bộ nhớ");
    let overrides = [(key("Override paragraph."), "VI sửa tay".to_owned())].into();
    let translator = Translator::new(Setup { overrides, ..setup });
    let whole = request(&[(1, "Done paragraph one."), (2, "New paragraph two."), (3, "Memory paragraph."), (4, "Override paragraph.")]);
    assert_eq!(outputs(&translator.answer(&whole).unwrap()), ["VI một (dở dang)", "VI hai", "VI bộ nhớ", "VI sửa tay"]);
    assert_eq!((translator.stat("resume"), translator.stat("llm_items"), model.calls()), (1, 1, 1));
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&resume.path).unwrap()).unwrap();
    assert_eq!(saved["items"][key("New paragraph two.")]["out"], "VI hai");
}
