//! Searches a book the way the reading assistant does, without a model: for tools/eval/book-retrieval.py, which scores what is found.
//!
//!   cargo run --release --example book_search -- BOOK.pdf OUT_DIR < QUERIES.jsonl
//!
//! Every line of the input is `{"query", "keywords"}`. The index is read from OUT_DIR, or made there. The first line printed is about the
//! index and the search, `{"chunks", "index_s", "k", "per_page", "threshold"}`; then comes one line per query, `{"pages", "top_cosine", "below_threshold", "ms"}`.

use std::io::BufRead;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use tokio::sync::watch;
use twinlex_engine::assist::book::{BookSearch, Query};
use twinlex_engine::book::index::{PER_PAGE, THRESHOLD, TOP_K};
use twinlex_engine::book::{Progress, cache::BookIndexes};
use twinlex_engine::downloads;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(pdf), Some(out_dir)) = (args.next(), args.next()) else { return Err("usage: book_search BOOK.pdf OUT_DIR < QUERIES.jsonl".into()) };
    std::fs::create_dir_all(&out_dir)?;
    let started = Instant::now();
    let progress = watch::channel(Progress::START).0;
    let index = BookIndexes::new(downloads::home()?).get(&pdf, &out_dir, &progress).await?;
    let index_s = started.elapsed().as_secs_f64();
    println!("{}", json!({"chunks": index.chunks.len(), "index_s": index_s, "k": TOP_K, "per_page": PER_PAGE, "threshold": THRESHOLD}));
    for line in std::io::stdin().lock().lines() {
        let asked: Value = serde_json::from_str(&line?)?;
        let keywords = asked["keywords"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let query = Query { text: asked["query"].as_str().unwrap_or_default().to_owned(), keywords };
        let (index, out_dir) = (Arc::clone(&index), out_dir.clone());
        let started = Instant::now();
        let found = tokio::task::spawn_blocking(move || BookSearch::run(&index, &out_dir, &query)).await??;
        let pages: Vec<u32> = found.passages.iter().map(|passage| passage.chunk.page).collect();
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        println!("{}", json!({"pages": pages, "top_cosine": found.top_cosine, "below_threshold": found.below_threshold, "ms": ms}));
    }
    Ok(())
}
