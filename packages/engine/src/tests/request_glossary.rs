use serde_json::json;

use super::models::Script;
use crate::glossary::rows_for_requests;
use crate::json::indented;
use crate::review::requests::{
    BATCH_GLOSSARY_RULE, BATCH_MARKER, GLOSSARY_HEADER, GlossaryRows, OUTPUT_FORMAT, SINGLE_MARKER, with_glossary_terms,
};
use crate::translator::{Setup, Translator};

fn terms(more: &[(&str, &str)]) -> GlossaryRows {
    let rows = [("translation model", "mô hình dịch"), ("AF", "hệ số"), ("router", "bộ định tuyến")];
    rows.iter().chain(more).map(|(source, target)| ((*source).to_owned(), (*target).to_owned())).collect()
}

fn table(name: &str, rows: &str) -> String {
    format!("## Glossary Tables\n\n### Glossary: {name}\n\n{GLOSSARY_HEADER}{rows}")
}

/// As BabelDOC writes it; `rules` and `table` are empty when it finds no term.
fn batch(text: &str, rules: &str, table: &str) -> String {
    let items = indented(&json!([{"id": 0, "input": text}]), 2);
    format!("Rules.\n\n{rules}{OUTPUT_FORMAT}JSON.\n\n## Hints\n\n\n{table}\n\n{BATCH_MARKER}\n\n{items}")
}

#[test]
fn a_plural_joins_the_rows_babeldoc_found() {
    let text = "The router picks one of the translation models.";
    let found = table("book", "| router | bộ định tuyến |\n");
    let wanted = table("book", "| router | bộ định tuyến |\n| translation model | mô hình dịch |\n");
    let sent = with_glossary_terms(&batch(text, BATCH_GLOSSARY_RULE, &found), &terms(&[]));
    assert_eq!(sent, batch(text, BATCH_GLOSSARY_RULE, &wanted));
}

#[test]
fn a_batch_without_rows_gets_the_rules_and_the_table() {
    let wanted = batch("Translation models.", BATCH_GLOSSARY_RULE, &table("run", "| translation model | mô hình dịch |\n"));
    assert_eq!(with_glossary_terms(&batch("Translation models.", "", ""), &terms(&[])), wanted);
}

#[test]
fn a_request_without_terms_stays_as_it_is() {
    let terms = terms(&[("style", "kiểu")]);
    for text in ["Long after that, nothing.", "<style id='1'>Plain</style> {v1}"] {
        for request in [batch(text, "", ""), format!("Rules.\n\n\n\n\n\n## Output\n\n{SINGLE_MARKER}\n\n{text}")] {
            assert_eq!(with_glossary_terms(&request, &terms), request);
        }
    }
}

#[test]
fn a_row_babeldoc_wrote_is_not_written_twice() {
    let request = batch("Routers and a router.", "", &table("book", "| Router | bộ định tuyến |\n"));
    assert_eq!(with_glossary_terms(&request, &terms(&[])), request);
}

#[test]
fn a_single_paragraph() {
    let request = format!("Rules.\n\n\n\n## Context / Hints\n1. x\n\n## Output\n\n{SINGLE_MARKER}\n\nTranslation models.");
    let sent = with_glossary_terms(&request, &terms(&[]));
    assert!(sent.contains("| translation model | mô hình dịch |\n\n\n## Context / Hints") && sent.matches(GLOSSARY_HEADER).count() == 1);
}

#[test]
fn the_model_and_the_reviewer_get_the_rows_and_the_memory_does_not() {
    let model = Script::of(&[r#"[{"id": 0, "output": "Các mô hình dịch."}]"#; 2]);
    let translator = Translator::new(Setup { glossary: terms(&[]), ..Setup::new(model.model(), Some(model.model())) });
    translator.answer(&batch("Translation models.", "", "")).unwrap();
    assert!(model.calls() == 2 && model.prompts().iter().all(|prompt| prompt.contains("| translation model | mô hình dịch |")));
    assert_eq!(translator.memory().source(&super::models::key("Translation models.")).as_deref(), Some("Translation models."));
}

#[test]
fn only_terms_that_fit_in_a_table_row() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("glossary.csv");
    std::fs::write(&path, "source,target,tgt_lng\nmodel,mô hình|mẫu,vi\na|b,c,vi\nempty,,vi\n機械 翻訳,dịch máy,vi\n").unwrap();
    let wanted = [("model", "mô hình mẫu"), ("機械翻訳", "dịch máy")].map(|(source, target)| (source.to_owned(), target.to_owned()));
    assert_eq!(rows_for_requests(&path).unwrap(), wanted);
}
