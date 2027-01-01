use std::sync::{Barrier, Mutex};

use serde_json::json;

use super::models::{error, outputs};
use crate::json::indented;
use crate::json::line;
use crate::llm::LlmError;
use crate::merge::{Answer, Merger};
use crate::review::requests::{BATCH_MARKER, GLOSSARY_HEADER, sources_of_batch};

const RULES: &str = "Bạn là biên dịch viên.\n\n## Style\n- Fluent.\n\n";

fn request_with(rules: &str, texts: &[&str], rows: &str) -> String {
    let mut head = format!("{rules}## Contextual Hints for Better Translation\n1. First title in full text: Attention\n\n\n");
    if !rows.is_empty() {
        head += &format!("## Glossary Tables\n\n### Glossary: run\n\n{GLOSSARY_HEADER}{rows}\n\n");
    }
    let items = texts.iter().enumerate().map(|(id, text)| json!({"id": id, "input": text, "layout_label": "text"})).collect();
    format!("{head}{BATCH_MARKER}\n\n{}", indented(&items, 2))
}

fn request(texts: &[&str]) -> String {
    request_with(RULES, texts, "")
}

/// Answers "VI <source>" for every paragraph, except those of `skipped` when they come with other batches.
fn model<'a>(calls: &'a Mutex<Vec<String>>, skipped: &'a [&str]) -> impl Fn(&str) -> Answer + Sync + 'a {
    move |request| {
        calls.lock().unwrap().push(request.to_owned());
        let sources = sources_of_batch(request);
        let alone = sources.len() <= 2;
        let items = sources.iter().filter(|(_, source)| alone || !skipped.contains(&source.as_str().unwrap()));
        Ok(line(&items.map(|(id, source)| json!({"id": id, "output": format!("VI {}", source.as_str().unwrap())})).collect()))
    }
}

fn submit_together(translate: &(dyn Fn(&str) -> Answer + Sync), requests: &[String], max_requests: usize) -> Vec<Answer> {
    let (merger, ready) = (Merger::new(4, max_requests), Barrier::new(requests.len()));
    std::thread::scope(|scope| {
        let mut threads = Vec::new();
        for request in requests {
            let (merger, ready) = (&merger, &ready);
            threads.push(scope.spawn(move || {
                ready.wait();
                merger.submit(request, &|request| translate(request))
            }));
        }
        threads.into_iter().map(|thread| thread.join().unwrap()).collect()
    })
}

fn good(answers: Vec<Answer>) -> Vec<Vec<String>> {
    answers.into_iter().map(|answer| outputs(&answer.unwrap())).collect()
}

#[test]
fn requests_waiting_together_share_one_call_and_get_their_own_paragraphs() {
    let calls = Mutex::default();
    let requests = [
        request_with(RULES, &["a0", "a1"], "| model | mô hình |\n"),
        request_with(RULES, &["b0"], "| layer | tầng |\n| model | mô hình |\n"),
        request(&["c0", "c1"]),
    ];
    let answers = submit_together(&model(&calls, &[]), &requests, 3);
    assert!(answers.iter().all(|answer| answer.as_ref().unwrap().starts_with("[{\"id\": 0, ")), "with the ids of the request");
    assert_eq!(good(answers), [vec!["VI a0", "VI a1"], vec!["VI b0"], vec!["VI c0", "VI c1"]]);
    let calls = calls.into_inner().unwrap();
    let [sent] = calls.as_slice() else { panic!("one call, not {}", calls.len()) };
    for (text, count) in [("## Style", 1), ("First title in full text", 1), ("| model | mô hình |", 1), ("| layer | tầng |", 1)] {
        assert_eq!(sent.matches(text).count(), count, "{text}");
    }
}

#[test]
fn a_batch_missing_from_the_merged_answer_is_sent_again_alone() {
    let calls = Mutex::default();
    let requests = [request(&["a0", "a1"]), request(&["b0", "b1"]), request(&["c0"])];
    let answers = good(submit_together(&model(&calls, &["b1"]), &requests, 3));
    assert_eq!(answers, [vec!["VI a0", "VI a1"], vec!["VI b0", "VI b1"], vec!["VI c0"]]);
    assert_eq!(calls.into_inner().unwrap().len(), 2);
}

#[test]
fn an_error_reaches_every_waiting_request() {
    let broke = |_: &str| Err(error("hết tiền", "billing"));
    let answers = submit_together(&broke, &[request(&["a"]), request(&["b"]), request(&["c"])], 3);
    assert!(answers.iter().all(|answer| answer.as_ref().is_err_and(|error: &LlmError| error.message == "hết tiền")));
}

#[test]
fn other_rules_or_too_much_text_are_not_merged() {
    let long = ["a".repeat(3000), "b".repeat(3000)];
    for requests in [[request(&["a"]), request_with("Luật khác.\n\n", &["b"], "")], long.map(|text| request(&[&text]))] {
        let calls = Mutex::default();
        submit_together(&model(&calls, &[]), &requests, 3);
        assert_eq!(calls.into_inner().unwrap().len(), 2);
    }
}

#[test]
fn merging_can_be_turned_off() {
    let calls = Mutex::default();
    let answers = good(submit_together(&model(&calls, &[]), &[request(&["a"]), request(&["b"])], 1));
    assert_eq!((answers, calls.into_inner().unwrap().len()), (vec![vec!["VI a".to_owned()], vec!["VI b".to_owned()]], 2));
}

#[test]
fn a_lone_request_is_sent_unchanged() {
    let calls = Mutex::default();
    let alone = request_with(RULES, &["a", "b"], "| model | mô hình |\n");
    submit_together(&model(&calls, &[]), std::slice::from_ref(&alone), 3);
    assert_eq!(calls.into_inner().unwrap(), [alone]);
}

#[test]
fn a_merged_request_looks_like_one_of_babeldoc() {
    let calls = Mutex::default();
    let row = "| model | mô hình |\n";
    submit_together(&model(&calls, &[]), &[request_with(RULES, &["a"], row), request_with(RULES, &["a"], row)], 2);
    assert_eq!(calls.into_inner().unwrap(), [request_with(RULES, &["a", "a"], row)]);
}

#[test]
fn a_cut_merged_answer_is_asked_for_batch_by_batch() {
    let sizes = Mutex::new(Vec::new());
    let cut = |request: &str| {
        let count = sources_of_batch(request).len();
        sizes.lock().unwrap().push(count);
        if count > 1 { Err(error("bị cắt", "truncated")) } else { Ok(r#"[{"id": 0, "output": "[VI]"}]"#.to_owned()) }
    };
    let answers = good(submit_together(&cut, &[request(&["One."]), request(&["Two."])], 2));
    assert_eq!(answers, [["[VI]"], ["[VI]"]]);
    assert_eq!(sizes.into_inner().unwrap(), [2, 1, 1]);
}
