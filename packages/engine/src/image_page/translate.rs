//! Translates the blocks of an image page or a figure, one request for each, in the form of BabelDOC's requests, so that the review and its
//! guards work on them like on paragraphs.
//!
//! What was translated is kept in a file beside the translation: after a change that only concerns the drawing, no model is called again.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use anyhow::Context as _;
use regex::Regex;
use serde_json::{Map, Value, json};
use twinlex_contracts::term_match::{occurrence, searchable};

use super::layout::{Block, Kind};
use super::render::Outputs;
use super::without_marks;
use crate::files::write_atomic;
use crate::glossary::sha256_hex;
use crate::json::{indented, line, text};
use crate::llm::LlmError;
use crate::review::requests::{BATCH_MARKER, GLOSSARY_HEADER, GlossaryRows, parse_json_array};
use crate::source_lang::{ENGLISH, system_prompt};
use crate::text::strip;
use crate::translator::Translator;

pub const CACHE_FILE: &str = "imagepage-cache.json";
/// Part of the key of each kept translation: another version forgets them all.
const VERSION: &str = "1";
/// A longer page is asked for in parts.
const MAX_BLOCKS: usize = 40;
const MAX_CHARS: usize = 6000;

const PAGE_RULES: &str = include_str!("../../../core/src/twinlex/prompts/image-page-vi.txt");
/// BabelDOC's rules.
const STRUCTURE_RULES: &str = include_str!("prompts/structure-rules.txt");

/// The blocks of one page or figure after the translation.
#[derive(Clone, Debug, Default)]
pub struct Translated {
    /// By the ids of the blocks, perhaps with `<b>` in them.
    pub outputs: Outputs,
    /// Blocks that stayed as they were: names, or something to look at.
    pub unchanged: Vec<usize>,
    /// Blocks the model left out; they keep their text.
    pub missing: Vec<usize>,
    pub is_cached: bool,
}

/// What the translations of a run have in common.
pub struct Context<'a> {
    pub translator: &'a Translator,
    pub source_lang: &'a str,
    /// The names of the models, for the keys of what is kept.
    pub model: &'a str,
    pub review_model: Option<&'a str>,
}

pub struct PageTranslator<'a> {
    context: Context<'a>,
    terms: GlossaryRows,
    terms_key: String,
    file: PathBuf,
    kept: Mutex<Map<String, Value>>,
}

/// The same hash for the same terms, in any order.
fn key_of_terms(terms: &GlossaryRows) -> String {
    let mut sorted = terms.clone();
    sorted.sort_unstable();
    sha256_hex(line(&json!(sorted)).as_bytes())[..16].to_owned()
}

/// One request for `blocks`.
pub fn request(blocks: &[&Block], terms: &[&(String, String)], hints: &[String], source_lang: &str) -> String {
    let mut parts = vec![strip(system_prompt(source_lang)).to_owned(), strip(PAGE_RULES).to_owned(), STRUCTURE_RULES.to_owned()];
    if !hints.is_empty() {
        let hints: Vec<String> = hints.iter().enumerate().map(|(n, hint)| format!("{}. {hint}", n + 1)).collect();
        parts.push(format!("## Contextual Hints for Better Translation\n{}", hints.join("\n")));
    }
    if !terms.is_empty() {
        let rows: Vec<String> = terms.iter().map(|(source, target)| format!("| {source} | {target} |")).collect();
        parts.push(format!("## Glossary Tables\n\n### Glossary: ai-vi\n\n{GLOSSARY_HEADER}{}", rows.join("\n")));
    }
    let name = |kind: Kind| if kind == Kind::Text { "plain text" } else { kind.name() };
    let items: Value = blocks.iter().map(|block| json!({"id": block.id, "input": block.marked, "layout_label": name(block.kind)})).collect();
    parts.push(format!("{BATCH_MARKER}\n\n{}", indented(&items, 2)));
    parts.join("\n\n")
}

/// The blocks in groups small enough for one request.
fn in_parts<'a>(blocks: &[&'a Block]) -> Vec<Vec<&'a Block>> {
    let (mut parts, mut chars): (Vec<Vec<&Block>>, usize) = (Vec::new(), 0);
    for block in blocks {
        let more = block.marked.chars().count();
        match parts.last_mut() {
            Some(part) if part.len() < MAX_BLOCKS && chars + more <= MAX_CHARS => {
                part.push(block);
                chars += more;
            }
            _ => {
                parts.push(vec![block]);
                chars = more;
            }
        }
    }
    parts
}

/// The error of a provider that does not translate the text it was asked.
fn refused(error: &anyhow::Error) -> Option<&LlmError> {
    error.downcast_ref().filter(|error: &&LlmError| error.refuses_content())
}

fn finished(blocks: &[&Block], answers: &HashMap<usize, String>, is_cached: bool) -> Translated {
    let mut out = Translated { is_cached, ..Translated::default() };
    for block in blocks {
        let answer = answers.get(&block.id).map_or("", String::as_str);
        let plain = without_marks(block, answer);
        if strip(&plain).is_empty() {
            out.missing.push(block.id);
            out.outputs.insert(block.id, block.marked.clone()); // better its own text than none
            continue;
        }
        if strip(&plain).to_lowercase() == strip(&block.text).to_lowercase() {
            out.unchanged.push(block.id);
        }
        out.outputs.insert(block.id, answer.to_owned());
    }
    out
}

impl<'a> PageTranslator<'a> {
    /// `forget` starts without the translations kept in `file`.
    pub fn new(context: Context<'a>, terms: GlossaryRows, file: PathBuf, forget: bool) -> Self {
        let read = || {
            let found: Value = serde_json::from_str(&std::fs::read_to_string(&file).ok()?).ok()?;
            (found["version"] == VERSION).then(|| found["entries"].as_object().cloned())?
        };
        let kept = if forget { None } else { read() };
        Self { terms_key: key_of_terms(&terms), context, terms, kept: Mutex::new(kept.unwrap_or_default()), file }
    }

    fn kept(&self) -> MutexGuard<'_, Map<String, Value>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn key(&self, blocks: &[&Block], hint: Option<&str>) -> String {
        let context = &self.context;
        let blocks: Value = blocks.iter().map(|block| json!([block.id, block.kind.name(), block.marked])).collect();
        let mut key = vec![json!(VERSION), json!(context.model), json!(context.review_model), json!(self.terms_key), blocks];
        if context.source_lang != ENGLISH {
            key.push(json!(context.source_lang));
        }
        key.extend(hint.map(|hint| json!(hint)));
        sha256_hex(line(&key.into()).as_bytes())
    }

    fn keep(&self, key: String, outputs: &Outputs) -> io::Result<()> {
        let sorted: BTreeMap<_, _> = outputs.iter().collect();
        let outputs: Map<String, Value> = sorted.into_iter().map(|(id, output)| (id.to_string(), output.as_str().into())).collect();
        let mut kept = self.kept();
        kept.insert(key, json!({"outputs": outputs}));
        write_atomic(&self.file, &line(&json!({"version": VERSION, "entries": *kept})))
    }

    /// Asks for each block alone. One that is refused again has the translation from before this run, or none.
    fn ask_alone(&self, blocks: &[&Block], hints: &[String]) -> anyhow::Result<HashMap<usize, String>> {
        let mut answers = HashMap::new();
        for block in blocks {
            match self.ask(&[*block], hints) {
                Ok(answer) => answers.extend(answer),
                Err(error) => {
                    let former = refused(&error).map(|error| self.context.translator.take_former(&[&block.marked], error)).ok_or(error)?;
                    answers.extend(former.map(|former| (block.id, former.concat())));
                }
            }
        }
        Ok(answers)
    }

    /// The answers that came, by the ids of their blocks.
    fn ask(&self, blocks: &[&Block], hints: &[String]) -> anyhow::Result<HashMap<usize, String>> {
        static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+$").expect("a valid pattern"));
        let page = searchable(&blocks.iter().map(|block| block.text.as_str()).collect::<Vec<_>>().join(" "));
        let terms: Vec<_> = self.terms.iter().filter(|(source, _)| occurrence(source, &page).is_some()).collect();
        let translator = self.context.translator;
        let answer = translator.answer(&request(blocks, &terms, hints, self.context.source_lang)).map_err(|error| match translator.take_file_error() {
            Some(cause) => anyhow::Error::from(cause).context("không ghi được phần đã dịch"),
            None => error.into(),
        })?;
        let items = parse_json_array(&answer).unwrap_or_default();
        let output = |item: &Value| {
            let id = item.get("id").map(text).filter(|id| ID.is_match(id))?.parse().ok()?;
            Some((id, strip(&item.get("output").map(text).unwrap_or_default()).to_owned()))
        };
        Ok(items.iter().filter_map(output).collect())
    }

    /// Translates those of `blocks` that are to be translated, on page `index` (from 0) of `total`. An error ends the run or this page; its
    /// message names the page. `hint` tells the model what the texts are when they are not those of a whole page.
    pub fn translate(&self, index: usize, total: usize, blocks: &[&Block], hint: Option<&str>) -> anyhow::Result<Translated> {
        let blocks: Vec<&Block> = blocks.iter().copied().filter(|block| block.translate).collect();
        if blocks.is_empty() {
            return Ok(Translated::default());
        }
        let key = self.key(&blocks, hint);
        let known = self.kept().get(&key).and_then(|kept| kept["outputs"].as_object().cloned());
        if let Some(known) = known {
            let answers = known.iter().filter_map(|(id, output)| Some((id.parse().ok()?, output.as_str()?.to_owned()))).collect();
            return Ok(finished(&blocks, &answers, true));
        }
        let mut hints = vec![hint.map_or_else(
            || {
                format!(
                    "This is page {} of {total} of a document made of images (a slide or a scanned page); each item is one text block of \
                     that page, in reading order.",
                    index + 1
                )
            },
            str::to_owned,
        )];
        if let Some(title) = blocks.iter().find(|block| block.kind == Kind::Title) {
            hints.push(format!("Title of this page: {}", title.text));
        }
        let mut answers = HashMap::new();
        let on_page = |error: anyhow::Error| match error.downcast::<LlmError>() {
            Ok(error) if !error.stops_run() => LlmError { message: format!("không dịch được trang {}: {error}", index + 1), ..error }.into(),
            Ok(error) => error.into(),
            Err(error) => error,
        };
        for part in in_parts(&blocks) {
            let first = match self.ask(&part, &hints) {
                // the same request would be refused or cut short again, because of one of its blocks or of them all
                Err(error) if refused(&error).is_some() => {
                    answers.extend(self.ask_alone(&part, &hints).map_err(on_page)?);
                    continue;
                }
                first => first.map_err(on_page)?,
            };
            answers.extend(first);
            let missing: Vec<&Block> = part.into_iter().filter(|block| answers.get(&block.id).is_none_or(String::is_empty)).collect();
            if !missing.is_empty() {
                // once more, without the others
                let more = match self.ask(&missing, &hints) {
                    Err(error) if refused(&error).is_some() => self.ask_alone(&missing, &hints),
                    more => more,
                };
                answers.extend(more.map_err(on_page)?.into_iter().filter(|(_, answer)| !answer.is_empty()));
            }
        }
        let out = finished(&blocks, &answers, false);
        // what the user wrote is not what the model said
        if out.missing.is_empty() && !blocks.iter().any(|block| self.context.translator.is_edited(&block.marked)) {
            self.keep(key, &out.outputs).with_context(|| format!("không ghi được {}", self.file.display()))?;
        }
        Ok(out)
    }
}

/// Adds what is kept in the file `old` to `new`, whose own translations count more. Files of another version are left alone.
pub fn join_caches(old: &Path, new: &Path) -> io::Result<()> {
    let read = |path: &Path| -> Option<Map<String, Value>> {
        let mut found: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        (found["version"] == VERSION).then(|| found["entries"].as_object_mut().map(std::mem::take))?
    };
    let Some(mut entries) = read(old) else { return Ok(()) };
    match read(new) {
        Some(more) => entries.extend(more),
        None if new.exists() => return Ok(()),
        None => {}
    }
    write_atomic(new, &line(&json!({"version": VERSION, "entries": entries})))
}

#[cfg(test)]
mod tests {
    use super::super::layout::{Align, Style};
    use super::*;
    use crate::drawing::Face;
    use crate::translator::Setup;

    fn block(id: usize, kind: Kind, text: &str) -> Block {
        let face = Face { is_serif: false, is_bold: false };
        Block {
            id,
            lines: Vec::new(),
            text: text.replace("<b>", "").replace("</b>", ""),
            marked: text.into(),
            bounds: [0; 4],
            place: [0.0; 4],
            area: None,
            style: Style { face, color: [0; 3], ground: [255; 3], size: 40.0, width: 1.0, score: 1.0 },
            align: Align::Left,
            kind,
            translate: true,
            pitch: 50.0,
            baseline: 30.0,
            ink: Vec::new(),
            room: [0; 4],
        }
    }

    #[rustfmt::skip]
    const KEYS: [(&str, Option<&str>, bool, &str); 8] = [
        ("en", None, true, "6a0573140a84d15cf4c7a5a9d25bc0b5af8663d7fd638d5a77c2cb6bdc3b9556"),
        ("en", None, false, "fe55c0e5209bf2c1573acb4042d9a965cf7793d6e75b6e0dd4ee681dbb16dede"),
        ("en", Some("Labels of a figure"), true, "480de6f30d90a1576d5e880b0caec135a1909af36f85f00d0280d7035c0b1feb"),
        ("en", Some("Labels of a figure"), false, "91e8db00e76a4769177f958ff479f00a96c3e1a9ca5380c433bed5861fc0c4fa"),
        ("ja", None, true, "2768cc851c14306535a780c8190ae3c7f3c74b4541f3f17f163c07a50e7f9aa9"),
        ("ja", None, false, "2f19feea34d5d035bf03515167f059197640f6c564d130c1bea5511901553d97"),
        ("ja", Some("Labels of a figure"), true, "cd566243720dc6a6e03a8a2c673676835bc91b5e8fa86929ae0be80d28be56ad"),
        ("ja", Some("Labels of a figure"), false, "9f3c485f507adb4ce55ee9a274f022477a35b2004adfb8e67c8040ed26a08970"),
    ];
    #[rustfmt::skip]
    const REQUESTS: [(&str, &str, &str); 2] = [
        ("en", "96236bf72b58e93a2f2dec9f966414c6c309ec7fa9060f313b7e2e2fbc62696c", "909f9e3ddfb24cbfc25fc5b020338b0f087592d6da9df3d8681195bf5618d6de"),
        ("ja", "cc4a88e77a7031ebb7c7fbabac16808779f87ffd15064390d0c4ed2c6e9b630e", "a091364914d48978f9ebfff44560306a9a4f8415cb869de8507a6d745a661019"),
    ];

    /// Both come from the Python core: another request would be another translation, and another key would pay for a page again.
    #[test]
    fn requests_and_keys_are_those_of_the_python_core() {
        let blocks = [
            block(0, Kind::Title, "Model routing"),
            block(3, Kind::Text, "The <b>router</b> is “fast” — ≤ 2 s"),
            block(4, Kind::Label, "テキスト生成AI"),
        ];
        let blocks: Vec<&Block> = blocks.iter().collect();
        let terms: GlossaryRows = vec![("router".into(), "bộ định tuyến".into()), ("テキスト生成AI".into(), "AI tạo sinh".into())];
        let translator = Translator::new(Setup::new(std::sync::Arc::new(|_: &str| Ok(String::new())), None));
        for (lang, hint, is_reviewed, want) in KEYS {
            let context = Context { translator: &translator, source_lang: lang, model: "openai/stub", review_model: is_reviewed.then_some("openai/big") };
            let pages = PageTranslator::new(context, terms.clone(), "none".into(), true);
            assert_eq!(pages.key(&blocks, hint), want, "{lang} {hint:?} {is_reviewed}");
        }
        let hints = ["This is page 1 of 3.".to_owned(), "Title of this page: Model routing".to_owned()];
        for (lang, full, bare) in REQUESTS {
            assert_eq!(sha256_hex(request(&blocks, &terms.iter().collect::<Vec<_>>(), &hints, lang).as_bytes()), full, "{lang}");
            assert_eq!(sha256_hex(request(&blocks, &[], &[], lang).as_bytes()), bare, "{lang}");
        }
    }
}
