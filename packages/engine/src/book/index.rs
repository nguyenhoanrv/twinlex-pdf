//! An index in memory, and the search over it.
//!
//! The rank by meaning (cosine of the embeddings) and the rank by words (BM25) are added up by reciprocal rank fusion. A best match that is
//! not close only marks the result as uncertain.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use serde_json::Value;

use super::BookError;
use super::bm25::Bm25;
use super::chunks::Chunk;
use super::state::BookState;
use crate::embed_model::{Embedder, Kind};
use crate::text::strip;

/// Passages of an answer.
pub const TOP_K: usize = 8;
pub const PER_PAGE: usize = 2;
const RRF_K: f64 = 60.0;
/// The least cosine of a good best match, for a rewritten query; chosen on the tune split of the measured question set (tools/eval).
pub const THRESHOLD: f32 = 0.867;

/// What `meta.json` says of an index.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub source_sha256: String,
    pub page_count: u32,
    /// Of the translation the index was made from.
    pub book_rev: i64,
    /// Pages without text that were not translated.
    pub skipped_pages: Vec<u32>,
}

/// One vector after another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vectors {
    pub width: usize,
    pub values: Vec<f32>,
}

impl Vectors {
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &[f32]> {
        self.values.chunks_exact(self.width.max(1))
    }

    pub fn row(&self, at: usize) -> &[f32] {
        &self.values[at * self.width..][..self.width]
    }
}

pub struct BookIndex {
    pub meta: Meta,
    pub chunks: Vec<Chunk>,
    /// One per chunk.
    pub vectors: Vectors,
    embedder: Arc<dyn Embedder>,
    lexical: OnceLock<Bm25>,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub chunk: Chunk,
    pub cosine: f32,
}

#[derive(Debug)]
pub struct Found {
    /// The best first. Never empty for an index with passages.
    pub hits: Vec<Hit>,
    pub top_cosine: f32,
    pub below_threshold: bool,
}

/// The place of every score, 0 for the highest.
fn ranks(scores: impl Iterator<Item = f64>) -> Vec<f64> {
    let order = best_first(&scores.collect::<Vec<_>>());
    let mut ranks = vec![0.0; order.len()];
    order.into_iter().enumerate().for_each(|(rank, at)| ranks[at] = rank as f64);
    ranks
}

/// Equal scores keep the order of the book.
fn best_first(scores: &[f64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]));
    order
}

impl BookIndex {
    pub fn new(meta: Meta, chunks: Vec<Chunk>, vectors: Vectors, embedder: Arc<dyn Embedder>) -> Self {
        assert_eq!(chunks.len(), vectors.rows().len(), "one vector per chunk");
        Self { meta, chunks, vectors, embedder, lexical: OnceLock::new() }
    }

    /// The best passages for `query` and `keywords`, both in the language of the book, at most `per_page` of one page. Blocks.
    pub fn search(&self, query: &str, keywords: &[String], count: usize, per_page: usize) -> Result<Found, BookError> {
        if strip(query).is_empty() {
            return Err(BookError::Unusable("câu tìm rỗng".into()));
        }
        let wanted = self.embedder.embed(&[strip(query)], Kind::Query)?.pop().unwrap_or_default();
        let cosine: Vec<f32> = self.vectors.rows().map(|row| row.iter().zip(&wanted).map(|(a, b)| a * b).sum()).collect();
        let lexical = self.lexical.get_or_init(|| Bm25::new(self.chunks.iter().map(|chunk| chunk.text.as_str())));
        let words = std::iter::once(query).chain(keywords.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
        let by_meaning = ranks(cosine.iter().map(|cosine| f64::from(*cosine)));
        let by_words = ranks(lexical.scores(&words).into_iter());
        let fused: Vec<f64> = by_meaning.iter().zip(by_words).map(|(a, b)| 1.0 / (RRF_K + a) + 1.0 / (RRF_K + b)).collect();
        let mut used: HashMap<u32, usize> = HashMap::new();
        let mut hits = Vec::new();
        for at in best_first(&fused) {
            let chunk = &self.chunks[at];
            let used = used.entry(chunk.page).or_default();
            if *used < per_page && hits.len() < count {
                *used += 1;
                hits.push(Hit { chunk: chunk.clone(), cosine: cosine[at] });
            }
        }
        let top_cosine = cosine.iter().copied().reduce(f32::max).unwrap_or(0.0);
        Ok(Found { hits, top_cosine, below_threshold: top_cosine < THRESHOLD })
    }
}

/// A passage found, with the translated paragraph that covers most of it.
#[derive(Clone, Debug)]
pub struct Attached {
    pub chunk: Chunk,
    /// Whether its page is translated. Then a passage may still have no paragraph: the app jumps to the page.
    pub translated: bool,
    pub paragraph_id: Option<String>,
    pub dst_text: Option<String>,
}

pub fn attach_paragraphs(hits: Vec<Hit>, state: &BookState) -> Vec<Attached> {
    let attach = |hit: Hit| {
        let chunk = hit.chunk;
        let translated = state.translated.contains(&chunk.page);
        let common = |area: &[f64; 4]| {
            let side = |from: usize| (chunk.area[from + 2].min(area[from + 2]) - chunk.area[from].max(area[from])).max(0.0);
            side(0) * side(1)
        };
        let mut best = (None, 0.0);
        for paragraph in state.paragraphs.iter().filter(|paragraph| translated && paragraph.page == chunk.page) {
            let area = common(&paragraph.src_box);
            if area > best.1 {
                best = (Some(paragraph), area);
            }
        }
        Attached {
            chunk,
            translated,
            paragraph_id: best.0.map(|paragraph| paragraph.id.clone()),
            dst_text: best.0.map(|paragraph| paragraph.dst_text.clone()),
        }
    };
    hits.into_iter().map(attach).collect()
}

impl Meta {
    /// Nothing when the file is not one this engine can go on from.
    pub fn read(value: &Value) -> Option<Self> {
        let skipped = value.get("skipped_pages").and_then(Value::as_array);
        Some(Self {
            source_sha256: value.get("source_sha256")?.as_str()?.to_owned(),
            page_count: value.get("page_count")?.as_u64()?.try_into().ok()?,
            book_rev: value.get("book_rev")?.as_i64()?,
            skipped_pages: skipped.into_iter().flatten().filter_map(|page| page.as_u64()?.try_into().ok()).collect(),
        })
    }
}
