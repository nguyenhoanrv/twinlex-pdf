//! The documents of the tests, and what a run leaves in the folder of a translation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mupdf::pdf::{InsertPdfOptions, PageSelection, PdfDocument};
use mupdf::shape::{Shape, TextAlign, TextboxOptions};
use mupdf::{Outline, Rect, Size};
use serde_json::{Value, json};
use tempfile::TempDir;
use twinlex_engine::edits::{OVERRIDES_FILE, USER_GLOSSARY_FILE};
use twinlex_engine::glossary::sha256_of;
use twinlex_engine::memory::Memory;
use twinlex_engine::out_dir::{RESULT_FILE, read_map, read_object, source_lang};
use twinlex_engine::pdf_store;

use crate::drawing::PageText;
use crate::server::{Writer, at};

pub const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/golden/fixtures");

/// What the tests know about [`Folder::paper`]: words that the pages hold.
pub const PAGES: usize = 10;
pub const TITLE: &str = "Sparse Routing";
/// On pages 1 and 2, and later.
pub const TERMS: [&str; 2] = ["router", "translation model"];
/// On pages 3 and 4 only.
pub const LATE_TERM: &str = "tokenizer";
pub const ALL_TERMS: [&str; 3] = [TERMS[0], TERMS[1], LATE_TERM];

/// The heading and the subject of pages 3 to 10. The subject stands in every sentence, so no two paragraphs are the same.
const SUBJECTS: [(&str, &str); 8] = [
    ("7 Tokenizer Choices", "the subword tokenizer"),
    ("8 Tokenizer Errors", "a tokenizer trained on reports"),
    ("9 Caption Handling", "the caption detector"),
    ("10 Table Cells", "the table cell merger"),
    ("11 Reading Order", "the reading order model"),
    ("12 Footnotes", "the footnote linker"),
    ("13 Cost Accounting", "the cost tracker"),
    ("14 Future Directions", "the review pass"),
];
const SENTENCES: [&str; 10] = [
    "In our setting {} has to cope with long reports whose pages mix running text, short labels and dense lists.",
    "We describe how {} behaves when the router sends it blocks that were cut across a column break.",
    "A careful reading of the failures shows that {} rarely breaks on clean text but struggles with noisy scans.",
    "The authors of the reports never expected their documents to be translated, so {} sees many odd layouts.",
    "When the translation model receives the output of {}, small mistakes early on grow into wrong sentences.",
    "We therefore keep {} simple and let a second pass correct the few cases that it cannot handle alone.",
    "Readers of the translated pages mostly notice the places where {} merged two blocks that belong apart.",
    "Compared with a hand written rule set, {} needs less upkeep and adapts to new publishers without help.",
    "Each decision of {} is logged, so that a reviewer can later see why a block ended up where it did.",
    "Most of the remaining errors of {} come from pages where the original layout was already ambiguous.",
];

/// Does not keep the file open: tests start engines all the time, and on Windows each would hold the files open here until it ends.
pub fn open(path: &Path) -> PdfDocument {
    pdf_store::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

/// Puts some pages of another document (0-based) at the end.
pub fn add_pages(document: &mut PdfDocument, from: &PdfDocument, pages: impl Into<PageSelection>) {
    document.insert_pdf(from, InsertPdfOptions { source_pages: pages.into(), ..InsertPdfOptions::default() }).unwrap();
}

/// A paper of ten pages: the two of `text.pdf`, with a title, two columns and formulas, then pages of prose.
fn paper() -> PdfDocument {
    let mut document = pdf_store::new();
    add_pages(&mut document, &open(&Path::new(FIXTURES).join("text.pdf")), 0..2);
    let entry = |title: &str, page| Outline { title: title.into(), uri: None, dest: Some(at(page)), down: Vec::new() };
    let mut outlines = vec![entry("Sparse Routing for Efficient Document Translation", 0), entry("4 Discussion", 1)];
    for (index, (heading, subject)) in SUBJECTS.iter().enumerate() {
        document.new_page(Size::new(612.0, 792.0)).unwrap();
        let mut page = document.load_pdf_page(2 + index as i32).unwrap();
        let mut shape = Shape::new(&mut page).unwrap();
        let mut put = |y: f32, height: f32, text: &str, fontname: &str, fontsize, align| {
            let options = TextboxOptions { fontname: fontname.into(), fontsize, align, ..TextboxOptions::default() };
            let left = shape.insert_textbox(Rect::new(72.0, y, 540.0, y + height), text, &options).unwrap();
            assert!(left >= 0.0, "the text does not fit on page {}", index + 3);
            y + height - left
        };
        put(72.0, 24.0, heading, "tibo", 12.0, TextAlign::Left);
        let mut y = 104.0;
        for paragraph in 0..5 {
            let sentences = (0..3).map(|k| SENTENCES[(index + paragraph * 3 + k) % SENTENCES.len()].replace("{}", subject));
            let text = sentences.collect::<Vec<_>>().join(" ");
            y = put(y, 120.0, &(text[..1].to_uppercase() + &text[1..]), "tiro", 10.0, TextAlign::Justify) + 12.0;
        }
        shape.commit(&mut document, true).unwrap();
        outlines.push(entry(heading, 2 + index as u32));
    }
    document.set_outlines(&outlines).unwrap();
    document
}

/// A contents page whose chapter numbers belong to the titles.
pub fn contents_with_joined_numbers() -> PdfDocument {
    const ENTRIES: [(&str, &str, &str); 11] = [
        ("1", "Introduction", "1"),
        ("1.1", "A History", "2"),
        ("1.2", "Optimization Process", "4"),
        ("1.3", "Mathematical Formulation", "5"),
        ("1.4", "Applications", "7"),
        ("1.5", "Minima", "10"),
        ("1.6", "Optimality Conditions", "10"),
        ("1.7", "Overview", "14"),
        ("2", "Derivatives and Gradients", "23"),
        ("2.1", "Derivatives", "23"),
        ("2.2", "Derivatives in Multiple Dimensions", "25"),
    ];
    let mut writer = Writer::new(1, Size::new(576.0, 648.0));
    writer.text(60.0, 100.0, "Contents", "tiit", 20.0);
    writer.text(60.0, 40.0, "x", "tiro", 8.0);
    writer.text(75.0, 40.0, "contents", "tiro", 8.0);
    for (row, (number, title, page)) in ENTRIES.into_iter().enumerate() {
        let y = 160.0 + 15.0 * row as f32;
        let end = if number.contains('.') {
            writer.text(80.0, y, number, "tiro", 9.0);
            writer.text(115.0, y, title, "tiro", 9.0)
        } else {
            let x = 63.0 + writer.width(number, "tiro", 10.0);
            writer.text(x, y, &format!("{number} {title}"), "tiit", 10.0);
            x + writer.width(title, "tiit", 10.0)
        };
        writer.text(end + 18.0, y, page, "tiro", if number.contains('.') { 9.0 } else { 10.0 });
    }
    writer.document
}

/// A document, and the folder its translation goes to.
pub struct Folder {
    /// Holds both, and is deleted in the end.
    pub dir: TempDir,
    pub pdf: PathBuf,
    pub out: PathBuf,
}

impl Folder {
    pub fn of(name: &str, document: &PdfDocument) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join(format!("{name}.pdf"));
        document.save(pdf.to_str().unwrap()).unwrap();
        let out = dir.path().join(format!("{name}-vi"));
        Self { dir, pdf, out }
    }

    pub fn paper() -> Self {
        Self::of("paper", &paper())
    }

    pub fn fixture(name: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (pdf, out) = (dir.path().join(format!("{name}.pdf")), dir.path().join(format!("{name}-vi")));
        std::fs::copy(Path::new(FIXTURES).join(format!("{name}.pdf")), &pdf).unwrap();
        Self { dir, pdf, out }
    }

    pub fn beside(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.beside(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    pub fn results(&self) -> Results {
        Results::of(&self.out, &self.pdf)
    }
}

/// The folder of a translation.
#[derive(Clone)]
pub struct Results {
    pub out: PathBuf,
    stem: String,
}

impl Results {
    pub fn of(out: &Path, pdf: &Path) -> Self {
        Self { out: out.to_owned(), stem: pdf.file_stem().unwrap().to_str().unwrap().to_owned() }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.out.join(name)
    }

    /// `glossary.csv`, `glossary.report.json` and so on, which carry the name of the document.
    pub fn named(&self, kind: &str) -> PathBuf {
        self.path(&format!("{}.{kind}", self.stem))
    }

    pub fn translated(&self) -> PathBuf {
        self.named("vi.mono.pdf")
    }

    /// The table of terms that pass 0 made.
    pub fn glossary(&self) -> String {
        std::fs::read_to_string(self.named("glossary.csv")).unwrap()
    }

    /// Null when there is no such file.
    pub fn json(&self, name: &str) -> Value {
        read_object(&self.path(name)).map_or(Value::Null, Value::Object)
    }

    pub fn result(&self) -> Value {
        self.json(RESULT_FILE)
    }

    pub fn lines(&self, name: &str) -> Vec<Value> {
        let text = std::fs::read_to_string(self.path(name)).unwrap_or_default();
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// The runs that were recorded, the last one at the end.
    pub fn runs(&self) -> Vec<Value> {
        self.lines("runs.jsonl")
    }

    pub fn records(&self) -> Vec<Value> {
        read_map(&self.out).expect("a paragraph map")["paragraphs"].as_array().unwrap().clone()
    }

    pub fn memory(&self) -> Memory {
        let mut memory = Memory::new(Some(self.path("translations.json")), source_lang(&self.out));
        assert!(memory.load(None), "translations.json can be read");
        memory
    }

    /// Every translation with the key of its source.
    pub fn remembered(&self) -> BTreeMap<String, (String, String)> {
        items(&self.json("translations.json"))
    }

    /// The translations an unfinished run has paid for.
    pub fn unfinished(&self) -> BTreeMap<String, (String, String)> {
        items(&self.json(".resume.json"))
    }

    /// The text of every page of the translated PDF.
    pub fn pages(&self) -> Vec<String> {
        pages_of(&self.translated())
    }

    pub fn text(&self) -> String {
        self.pages().join("\n")
    }

    /// The hash of every file that belongs to the translation: not the log, and not what a run that failed leaves on purpose.
    pub fn files(&self) -> BTreeMap<String, String> {
        const OF_A_RUN: [&str; 4] = ["run.log", "last-run.json", "runs.jsonl", ".resume.json"];
        let files = self.names().into_iter().filter(|name| !OF_A_RUN.contains(&name.as_str()) && self.path(name).is_file());
        files.map(|name| (name.clone(), sha256_of(&self.path(&name)).unwrap())).collect()
    }

    pub fn names(&self) -> BTreeSet<String> {
        names_in(&self.out)
    }

    /// No temporary file or folder is left, in this folder or beside it.
    pub fn assert_tidy(&self) {
        let beside = names_in(self.out.parent().unwrap()).into_iter().filter(|name| name.starts_with('.'));
        let inside = self.names().into_iter().filter(|name| name.starts_with('.') && name != ".resume.json");
        let left: Vec<String> = beside.chain(inside).collect();
        assert!(left.is_empty(), "left behind: {left:?}");
    }

    /// Writes the changes the reader made by hand: records, each with its new translation.
    pub fn edit(&self, changes: &[(&Value, &str)]) {
        let item = |(record, translation): &(&Value, &str)| {
            let change = json!({"source_key": record["source_key"], "src_text": record["src_text"], "translation": translation});
            (record["id"].as_str().unwrap().to_owned(), change)
        };
        self.write_edits(changes.iter().map(item).collect());
    }

    pub fn write_edits(&self, items: serde_json::Map<String, Value>) {
        std::fs::write(self.path(OVERRIDES_FILE), json!({"version": 1, "items": items}).to_string()).unwrap();
    }

    pub fn edit_terms(&self, terms: &[(&str, &str)]) {
        let rows: String = terms.iter().map(|(source, target)| format!("{source},{target},vi\n")).collect();
        std::fs::write(self.path(USER_GLOSSARY_FILE), format!("source,target,tgt_lng\n{rows}")).unwrap();
    }

    /// A long translated paragraph of a page, without a formula: an edit of it passes every check.
    pub fn paragraph(&self, page: u64) -> Value {
        let is_plain = |record: &Value| {
            let source = record["src_raw"].as_str().unwrap();
            let translated = record["dst_raw"].as_str().unwrap().starts_with("[VI]");
            record["page"] == page && record["kind"] == "body" && source.len() > 150 && !source.contains(['{', '<']) && translated
        };
        self.records().into_iter().find(is_plain).expect("a plain paragraph")
    }
}

/// The translation of a record with another mark before it.
pub fn marked(record: &Value, mark: &str) -> String {
    record["dst_raw"].as_str().unwrap().replacen("[VI]", mark, 1)
}

fn items(file: &Value) -> BTreeMap<String, (String, String)> {
    let text = |item: &Value, key: &str| item[key].as_str().unwrap().to_owned();
    let items = file["items"].as_object().into_iter().flatten();
    items.map(|(key, item)| (key.clone(), (text(item, "src"), text(item, "out")))).collect()
}

pub fn names_in(folder: &Path) -> BTreeSet<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.file_name().into_string().unwrap()).collect()
}

pub fn pages_of(pdf: &Path) -> Vec<String> {
    let text = |page: mupdf::Page| PageText::read(&page).unwrap().lines.iter().map(|line| line.text()).collect::<Vec<_>>().join("\n");
    open(pdf).into_iter().map(|page| text(page.unwrap())).collect()
}
