//! Rules for Japanese documents that the English path shares its code with.

use std::sync::Arc;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::models::{Script, batch_of, key};
use crate::glossary::document::{chunks, split_references};
use crate::polish::repair_from_japanese;
use crate::review::guards::{override_problem, refusal};
use crate::review::prompt;
use crate::review::references::is_reference_entry;
use crate::text::{fill, squeeze};
use crate::translator::{Setup, Translator};

fn fixture(name: &str) -> Vec<Value> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../core/tests/fixtures/ja/").to_owned() + name;
    serde_json::from_str::<Value>(&std::fs::read_to_string(path).unwrap()).unwrap()["items"].as_array().unwrap().clone()
}

fn texts(name: &str) -> Vec<String> {
    fixture(name).iter().map(|text| text.as_str().unwrap().to_owned()).collect()
}

fn sha256(text: &str) -> String {
    format!("{:x}", Sha256::digest(text))
}

/// The prompts of existing translations: another text would be another translation, and the partial work of a run would not fit.
#[test]
fn the_english_prompts_are_those_of_the_python_core() {
    let extract = [("domain", "D"), ("summary", "S"), ("reference", "R\n"), ("text", "T"), ("max_terms", "30")];
    let review = [("domain", "D"), ("summary", "S"), ("reference", "R"), ("entries", "E")];
    for (text, hash) in [
        (fill(include_str!("../glossary/prompts/extract.en.txt"), &extract), "fba17c739ee6fd175ea7f5a494ffd7628f89a6e4161d9ba55d472fd79cf615d5"),
        (fill(include_str!("../glossary/prompts/summary.txt"), &[("text", "T")]), "3086e2971dfac574e31b002e422d430328b1add09e3f6592edea72a397862de7"),
        (fill(include_str!("../glossary/prompts/review.en.txt"), &review), "502caf8f0d47402553fbb0ae9ace919013eac3ebaec26bbc0f39c0c2c93db861"),
        (prompt("en", false, "Q", "D"), "cfb99fb9269371ec1ee1fdea4f252b02320275a351dbff0eaf76460b4bb707ff"),
        (prompt("en", true, "Q", "D"), "3190fee2f8170d76ca2591692f5b9e1bd7bc9c2438d97bf0cd4fc134a79c85b1"),
    ] {
        assert_eq!(sha256(&text), hash, "{}", &text[..60]);
    }
    assert!(prompt("ja", false, "Q", "D").contains("Nhật→Việt") && prompt("ja", true, "Q", "D").contains("Nhật→Việt"));
}

#[test]
fn sentences_end_without_a_space() {
    let page = format!("{}。{}。{}", "あ".repeat(500), "い".repeat(500), "う".repeat(100));
    let chunks = chunks(&[page], "ja");
    assert!(chunks.len() >= 2 && chunks.iter().all(|chunk| chunk.chars().count() <= 700));
    let pages = ["本文は長い。".repeat(80), "7. 参考文献\n[1] 山田 (2020) 論文 pp. 1–10.\n[2] 鈴木 (2021) 論文 pp. 2–9.\n".into(), String::new()];
    let (kept, references) = split_references(&pages, "ja");
    assert!(references.contains("山田") && !kept.concat().contains("山田"));
}

#[test]
fn reference_entries() {
    let is_entry = |text: &str| is_reference_entry(text, "ja", None);
    let prose: Vec<String> = ["body-jxiv-932.json", "body-jxiv-936.json"].into_iter().flat_map(texts).collect();
    assert!(prose.len() >= 20);
    assert_eq!(prose.iter().filter(|text| is_entry(text)).collect::<Vec<_>>(), [""; 0]);
    let all: Vec<String> = ["refs-jxiv-932.json", "refs-jxiv-936.json", "refs-jxiv-1746.json"].into_iter().flat_map(texts).collect();
    assert!(texts("refs-jxiv-1746.json")[..2].iter().all(|text| is_entry(text)));
    let with_volume: Vec<String> = texts("refs-jxiv-932.json").into_iter().filter(|text| text.contains("vol.") && text.contains("pp.")).collect();
    assert!(with_volume.len() >= 2 && with_volume.iter().all(|text| is_entry(text)));

    let tag = regex::Regex::new(r"</?style[^>]*>|\{v\d+\}|^\s*\[\d+\]\s*").unwrap();
    let region = squeeze(&all.iter().map(|text| tag.replace_all(text, "")).collect::<String>());
    for entry in all.iter().filter(|text| text.chars().count() >= 40) {
        assert!(is_reference_entry(entry, "ja", Some(&region)), "{entry}");
    }
    let note = "(注13):2 つの機械翻訳システムの出力群を比較し,どちらのシステムがより高い翻訳品質であるかを判定する評価方法.";
    assert!(!is_reference_entry(note, "ja", Some(&(squeeze(note) + &region))), "a footnote among the references");
    assert!(!is_entry(
        "例えば,「先発登板する」と訳す必要があることや,日本の法令文書では「(第1)項」を “paragraph (1)” と訳す必要がある(2023).\
         本研究ではこれを扱う."
    ));
    assert!(!is_entry("2023年に発表された手法である．我々の提案は pp. 10 にある．"));
}

#[test]
fn a_correction_may_be_longer_than_the_japanese() {
    let mut refused_as_english = 0;
    for pair in fixture("review-pairs.json") {
        let field = |name: &str| pair[name].as_str().unwrap().to_owned();
        let (source, draft, edited) = (field("source"), field("draft"), field("edited"));
        refused_as_english += usize::from(refusal(&source, &draft, &edited, "en").is_some_and(|reason| reason.contains("length ratio")));
        assert_eq!(refusal(&source, &draft, &edited, "ja"), None);
    }
    assert!(refused_as_english >= 5);
    let (source, draft) = ("あ".repeat(100), "x".repeat(200));
    for length in [20, 600] {
        assert!(refusal(&source, &draft, &"y".repeat(length), "ja").is_some());
    }
    assert!(refusal("Hello world", "Xin chào thế giới", "Xin chào thế giới tuyệt vời nhất mọi thời đại hôm nay", "en").is_some());
    assert_eq!(refusal("４章の結果は", "Chương 4: kết quả là", "Chương 4: kết quả là", "ja"), None);
    assert_eq!(refusal("４章の結果は", "Chương 4: kết quả", "Chương 5: kết quả", "ja").as_deref(), Some("numbers"));
    assert!(override_problem(Some("４章の結果"), "Chương 4: kết quả").is_none() && override_problem(Some("４章"), "Chương 5").is_some());
}

#[test]
fn the_models_get_the_text_without_stray_spaces() {
    let stray = "機械 翻訳は大規模 言語モデルを用いる.";
    let clean = "機械翻訳は大規模言語モデルを用いる.";
    let entry = "{v1}[1] 山田 (2020) 論文 pp. 1–10.";
    let request = batch_of(&json!([{"id": 0, "input": stray, "layout_label": "text"}, {"id": 1, "input": entry}]));
    let draft = r#"[{"id": 0, "output": "Dịch máy dùng mô hình ngôn ngữ lớn."}]"#;
    let model = Script::of(&[draft, draft]);
    let glossary = [("機械翻訳", "dịch máy"), ("大規模言語モデル", "mô hình ngôn ngữ quy mô lớn")];
    let translator = Translator::new(Setup {
        source_lang: "ja".into(),
        glossary: glossary.map(|(source, target)| (source.into(), target.into())).into(),
        reference_region: Some("[1]山田(2020)論文pp.1–10.".into()),
        ..Setup::new(model.model(), Some(model.model()))
    });
    let answer = translator.answer(&request).unwrap();
    assert_eq!(super::models::outputs(&answer)[1], entry);
    for prompt in model.prompts() {
        assert!(prompt.contains(clean) && !prompt.contains("機械 翻訳"));
        assert!(prompt.contains("| 機械翻訳 | dịch máy |"));
    }
    assert!(translator.memory().get(&key(stray)).is_some() && translator.memory().get(&key(clean)).is_none(), "keys follow BabelDOC");
}

#[test]
fn errors_that_keep_coming_back() {
    let repair = |source, output| repair_from_japanese(source, output);
    let (text, reasons) = repair("StableDiffusion 2.1 [19] と同等", "tương đương StableDiffusion 2.0 với");
    assert_eq!((text.as_str(), reasons.len()), ("tương đương StableDiffusion 2.1 với", 1));
    for (source, output) in [
        ("版 2.1 と 3.5", "phiên bản 2,1 và 3.5"),
        ("Apache-2.0 で公開", "Apache-2.0 công bố"),
        ("1.5 と 2.5", "1.6 và 2.6"),
        ("バージョン 2.1", "phiên bản 3.1"),
        ("GPT-3.5 の P100", "GPT-3.5 với P100"),
        ("Item (1) text (2) more", "Mục (1) văn bản(2) Thêm"),
    ] {
        assert_eq!(repair(source, output), (output.to_owned(), vec![]));
    }
    for (source, output, wanted) in [
        (
            "<style id='10'>出現した </style>2022<style id='12'>年末〜",
            "cuối năm</style>2022<style id='12'> đến",
            "cuối năm </style>2022<style id='12'> đến",
        ),
        (
            "<style id='1'>(注</style>1<style id='3'>):本稿",
            "<style id='1'>(Chú thích</style>1<style id='3'>): Mặc",
            "<style id='1'>(Chú thích </style>1<style id='3'>): Mặc",
        ),
        (
            "<style id='1'>(1) </style>文脈の翻訳<style id='3'>(2) </style>適切な",
            "<style id='1'>(1) </style>Dịch văn bản<style id='3'>(2) </style>Sử dụng",
            "<style id='1'>(1) </style>Dịch văn bản <style id='3'>(2) </style>Sử dụng",
        ),
    ] {
        assert_eq!(repair(source, output).0, wanted);
    }
    let model = Script::of(&[r#"[{"id": 0, "output": "Tương đương StableDiffusion 2.0."}]"#]);
    let translator = Translator::new(Setup { source_lang: "ja".into(), ..Setup::new(Arc::clone(&model).model(), None) });
    let answer = translator.answer(&batch_of(&json!([{"id": 0, "input": "StableDiffusion 2.1 と同等."}]))).unwrap();
    assert_eq!(super::models::outputs(&answer), ["Tương đương StableDiffusion 2.1."]);
}
