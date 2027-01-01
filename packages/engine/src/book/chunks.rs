//! Cuts a book into passages.
//!
//! They come from the text of the original PDF: short blocks are merged, long ones cut at the end of a sentence. A page without text (a scan)
//! uses the source text that was read from it when it was translated; until then it is left out, and added after its translation.

use std::path::Path;

use mupdf::pdf::PdfDocument;

use super::BookError;
use super::state::{BookState, Box4, Paragraph};
use crate::file_errors::open_pdf;
use crate::json::round;
use crate::redact::log;
use crate::text::{one_line, strip};
use crate::text_blocks;

const MIN_CHARS: usize = 200;
pub const MAX_CHARS: usize = 1400;
const MAX_PAGES: i32 = 5000;
const MAX_CHUNKS: usize = 50_000;

/// Where the text of a passage is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The text layer.
    Pdf,
    /// The source text of a translated page of a scan.
    Ocr,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Ocr => "ocr",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub id: String,
    /// From 1.
    pub page: u32,
    /// Around every block the passage has text from.
    pub area: Box4,
    pub text: String,
    pub source: Source,
}

/// Cuts a long text before [`MAX_CHARS`], at the end of a sentence when there is one in the second half.
fn cut(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let piece = |range: &[char]| strip(&range.iter().collect::<String>()).to_owned();
    let (mut pieces, mut start) = (Vec::new(), 0);
    while chars.len() - start > MAX_CHARS {
        let window = &chars[start + MAX_CHARS / 2..start + MAX_CHARS];
        let sentence = window.windows(2).rposition(|pair| pair == ['.', ' ']).map(|at| start + MAX_CHARS / 2 + at + 1);
        let end = sentence.unwrap_or(start + MAX_CHARS);
        pieces.push(piece(&chars[start..end]));
        start = end;
    }
    let tail = piece(&chars[start..]);
    if !tail.is_empty() {
        pieces.push(tail);
    }
    pieces
}

/// The passages of one page from its pieces of text, in reading order.
pub fn of_page(page: u32, pieces: impl IntoIterator<Item = (String, Box4)>, source: Source) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let mut flush = |text: &str, area: Box4| {
        for text in cut(text) {
            chunks.push(Chunk { id: format!("c{page}-{}", chunks.len() + 1), page, area, text, source });
        }
    };
    let mut pending: Option<(String, Box4)> = None;
    for (raw, area) in pieces {
        let text = one_line(&raw);
        if text.is_empty() {
            continue;
        }
        let (text, area) = match pending.take() {
            Some((before, a)) => (format!("{before} {text}"), union(a, area)),
            None => (text, area),
        };
        if text.chars().count() >= MIN_CHARS {
            flush(&text, area);
        } else {
            pending = Some((text, area));
        }
    }
    if let Some((text, area)) = pending {
        flush(&text, area);
    }
    chunks
}

fn union(a: Box4, b: Box4) -> Box4 {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The passages of a scanned page, from its translated paragraphs.
pub fn of_scan(page: u32, paragraphs: &[Paragraph]) -> Vec<Chunk> {
    // An id is `p<page>-<place on the page>-<hash>`.
    let place = |paragraph: &&Paragraph| paragraph.id.split('-').nth(1).and_then(|place| place.trim().parse::<i64>().ok()).unwrap_or(0);
    let mut rows: Vec<&Paragraph> = paragraphs.iter().filter(|paragraph| paragraph.page == page).collect();
    rows.sort_by_key(place);
    of_page(page, rows.into_iter().map(|row| (row.src_text.clone(), row.src_box)), Source::Ocr)
}

pub fn check_count(count: usize) -> Result<(), BookError> {
    if count > MAX_CHUNKS {
        return Err(BookError::Unusable(format!("sách quá dài cho tìm kiếm cả sách (hơn {MAX_CHUNKS} đoạn)")));
    }
    Ok(())
}

#[derive(Debug)]
pub struct Extracted {
    pub chunks: Vec<Chunk>,
    /// Pages without text, or that cannot be read, which are not translated yet.
    pub skipped: Vec<u32>,
    pub page_count: u32,
}

pub fn extract(pdf: &Path, state: &BookState) -> Result<Extracted, BookError> {
    let refused = |reason: &dyn std::fmt::Display| BookError::Unusable(format!("Không mở được file PDF gốc {}: {reason}", pdf.display()));
    // MuPDF names neither case in words a reader knows.
    std::fs::File::open(pdf).map_err(|e| refused(&e))?;
    let document = open_pdf(pdf).map_err(|e| refused(&e))?;
    if document.needs_password().map_err(|e| refused(&e))? {
        return Err(refused(&"file có mật khẩu"));
    }
    let count = document.page_count().map_err(|e| refused(&e))?;
    if count > MAX_PAGES {
        return Err(BookError::Unusable(format!("sách có {count} trang, quá giới hạn {MAX_PAGES} trang của tìm kiếm cả sách")));
    }
    let (mut chunks, mut skipped, mut unreadable) = (Vec::new(), Vec::new(), Vec::new());
    for index in 0..count {
        let number = index.unsigned_abs() + 1;
        let pieces = text_pieces(&document, index).unwrap_or_else(|e| {
            log(format!("bỏ qua trang {number} của sách, không đọc được: {e}"));
            unreadable.push(e);
            Vec::new()
        });
        let mut found = of_page(number, pieces, Source::Pdf);
        if found.is_empty() && state.translated.contains(&number) {
            found = of_scan(number, &state.paragraphs);
        }
        if found.is_empty() {
            skipped.push(number);
        }
        chunks.append(&mut found);
        check_count(chunks.len())?;
    }
    if let Some(e) = unreadable.first().filter(|_| chunks.is_empty() && unreadable.len() == count as usize) {
        return Err(refused(e));
    }
    Ok(Extracted { chunks, skipped, page_count: count.unsigned_abs() })
}

fn text_pieces(document: &PdfDocument, index: i32) -> Result<Vec<(String, Box4)>, mupdf::Error> {
    let page = text_blocks::read(&mut document.load_pdf_page(index)?)?;
    let (width, height) = (f64::from(page.width), f64::from(page.height));
    if width <= 0.0 || height <= 0.0 {
        return Ok(Vec::new());
    }
    let share = |value: f32, whole: f64| round((f64::from(value) / whole).clamp(0.0, 1.0), 5);
    let area = |b: mupdf::Rect| [share(b.x0, width), share(b.y0, height), share(b.x1, width), share(b.y1, height)];
    Ok(page.blocks.into_iter().map(|block| (block.text, area(block.bounds))).collect())
}
