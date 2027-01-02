//! Japanese documents from their text layer to the translator: lines that break anywhere, a contents page, and what the models are asked.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use twinlex_contracts::cjk::has_cjk;

use super::models::{Script, answers, batch, key, outputs, single};
use super::outside_fonts::{pages_in, show};
use crate::contents_pages::{ContentsPage, find};
use crate::contents_pages::redraw::plan_entry;
use crate::contents_pages::translate::translate;
use crate::drawing::Faces;
use crate::edits::{USER_GLOSSARY_FILE, pending_keys};
use crate::file_errors::open_pdf;
use crate::glossary::document::{clean_page, flatten, split_references};
use crate::glossary::table::terms_of;
use crate::memory::Memory;
use crate::paragraphs::title;
use crate::review::requests::{GLOSSARY_HEADER, GlossaryRows};
use crate::source_lang::{ENGLISH, JAPANESE, core_table, system_prompt};
use crate::translator::{Setup, Translator};

/// The contents of a published guidebook (Public Data License 1.0), as its text layer has them.
const GUIDEBOOK: &str = include_str!("../../../core/tests/fixtures/ja/digital-guidebook-toc.json");
const SIZE: f32 = 12.0;
/// Where the page numbers of the guidebook start.
const FOLIO: f32 = 503.9;
const DOT: f32 = 0.278 * SIZE;

static LEADER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.*?)\s*\.{3,}\s*(\d+)$").unwrap());

fn terms() -> GlossaryRows {
    [("機械翻訳", "dịch máy"), ("大規模言語モデル", "mô hình ngôn ngữ quy mô lớn")].map(|(source, target)| (source.into(), target.into())).into()
}

/// Puts the lines of a contents page where the guidebook has them: wrapped titles go back to the left margin.
fn contents_page(lines: &[Value]) -> String {
    let mut content = String::new();
    for (n, line) in lines.iter().map(|line| line.as_str().unwrap()).enumerate() {
        let (text, folio) = LEADER.captures(line).map_or((line, None), |found| (found.get(1).unwrap().as_str(), Some(found[2].to_owned())));
        let is_item = text.split_once(") ").is_some_and(|(number, _)| number.parse::<u32>().is_ok());
        let (x, y) = (97.0 + if is_item { 24.0 } else if text.contains('.') { 12.0 } else { 0.0 }, 732.0 - 18.0 * n as f32);
        content += &show(text, x, y, SIZE);
        if let Some(folio) = folio {
            let end = x + text.chars().map(|c| if c.is_ascii() { SIZE / 2.0 } else { SIZE }).sum::<f32>() + 6.0;
            let dots = ".".repeat((((FOLIO - 6.0 - end) / DOT) as usize).max(3));
            content += &format!("BT /F2 {SIZE} Tf {end} {y} Td ({dots}) Tj ET BT /F2 {SIZE} Tf {FOLIO} {y} Td ({folio}) Tj ET\n");
        }
    }
    content
}

fn guidebook() -> (TempDir, Vec<ContentsPage>) {
    let fixture: Value = serde_json::from_str(GUIDEBOOK).unwrap();
    let pages = fixture["pages"].as_array().unwrap();
    let mut contents: Vec<String> = pages.iter().map(|page| contents_page(page["lines"].as_array().unwrap())).collect();
    contents.push((0..30).map(|n| show("本書では生成AIの利活用における留意点をまとめる。", 97.0, 732.0 - 18.0 * n as f32, SIZE)).collect());
    let contents: Vec<&str> = contents.iter().map(String::as_str).collect();
    let (folder, path) = pages_in("Ryumin-Light", "UniJIS-UTF16-H", "Japan1", &contents);
    let found = find(&open_pdf(&path).unwrap(), 0..contents.len(), |_| false).unwrap();
    (folder, found)
}

#[test]
fn the_contents_of_a_japanese_book_are_found_and_read() {
    let (_folder, pages) = guidebook();
    assert_eq!(pages.iter().map(|page| page.index).collect::<Vec<_>>(), [0, 1, 2], "and not the page of prose");
    let page = &pages[0];
    let entries: Vec<(String, &str)> = page.entries.iter().map(|entry| (entry.title(), entry.page.text.as_str())).collect();
    let folio = |title: &str| entries.iter().find(|(found, _)| found == title).unwrap_or_else(|| panic!("{title}: {entries:?}")).1;
    assert_eq!((folio("１ はじめに"), folio("１.１ 目的とスコープ")), ("4", "4"));
    assert_eq!(folio("２.１ テキスト生成AI の利活用が不適切であるケースにテキスト生成AIを用いるリスク"), "8", "no space where the line broke");
    assert!(page.entries.iter().filter(|entry| entry.lines.len() > 1).count() >= 4);
    assert!(entries.iter().any(|(title, _)| title.starts_with("1) 情報検索サービス")), "{entries:?}");
    assert_eq!(page.headings.iter().map(|heading| heading.line.text.trim()).collect::<Vec<_>>(), ["目次"]);
    let first = &pages[1].entries[0];
    assert_eq!((first.title().as_str(), first.page.text.as_str()), ("４.５ ４章 まとめ", "26"));
    assert!(pages[1].entries.len() >= 30);
}

/// The fonts of the translation have no full-width digits.
#[test]
fn the_contents_of_a_japanese_book_are_numbered_with_ordinary_digits_and_fit() {
    let (_folder, pages) = guidebook();
    let page = &pages[0];
    let model = super::models::echo(&[]).0;
    let translator = Translator::new(Setup { source_lang: JAPANESE.into(), ..Setup::new(model, None) });
    let names = translate(&pages[..1], &translator, Path::new("none.csv"), "SYSTEM", 1).unwrap().pop().unwrap().unwrap();
    let wide: Vec<&String> = names.values().filter(|name| name.chars().next().is_some_and(|c| ('０'..='９').contains(&c))).collect();
    assert!(!names.is_empty() && wide.is_empty(), "{wide:?}");
    let faces = Faces::load().unwrap();
    for entry in &page.entries[..6] {
        assert!(plan_entry(entry, "Mục đích và phạm vi của tài liệu", page, &faces, false).is_some(), "{}", entry.title());
        assert!(page.right_limit >= entry.page.bounds.x1);
    }
}

#[test]
fn the_japanese_table_and_rules() {
    let (english, japanese) = (terms_of(core_table(ENGLISH)).unwrap(), terms_of(core_table(JAPANESE)).unwrap());
    assert!(english.len() >= 50 && japanese.len() >= 56);
    assert!(japanese.values().filter(|(source, _)| has_cjk(source)).count() >= 50);
    for (source, target) in japanese.values() {
        assert!(!(source.to_owned() + target).contains(['|', '#', '\n']) && source.chars().count().max(target.chars().count()) <= 60, "{source}");
    }
    let hash = Sha256::digest(system_prompt(ENGLISH)).iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    assert_eq!(hash, "3d1f858f9bae9b1576e43db21ad46fd35974c214aa8ad7957435427acd882c28", "another text would be another translation");
    for rule in ["romaji", "Hepburn", "nguyên văn", "tiếng Nhật"] {
        assert!(system_prompt(JAPANESE).contains(rule), "{rule}");
    }
}

#[test]
fn lines_are_joined_and_references_found() {
    let flat = flatten("本研究では大規模言\n語モデルを用いた機械\n翻訳について述べる。\nGPT-4 を 使う。");
    assert!(flat.contains("大規模言語モデル") && flat.contains("機械翻訳"), "{flat}");
    let body = "本文は長い。".repeat(80);
    for heading in ["文 献", "参考文献", "７. 参考文献"] {
        let pages = [body.clone(), clean_page(&format!("{heading}\n[1] 山田 (2020) 論文 pp. 1–10.\n[2] 鈴木 (2021) 論文 pp. 2–9.\n"))];
        assert!(split_references(&pages, JAPANESE).1.contains("山田"), "{heading}");
    }
}

/// A term the user changed is found where the line broke inside it.
#[test]
fn a_term_is_found_across_a_line_break() {
    const WRAPPED: &str = "機械 翻訳は有用である.";
    let memory = Memory::new(None, JAPANESE);
    memory.put(&key(WRAPPED), WRAPPED, "Dịch máy hữu ích.");
    memory.put("other", "別の文です.", "Câu khác.");
    for term in ["機械翻訳", "機械 翻訳"] {
        assert_eq!(memory.keys_matching(&[term.into()]), [key(WRAPPED)].into(), "{term}");
    }
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join(USER_GLOSSARY_FILE), "source,target\n機械翻訳,dịch máy\n").unwrap();
    let records = [json!({"id": "p1-01-aaaaaa", "page": 1, "source_key": key(WRAPPED), "src_raw": WRAPPED, "dst_raw": "x"})];
    assert_eq!(pending_keys(folder.path(), &records, &memory), [key(WRAPPED)].into());
    assert_eq!((memory.drop_matching(&["機械翻訳".into()]), memory.len()), (1, 1));
}

#[test]
fn a_title_over_two_lines_has_no_space() {
    let of = |first: &str, second: &str| {
        let line = |source, target| json!({"page": 1, "kind": "body", "layout_label": "title", "src_text": source, "dst_text": target});
        title(&[line(first, "Dịch"), line(second, "tổng quan")]).unwrap()
    };
    assert_eq!(of("機械翻訳の", "展望"), ("機械翻訳の展望".into(), "Dịch tổng quan".into()));
    assert_eq!(of("Attention Is All", "You Need").0, "Attention Is All You Need");
}

#[test]
fn terms_babeldoc_missed_join_its_table() {
    let sent = |request: &str, answer: &str| {
        let model = Script::of(&[answer]);
        let setup = Setup { source_lang: JAPANESE.into(), glossary: terms(), ..Setup::new(model.model(), None) };
        Translator::new(setup).answer(request).unwrap();
        model.prompts().remove(0)
    };
    let table = format!("## Glossary Tables\n\n### Glossary: x\n\n{GLOSSARY_HEADER}| LLM | LLM |\n\n\n");
    let prompt = sent(&(table + &batch(&["LLM による機械 翻訳."])), &answers(&["Dịch máy bằng LLM."]));
    assert!(prompt.matches(GLOSSARY_HEADER).count() == 1 && prompt.contains("| LLM | LLM |\n| 機械翻訳 | dịch máy |"), "{prompt}");
    let prompt = sent(&single("機械 翻訳です."), "Dịch máy.");
    assert!(prompt.contains("機械翻訳です.") && prompt.contains("| 機械翻訳 | dịch máy |"), "{prompt}");
}

/// Neither the spaces nor anything else is touched when the document is English.
#[test]
fn an_english_request_reaches_the_model_as_it_is() {
    let request = batch(&["機械 翻訳は有用である."]);
    let model = Script::of(&[&answers(&["Dịch máy hữu ích."])]);
    Translator::new(Setup::new(model.model(), None)).answer(&request).unwrap();
    assert_eq!(model.prompts(), [request]);
}

#[test]
fn a_lost_placeholder_is_asked_for_once() {
    const SOURCE: &str = "<style id='3'>StableDiffusion 2.</style>{v5}と同等.{v8}";
    const LOST: &str = "<style id='3'>StableDiffusion 2.</style> tương đương.";
    const WHOLE: &str = "<style id='3'>StableDiffusion 2.</style>{v5} tương đương.{v8}";
    for (second, wanted) in [(WHOLE, WHOLE), (LOST, LOST)] {
        let model = Script::of(&[&answers(&[LOST]), &answers(&[second])]);
        let translator = Translator::new(Setup { source_lang: JAPANESE.into(), ..Setup::new(model.model(), None) });
        assert_eq!(outputs(&translator.answer(&batch(&[SOURCE])).unwrap()), [wanted]);
        assert!(model.prompts()[1].contains("{v5}, {v8}"));
    }
}

/// The app finds the paragraph of a change by this key, which the map has from `BabelDOC`'s text.
#[test]
fn the_review_log_has_the_key_of_the_paragraph() {
    const STRAY: &str = "機械 翻訳は大規模 言語モデルを用いる.";
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("review.jsonl");
    let model = Script::of(&[&answers(&["Dịch máy dùng mô hình LLM."]), &answers(&["Dịch máy dùng mô hình ngôn ngữ lớn."])]);
    let setup = Setup { source_lang: JAPANESE.into(), review_log: Some(log.clone()), ..Setup::new(model.model(), Some(model.model())) };
    Translator::new(setup).answer(&batch(&[STRAY])).unwrap();
    let lines: Vec<Value> = std::fs::read_to_string(log).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let changed: Vec<&Value> = lines.iter().filter(|line| line["status"] == "changed").map(|line| &line["source_key"]).collect();
    assert_eq!(changed, [&json!(key(STRAY))]);
}
