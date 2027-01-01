//! Translates the titles of contents pages, one request for each page, in the form of BabelDOC's requests, so that the review can check them
//! like paragraphs.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};
use twinlex_contracts::term_match::{occurrence, searchable};
use unicode_normalization::UnicodeNormalization;

use super::{ContentsPage, Part};
use crate::glossary::table::read_terms;
use crate::json::indented;
use crate::llm::LlmError;
use crate::memory::source_key;
use crate::parallel;
use crate::text::strip;
use crate::translator::Translator;

const INSTRUCTION: &str = "Dưới đây là tên các mục trên MỘT trang mục lục của sách (layout_label: toc entry). Dịch từng tên mục sang tiếng Việt \
ngắn gọn, đúng thuật ngữ, theo luật ở trên và glossary.
- Mỗi tên mục là một đơn vị độc lập: không gộp, không tách, không đổi thứ tự.
- Giữ nguyên số, ký hiệu và tên riêng; không thêm số mục hay số trang.
- Bản dịch không dài hơn bản gốc quá nhiều, vì mục lục có chỗ hẹp.
Trả về MỘT mảng JSON cùng độ dài và cùng \"id\", mỗi phần tử {\"id\": ..., \"output\": \"tên mục tiếng Việt\"}. Không giải thích, không ```json.
";
const MAX_TERMS: usize = 80;

/// "10 ", "2.1 ", "A.1 ", "１.１ ", "第3章 "; the "A" of "A History" is no number.
static NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([\d０-９]{1,3}(?:[.．][\d０-９]{1,3})*[.．]?|[A-Z](?:\.\d{1,3})+\.?|第[\d０-９]{1,3}[章節編部])\s+\S").expect("a valid pattern")
});

/// The translation of each part of a page.
pub type Translations = HashMap<Part, String>;

/// The section number in front of a title, and the title, which is what the memory and the edits of the user know.
pub fn split_number(text: &str) -> (&str, &str) {
    NUMBER.captures(text).map_or(("", text), |found| {
        let (_, [number]) = found.extract();
        (number, text[number.len()..].trim_start())
    })
}

fn glossary_lines(glossary: &Path, texts: &[&str]) -> String {
    let texts: Vec<String> = texts.iter().map(|text| searchable(text)).collect();
    let terms = read_terms(glossary).unwrap_or_default();
    let mut found: Vec<&(String, String)> = terms.values().filter(|(term, _)| texts.iter().any(|text| occurrence(term, text).is_some())).collect();
    found.sort();
    found.dedup();
    found.truncate(MAX_TERMS);
    if found.is_empty() {
        return String::new();
    }
    let lines: Vec<String> = found.into_iter().map(|(term, translation)| format!("- {term} → {translation}")).collect();
    format!("Glossary (dùng đúng các bản dịch này):\n{}\n\n", lines.join("\n"))
}

fn request(system_prompt: &str, glossary: &Path, names: &[&str]) -> String {
    let items: Value = names.iter().enumerate().map(|(id, name)| json!({"id": id, "input": name, "layout_label": "toc entry"})).collect();
    let (rules, glossary) = (strip(system_prompt), glossary_lines(glossary, names));
    format!("{rules}\n\n{glossary}{INSTRUCTION}\n## Here is the input:\n\n{}", indented(&items, 2))
}

/// The titles of one page on their way through the model.
struct Plan {
    /// Each part with its section number, in plain digits, as the fonts have no wide ones (１.１ in Japanese contents).
    parts: Vec<(Part, String)>,
    names: Vec<String>,
    found: Vec<Option<String>>,
    /// Titles this page sends, and those that an earlier page sends.
    sent: Vec<usize>,
    waiting: Vec<usize>,
}

/// Translates the titles of `pages`, and returns for each page its translations, or `None` when the model failed there. Up to `workers`
/// requests run at once. An error is returned when it ends the run.
///
/// A title that is on several pages ("Exercises") is sent once: the later pages wait for the first one. When that page fails, a later one
/// sends the title itself.
pub fn translate(
    pages: &[ContentsPage],
    translator: &Translator,
    glossary: &Path,
    system_prompt: &str,
    workers: usize,
) -> Result<Vec<Option<Translations>>, LlmError> {
    let parts: Vec<_> = pages.iter().map(ContentsPage::parts).collect();
    translate_parts(&parts, translator, glossary, system_prompt, workers)
}

pub(crate) fn translate_parts(
    pages: &[Vec<(Part, String)>],
    translator: &Translator,
    glossary: &Path,
    system_prompt: &str,
    workers: usize,
) -> Result<Vec<Option<Translations>>, LlmError> {
    let mut sent_before: HashSet<String> = HashSet::new();
    let plan = |parts: &Vec<(Part, String)>| {
        let split = parts.iter().map(|(part, text)| (*part, split_number(text)));
        let (parts, names): (Vec<_>, Vec<_>) = split.map(|(part, (number, name))| ((part, number.nfkc().collect::<String>()), name.to_owned())).unzip();
        let mut plan = Plan { found: vec![None; names.len()], parts, names, sent: Vec::new(), waiting: Vec::new() };
        let mut mine = HashSet::new();
        for (i, name) in plan.names.iter().enumerate() {
            let key = source_key(name);
            if translator.keeps_translations() && sent_before.contains(&key) {
                plan.waiting.push(i);
            } else if let Some(known) = translator.known_line(name) {
                plan.found[i] = Some(known);
            } else {
                plan.sent.push(i);
                mine.insert(key);
            }
        }
        sent_before.extend(mine);
        plan
    };
    let plans: Vec<Plan> = pages.iter().map(plan).collect();
    let send = |plan: &Plan, which: &[usize]| {
        if which.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let names: Vec<&str> = which.iter().map(|i| &*plan.names[*i]).collect();
        translator.translate_lines(&names, &request(system_prompt, glossary, &names))
    };
    let answers = parallel::map(&plans, workers, |plan| send(plan, &plan.sent))?;

    let mut done = Vec::new();
    for (mut plan, answer) in plans.into_iter().zip(answers) {
        let waiting = if answer.is_some() { std::mem::take(&mut plan.waiting) } else { Vec::new() };
        let mut missing = Vec::new();
        for i in waiting {
            plan.found[i] = translator.known_line(&plan.names[i]);
            if plan.found[i].is_none() {
                missing.push(i);
            }
        }
        let rest = if answer.is_some() { send(&plan, &missing)? } else { None };
        let (Some(answer), Some(rest)) = (answer, rest) else {
            done.push(None);
            continue;
        };
        for (i, name) in plan.sent.iter().zip(answer).chain(missing.iter().zip(rest)) {
            plan.found[*i] = Some(name);
        }
        let named = plan.parts.into_iter().zip(plan.found).filter_map(|((part, number), name)| {
            let space = if number.is_empty() { "" } else { " " };
            Some((part, format!("{number}{space}{}", name?)))
        });
        done.push(Some(named.collect()).filter(|found: &Translations| !found.is_empty()));
    }
    Ok(done)
}
