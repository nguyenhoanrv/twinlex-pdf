//! A stand-in for the embedding model, and books whose text and its places are known.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mupdf::Font;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::book::bm25::words;
use crate::book::store;
use crate::embed_model::{EmbedError, Embedder, Kind};
use crate::json::round;
use crate::out_dir::{RESULT_FILE, read_map};
use crate::pages::covered;
use crate::paragraphs;

const WIDTH: u64 = 512;

type OnBatch = Box<dyn Fn(usize) + Send + Sync>;

/// A bag of hashed words as a vector of length 1: the same texts score 1, and texts without a common word 0.
#[derive(Default)]
pub struct FakeEmbedder {
    model: Option<&'static str>,
    batches: Mutex<Vec<usize>>,
    /// Runs after each batch of passages, with its number from 1: it can count batches, or hold a build.
    on_batch: Option<OnBatch>,
}

impl FakeEmbedder {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    pub fn of_model(model: &'static str) -> Arc<Self> {
        Arc::new(Self { model: Some(model), ..Self::default() })
    }

    pub fn with(on_batch: impl Fn(usize) + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { on_batch: Some(Box::new(on_batch)), ..Self::default() })
    }

    pub fn batches(&self) -> usize {
        self.batches.lock().unwrap().len()
    }

    /// How many passages were embedded.
    pub fn embedded(&self) -> usize {
        self.batches.lock().unwrap().iter().sum()
    }
}

impl Embedder for FakeEmbedder {
    fn model_id(&self) -> &str {
        self.model.unwrap_or("fake-v1")
    }

    fn width(&self) -> usize {
        WIDTH as usize
    }

    fn embed(&self, texts: &[&str], kind: Kind) -> Result<Vec<Vec<f32>>, EmbedError> {
        if kind == Kind::Passage {
            let count = {
                let mut batches = self.batches.lock().unwrap();
                batches.push(texts.len());
                batches.len()
            };
            self.on_batch.iter().for_each(|on_batch| on_batch(count));
        }
        let vector = |text: &&str| {
            let mut vector = vec![0_f32; WIDTH as usize];
            for word in words(text) {
                let hash = u64::from_be_bytes(Sha256::digest(word.as_bytes())[..8].try_into().unwrap());
                vector[(hash % WIDTH) as usize] += 1.0;
            }
            let length = vector.iter().map(|value| value * value).sum::<f32>().sqrt().max(1e-12);
            vector.iter().map(|value| value / length).collect()
        };
        Ok(texts.iter().map(vector).collect())
    }
}

/// A page of a PDF made here: its CropBox, its rotation, and its blocks of text at (x, first baseline) in the coordinates of the PDF.
pub struct Page {
    pub crop: [f64; 4],
    pub rotate: i32,
    pub blocks: Vec<(f64, f64, String)>,
}

const SIZE: f64 = 9.0;
const LEADING: f64 = 11.0;

fn lines(text: &str) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().unwrap();
        match line.len() + word.len() {
            0..48 if !line.is_empty() => *line += &format!(" {word}"),
            _ if line.is_empty() => *line += word,
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// About the box of a block: what rises above the first baseline, and what hangs below the last.
pub fn block_box(x: f64, y: f64, text: &str) -> [f64; 4] {
    let font = Font::new("Helvetica").unwrap();
    let advance = |c: char| f64::from(font.advance_glyph(font.encode_character(c as i32).unwrap()).unwrap()) * SIZE;
    let lines = lines(text);
    let width = lines.iter().map(|line| line.chars().map(advance).sum()).fold(0.0, f64::max);
    [x, y - LEADING * (lines.len() - 1) as f64 - 3.0, x + width, y + 9.0]
}

/// A box of the PDF (from the bottom left, in points) as `paragraphs.json` has it, as the Python core's `parmap.normalize_box` does it.
pub fn normalize([x0, y0, x1, y1]: [f64; 4], crop: [f64; 4]) -> [f64; 4] {
    let (width, height) = (crop[2] - crop[0], crop[3] - crop[1]);
    let share = |value: f64| round(value.clamp(0.0, 1.0), 5);
    [share((x0 - crop[0]) / width), share((crop[3] - y1) / height), share((x1 - crop[0]) / width), share((crop[3] - y0) / height)]
}

/// Every page has a MediaBox of 600 x 800.
pub fn write_pdf(path: &Path, pages: &[Page]) {
    let mut objects = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_owned()];
    let kids: Vec<String> = (0..pages.len()).map(|at| format!("{} 0 R", 4 + 2 * at)).collect();
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), pages.len()));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    for (at, Page { crop: [x0, y0, x1, y1], rotate, blocks }) in pages.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /CropBox [{x0} {y0} {x1} {y1}] /Rotate {rotate} \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            5 + 2 * at
        ));
        let block = |(x, y, text): &(f64, f64, String)| {
            let body: Vec<String> = lines(text).iter().map(|line| format!("({line})")).collect();
            format!("BT /F1 {SIZE} Tf {LEADING} TL {x} {y} Td {} Tj ET", body.join(" Tj T* "))
        };
        let content = blocks.iter().map(block).collect::<Vec<_>>().join("\n");
        objects.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
    }
    let (mut file, mut places) = (String::from("%PDF-1.4\n"), String::new());
    for (at, object) in objects.iter().enumerate() {
        places += &format!("{:010} 00000 n \n", file.len());
        file += &format!("{} 0 obj\n{object}\nendobj\n", at + 1);
    }
    let (start, count) = (file.len(), objects.len() + 1);
    file += &format!("xref\n0 {count}\n0000000000 65535 f \n{places}trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n");
    fs::write(path, file).unwrap();
}

/// What each paragraph of the five-page book is about.
fn topic(key: &str) -> &'static str {
    match key {
        "p1a" => "The rate limiter uses a token bucket refilled every second so bursts are absorbed while the average request rate stays bounded",
        "p1b" => "Garbage collection pauses grow with the heap size so the service keeps young generations small and tunes the survivor ratio",
        "p2a" => "Rotated page about consistent hashing where each node owns several virtual points on the ring to spread keys evenly",
        "p2b" => "Rotated page about write ahead logging where every change is appended before the data pages are flushed to disk",
        "p3" => "Scanned page about bloom filters that answer membership queries with false positives but never false negatives at all",
        "p4" => "Untranslated scanned page about quorum reads which only an OCR pass could ever reveal to the index",
        "p5" => "Untranslated text page about circuit breakers that open after repeated failures and probe the dependency again later",
        _ => panic!("no paragraph {key}"),
    }
}

/// The text of a paragraph; long enough to be a passage of its own.
pub fn text_of(key: &str) -> String {
    format!("{0}. {0}.", topic(key))
}

pub const WHOLE: [f64; 4] = [0.0, 0.0, 600.0, 800.0];
/// A page turned by 90 degrees, whose CropBox does not begin at the origin.
const AWAY: [f64; 4] = [50.0, 60.0, 550.0, 760.0];
pub const SCAN_BOX: [f64; 4] = [0.1, 0.1, 0.9, 0.3];

type Layout = ([f64; 4], i32, &'static [(f64, f64, &'static str)]);

/// CropBox, rotation and paragraphs of every page; those of pages 3 and 4, which are scans, are not in the PDF.
pub const LAYOUT: [Layout; 5] = [
    (WHOLE, 0, &[(60.0, 720.0, "p1a"), (60.0, 420.0, "p1b")]),
    (AWAY, 90, &[(100.0, 700.0, "p2a"), (100.0, 300.0, "p2b")]),
    (WHOLE, 0, &[]),
    (WHOLE, 0, &[]),
    (WHOLE, 0, &[(60.0, 700.0, "p5")]),
];

/// The five-page book and the folder of its translation.
pub struct Book {
    folder: tempfile::TempDir,
    pub pdf: PathBuf,
    pub out: PathBuf,
}

impl Book {
    pub fn new(translated: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (pdf, out) = (folder.path().join("book.pdf"), folder.path().join("book-vi"));
        let pages = LAYOUT.map(|(crop, rotate, blocks)| Page {
            crop,
            rotate,
            blocks: blocks.iter().map(|(x, y, key)| (*x, *y, text_of(key))).collect(),
        });
        write_pdf(&pdf, &pages);
        fs::create_dir(&out).unwrap();
        let book = Self { folder, pdf, out };
        book.translate(translated, 1);
        book
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Writes the files of a translation of the pages `translated`.
    pub fn translate(&self, translated: &str, rev: i64) {
        let mut paragraphs = Vec::new();
        for at in covered(Some(translated), LAYOUT.len()).unwrap() {
            let (page, (crop, _, blocks)) = (at + 1, &LAYOUT[at]);
            let mut add = |key: &str, src_box| {
                let (text, place) = (text_of(key), paragraphs.len());
                paragraphs.push(json!({
                    "id": format!("p{page}-{place:02}-{key}"), "page": page, "kind": "body", "src_box": src_box,
                    "src_text": text, "dst_text": format!("[VI] {key}"),
                }));
            };
            blocks.iter().for_each(|(x, y, key)| add(key, normalize(block_box(*x, *y, &text_of(key)), *crop)));
            if [3, 4].contains(&page) {
                add(&format!("p{page}"), SCAN_BOX); // what was read from the scan when it was translated
            }
        }
        self.write(paragraphs::FILE_NAME, &json!({"version": 1, "book_rev": rev, "paragraphs": paragraphs}));
        let result = json!({"status": "ok", "pages": translated, "total_pages": 5, "book_rev": rev, "source_sha256": self.sha256()});
        self.write(RESULT_FILE, &result);
    }

    pub fn write(&self, name: &str, content: &Value) {
        fs::write(self.out.join(name), content.to_string()).unwrap();
    }

    pub fn sha256(&self) -> String {
        Sha256::digest(fs::read(&self.pdf).unwrap()).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn paragraph_id(&self, key: &str) -> String {
        let map = read_map(&self.out).unwrap();
        let found = map["paragraphs"].as_array().unwrap().iter().find(|paragraph| paragraph["src_text"] == text_of(key)).unwrap();
        found["id"].as_str().unwrap().to_owned()
    }

    /// The name of the current version of the index; nothing when none was finished.
    pub fn version(&self) -> Option<String> {
        let pointer = fs::read(self.out.join(store::FOLDER).join(store::POINTER)).ok()?;
        Some(serde_json::from_slice::<HashMap<String, Value>>(&pointer).unwrap()["dir"].as_str().unwrap().to_owned())
    }

    /// The folders in the folder of the index.
    pub fn versions(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.out.join(store::FOLDER)) else { return Vec::new() };
        let folders = entries.map(Result::unwrap).filter(|entry| entry.file_type().unwrap().is_dir());
        folders.map(|entry| entry.file_name().into_string().unwrap()).collect()
    }
}
