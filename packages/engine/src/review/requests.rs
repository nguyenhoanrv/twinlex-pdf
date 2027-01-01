//! The requests BabelDOC writes: a batch holds a JSON list of paragraphs, a single request one paragraph as plain text.
//!
//! What is sent to a model is made from these texts byte by byte, because existing translations and the partial work of a run are found by
//! them.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};
use twinlex_contracts::cjk::strip_cjk_spaces;
use twinlex_contracts::term_match::{occurrence, searchable};

use crate::json::{indented, text};
use crate::text::{is_space, strip};

pub const BATCH_MARKER: &str = "## Here is the input:";
pub const SINGLE_MARKER: &str = "Now translate the following text:";
pub const GLOSSARY_HEADER: &str = "| Source Term | Target Term |\n|-------------|-------------|\n";
/// The rules BabelDOC puts in a request that has glossary rows: in a batch and in a single request.
pub const BATCH_GLOSSARY_RULE: &str = "## Glossary\nIf a glossary is provided:\n- Always use the exact target term.\n- Apply glossary items \
                                       even inside tags or when broken by hyphens/line breaks.\n- If glossary does NOT include a term, \
                                       translate it naturally.\n\n";
const GLOSSARY_RULE: &str = "## Glossary\n\nAlways use the glossary's **Target Term** for any occurrence of its **Source Term** (including \
                             variants, inside tags, or broken across lines).\n\nUnlisted terms are translated naturally.\n\n";
pub const OUTPUT_FORMAT: &str = "\n## Output Format\n";

static GLOSSARY_ROW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\|\s*(.+?)\s*\|\s*(.+?)\s*\|\s*$").expect("a valid pattern"));

/// Glossary terms with their translations, in the order of the table.
pub type GlossaryRows = Vec<(String, String)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Single,
    Batch,
}

/// The JSON list in a model's answer, which may be wrapped in a code block or in other text.
pub fn parse_json_array(answer: &str) -> Option<Vec<Value>> {
    match parse_json(answer)? {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

/// The JSON value in a model's answer, or the list in it.
pub fn parse_json(answer: &str) -> Option<Value> {
    let answer = strip(answer);
    let answer = answer.strip_prefix("```").map_or(answer, |rest| rest.strip_prefix("json").unwrap_or(rest).trim_start_matches(is_space));
    let answer = answer.strip_suffix("```").map_or(answer, |rest| rest.trim_end_matches(is_space));
    serde_json::from_str(answer).ok().or_else(|| {
        let (first, last) = (answer.find('[')?, answer.rfind(']')?);
        serde_json::from_str(answer.get(first..=last)?).ok()
    })
}

/// The id and the output of every item, when each one has both.
pub fn outputs(items: &[Value]) -> Option<Vec<(String, String)>> {
    items.iter().map(|item| Some((text(item.get("id")?), text(item.get("output")?)))).collect()
}

/// An item of a batch without its text counts as an empty paragraph.
pub fn input_of(item: &Value) -> String {
    item.get("input").map(text).unwrap_or_default()
}

pub fn source_of_single(request: &str) -> &str {
    request.split_once(SINGLE_MARKER).map_or("", |(_, source)| strip(source))
}

/// The paragraphs of a batch by their ids.
pub fn sources_of_batch(request: &str) -> Map<String, Value> {
    let items = request.split_once(BATCH_MARKER).and_then(|(_, rest)| parse_json_array(rest)).unwrap_or_default();
    items.iter().filter(|item| item.is_object()).map(|item| (text(&item["id"]), input_of(item).into())).collect()
}

/// `None` for a text that asks for no translation of a paragraph.
pub fn kind_of(request: &str) -> Option<Kind> {
    if request.contains(BATCH_MARKER) {
        Some(Kind::Batch)
    } else {
        request.contains(SINGLE_MARKER).then_some(Kind::Single)
    }
}

/// A batch taken apart around its list.
pub struct Batch<'a> {
    pub head: &'a str,
    pub items: Vec<Value>,
    pub tail: &'a str,
}

/// `None` when the text has no list that can be read.
pub fn split_batch(request: &str) -> Option<Batch<'_>> {
    let start = request.find(BATCH_MARKER)? + BATCH_MARKER.len();
    let rest = &request[start..];
    let body = rest.trim_start_matches(is_space);
    let mut values = serde_json::Deserializer::from_str(body).into_iter::<Value>();
    let Some(Ok(Value::Array(items))) = values.next() else { return None };
    let has_ids = items.iter().all(|item| item.get("id").is_some());
    let head = &request[..request.len() - body.len()];
    has_ids.then(|| Batch { head, items, tail: &body[values.byte_offset()..] })
}

/// The same batch with only `items` in its list.
pub fn with_items(request: &str, items: &[Value]) -> String {
    match split_batch(request) {
        Some(Batch { head, tail, .. }) => format!("{head}{}{tail}", indented(&items.into(), 1)),
        None => request.to_owned(),
    }
}

fn rows(terms: impl IntoIterator<Item = (String, String)>) -> String {
    let mut terms: Vec<_> = terms.into_iter().collect();
    terms.sort_unstable(); // BabelDOC's order
    terms.iter().map(|(source, target)| format!("| {source} | {target} |\n")).collect()
}

fn rows_in(table: &str) -> impl Iterator<Item = (String, String)> {
    GLOSSARY_ROW.captures_iter(table).map(|row| (row[1].to_owned(), row[2].to_owned()))
}

/// Where the first line after the rows of a table begins.
fn end_of_rows(table: &str) -> usize {
    let starts = std::iter::once(0).chain(table.match_indices('\n').map(|(at, _)| at + 1));
    starts.into_iter().find(|at| !table[*at..].starts_with('|')).unwrap_or(table.len())
}

/// The request with a glossary row for every term that occurs in its paragraphs by the rule of `term_match`, like everywhere else.
///
/// BabelDOC only finds a term that stands on its own: no plural, and no term that a Japanese line break cuts in two. It writes its rows as a
/// Markdown table, in a batch under "## Glossary Tables", in a single request under "## Glossary"; without a term there is no section.
pub fn with_glossary_terms(request: &str, terms: &[(String, String)]) -> String {
    let batch = split_batch(request);
    let source = match &batch {
        Some(batch) => batch.items.iter().map(input_of).collect::<Vec<_>>().join("\n"),
        None => source_of_single(request).to_owned(),
    };
    let marker = if batch.is_some() { BATCH_MARKER } else { SINGLE_MARKER };
    let Some((head, rest)) = request.split_once(marker).filter(|_| !source.is_empty()) else { return request.to_owned() };
    let text = searchable(&source);
    let present: Vec<String> = rows_in(head).map(|(source, _)| source.to_lowercase()).collect();
    let is_missing = |(source, _): &&(String, String)| !present.contains(&source.to_lowercase()) && occurrence(source, &text).is_some();
    let missing: GlossaryRows = terms.iter().filter(is_missing).cloned().collect();
    if missing.is_empty() {
        return request.to_owned();
    }
    let head = if let Some((before, table)) = head.split_once(GLOSSARY_HEADER) {
        let end = end_of_rows(table);
        format!("{before}{GLOSSARY_HEADER}{}{}", rows(rows_in(&table[..end]).chain(missing)), &table[end..])
    } else if batch.is_some() {
        let head = head.replacen(OUTPUT_FORMAT, &format!("{BATCH_GLOSSARY_RULE}{OUTPUT_FORMAT}"), 1);
        let head = head.strip_suffix("\n\n").unwrap_or(&head);
        format!("{head}## Glossary Tables\n\n### Glossary: run\n\n{GLOSSARY_HEADER}{}\n\n", rows(missing))
    } else {
        let block = format!("{GLOSSARY_RULE}### Glossary: run\n\n{GLOSSARY_HEADER}{}\n\n", rows(missing));
        match ["## Context / Hints", "## Output"].into_iter().find(|anchor| head.contains(anchor)) {
            Some(anchor) => head.replacen(anchor, &format!("{block}{anchor}"), 1),
            None => format!("{head}{block}"),
        }
    };
    format!("{head}{marker}{rest}")
}

/// The request without the spaces a line break leaves between two Japanese characters of its paragraphs. Only the model gets this text: keys,
/// guards and files follow the one BabelDOC wrote.
pub fn without_cjk_spaces(request: &str) -> String {
    if let Some(Batch { head, mut items, tail }) = split_batch(request) {
        for input in items.iter_mut().filter_map(|item| item.get_mut("input")) {
            *input = strip_cjk_spaces(&text(input)).into();
        }
        return format!("{head}{}{tail}", indented(&items.into(), 2));
    }
    match request.split_once(SINGLE_MARKER) {
        Some((head, source)) => format!("{head}{SINGLE_MARKER}{}", strip_cjk_spaces(source)),
        None => request.to_owned(),
    }
}
