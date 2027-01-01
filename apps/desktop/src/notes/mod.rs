//! Highlights and notes of a translation, kept in its `notes.json`.

pub mod anchor;
pub mod sentences;
pub mod text;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use desktop_core::contracts::notes::{Box4, NotesFile};
pub use desktop_core::contracts::notes::{Highlight, HighlightColor};
use desktop_core::recents::now_iso;
use gpui_kit::{Context, SharedString};

use crate::reader::Side;
use crate::reader::geometry::{PageBox, contains};
use crate::state::AppState;

/// Most highlights of a document, and the most of one highlight that is kept. The core leaves out more than this many boxes too.
const MOST: usize = 5000;
const MOST_BOXES: usize = 500;
pub const LONGEST_NOTE: usize = 20_000;
const LONGEST_TEXT: usize = 4000;
/// The backend refuses a file over 8 MB.
const LARGEST_FILE: usize = 7 * 1024 * 1024;

pub const COLORS: [HighlightColor; 4] = [HighlightColor::Yellow, HighlightColor::Blue, HighlightColor::Red, HighlightColor::Green];

pub trait ColorLabel {
    fn name(self) -> &'static str;
    /// What the colour stands for.
    fn meaning(self) -> &'static str;
}

impl ColorLabel for HighlightColor {
    fn name(self) -> &'static str {
        match self {
            Self::Yellow => "vàng",
            Self::Blue => "xanh dương",
            Self::Red => "đỏ",
            Self::Green => "xanh lá",
        }
    }

    fn meaning(self) -> &'static str {
        match self {
            Self::Yellow => "Ý chính",
            Self::Blue => "Cần xem lại",
            Self::Red => "Dịch sai",
            Self::Green => "Ghi nhớ",
        }
    }
}

/// The file counts pages from 1, the reader from 0.
pub fn page_of(highlight: &Highlight) -> usize {
    (highlight.page as usize).saturating_sub(1)
}

/// On the displayed page.
pub fn boxes_of(highlight: &Highlight) -> Vec<PageBox> {
    highlight.rects.iter().map(|b| b.0.map(|v| v as f32)).collect()
}

fn to_file(boxes: &[PageBox]) -> Vec<Box4> {
    boxes.iter().take(MOST_BOXES).map(|b| Box4(b.map(|v| f64::from(v.clamp(0.0, 1.0))))).collect()
}

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// A highlight that is not in the list yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub side: Side,
    /// From 0.
    pub page: usize,
    pub boxes: Vec<PageBox>,
    pub text: String,
    pub color: HighlightColor,
    /// Empty outside every paragraph.
    pub paragraph: String,
    /// Where `text` starts in the paragraph, -1 when unknown.
    pub offset: i64,
    pub note: Option<String>,
}

impl Draft {
    fn into_highlight(self) -> Highlight {
        static MADE: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros();
        Highlight {
            id: format!("h{now:x}-{:x}", MADE.fetch_add(1, Ordering::Relaxed)),
            paragraph_id: self.paragraph,
            side: self.side.into(),
            page: self.page as u32 + 1,
            color: self.color,
            rects: to_file(&self.boxes),
            text: cut(&text::clean(&self.text), LONGEST_TEXT),
            offset: self.offset,
            note: self.note.as_deref().and_then(clean_note),
            needs_review: None,
            created_at: now_iso(),
        }
    }
}

fn clean_note(note: &str) -> Option<String> {
    let note = note.trim();
    (!note.is_empty()).then(|| cut(note, LONGEST_NOTE))
}

/// Marking the same words twice makes one highlight.
fn same_place(a: &Highlight, b: &Highlight) -> bool {
    if (a.side, a.page, &a.paragraph_id, &a.text) != (b.side, b.page, &b.paragraph_id, &b.text) {
        return false;
    }
    if a.offset >= 0 || b.offset >= 0 {
        return a.offset == b.offset;
    }
    let first = |h: &Highlight| h.rects.first().map(|b| b.0);
    first(a).zip(first(b)).is_some_and(|(a, b)| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.002))
}

/// By page, then from top to bottom, then by age.
pub fn in_reading_order<'a>(highlights: impl IntoIterator<Item = &'a Highlight>) -> Vec<&'a Highlight> {
    let top = |h: &Highlight| h.rects.iter().map(|b| b.0[1]).fold(f64::INFINITY, f64::min);
    let mut sorted: Vec<_> = highlights.into_iter().collect();
    sorted.sort_by(|a, b| a.page.cmp(&b.page).then(top(a).total_cmp(&top(b))).then_with(|| a.created_at.cmp(&b.created_at)));
    sorted
}

/// The file may have been changed by hand.
fn usable(file: NotesFile) -> Vec<Highlight> {
    let mut seen = std::collections::HashSet::new();
    let known = |h: &Highlight| h.page > 0 && !h.id.is_empty();
    let mut highlights: Vec<Highlight> = file.highlights.into_iter().filter(|h| known(h) && seen.insert(h.id.clone())).collect();
    for h in &mut highlights {
        h.rects.retain(|b| b.0.iter().all(|v| v.is_finite()));
        h.rects.truncate(MOST_BOXES);
        h.rects.iter_mut().for_each(|b| *b = Box4(b.0.map(|v| v.clamp(0.0, 1.0))));
        h.note = h.note.take().filter(|note| !note.is_empty());
    }
    highlights
}

pub fn file(highlights: Vec<Highlight>) -> NotesFile {
    NotesFile { version: 2, highlights }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Loading,
    Ready,
    /// The file is there but cannot be read. Nothing is written, so that it can still be rescued.
    Broken(SharedString),
}

/// A removed highlight and where it stood, to bring it back.
#[derive(Clone, Debug)]
pub struct Removed {
    highlight: Highlight,
    index: usize,
}

/// The highlights of one translation. Every change is written at once.
pub struct Notes {
    out_dir: String,
    status: Status,
    items: Vec<Highlight>,
}

impl Notes {
    pub fn open(out_dir: &str, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let (backend, dir) = (state.read(cx).backend().clone(), out_dir.to_owned());
        let loading = state.read(cx).run_after_saves(async move { backend.load_notes(dir).await });
        cx.spawn(async move |this, cx| {
            let loaded = loading.await;
            let _ = this.update(cx, |this, cx| this.loaded(loaded.map(|file| file.0), cx));
        })
        .detach();
        Self { out_dir: out_dir.into(), status: Status::Loading, items: Vec::new() }
    }

    fn loaded(&mut self, file: Result<NotesFile, String>, cx: &mut Context<Self>) {
        match file {
            Ok(file) => {
                // What was marked while the file was being read comes after what is in it.
                let early = std::mem::replace(&mut self.items, usable(file));
                self.status = Status::Ready;
                if !early.is_empty() {
                    self.items.extend(early);
                    self.save(cx);
                }
            }
            Err(why) => {
                self.items.clear();
                self.status = Status::Broken(why.into());
            }
        }
        cx.notify();
    }

    pub fn out_dir(&self) -> &str {
        &self.out_dir
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn items(&self) -> &[Highlight] {
        &self.items
    }

    pub fn get(&self, id: &str) -> Option<&Highlight> {
        self.items.iter().find(|h| h.id == id)
    }

    /// The highlight at a point of a displayed page. The newest one is on top.
    pub fn hit(&self, side: Side, page: usize, x: f32, y: f32) -> Option<&Highlight> {
        self.items.iter().rev().find(|h| Side::from(h.side) == side && page_of(h) == page && boxes_of(h).iter().any(|b| contains(*b, x, y, 0.0)))
    }

    /// The highlight that marks the whole of a paragraph, on either side; one with a note comes first. `length` gives the letters of the
    /// paragraph on a side.
    pub fn of_paragraph(&self, paragraph: &str, length: impl Fn(Side) -> usize) -> Option<&Highlight> {
        let whole = |h: &&Highlight| h.paragraph_id == paragraph && h.text.chars().count() * 5 >= length(h.side.into()) * 4;
        let mut found = self.items.iter().filter(whole);
        let first = found.next()?;
        if first.note.is_some() { Some(first) } else { found.find(|h| h.note.is_some()).or(Some(first)) }
    }

    fn writable(&self) -> Result<(), SharedString> {
        match &self.status {
            Status::Broken(why) => Err(why.clone()),
            _ => Ok(()),
        }
    }

    fn save(&self, cx: &mut Context<Self>) {
        if self.status != Status::Ready {
            return;
        }
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let (dir, highlights) = (self.out_dir.clone(), self.items.clone());
        state.update(cx, |state, cx| {
            state.save(format!("notes {dir}"), "Không lưu được ghi chú (notes.json)", cx, move || {
                let (backend, dir, highlights) = (backend.clone(), dir.clone(), highlights.clone());
                async move { backend.save_notes(dir, file(highlights)).await }
            })
        });
    }

    /// Puts `items` in place of the list, unless that makes the file too large.
    fn grow(&mut self, items: Vec<Highlight>, cx: &mut Context<Self>) -> Result<(), SharedString> {
        // A letter takes up to six bytes in the file, so a small list needs no measuring.
        let letters: usize = items.iter().map(|h| 300 + 90 * h.rects.len() + 6 * (h.text.len() + h.note.as_ref().map_or(0, String::len))).sum();
        if letters > LARGEST_FILE {
            let size = |items: &[Highlight]| serde_json::to_vec(items).map_or(usize::MAX, |json| json.len());
            if size(&items) > LARGEST_FILE.max(size(&self.items)) {
                return Err("Ghi chú của tài liệu này đã gần 8 MB nên thay đổi không được lưu. Hãy xóa bớt hoặc rút ngắn trước.".into());
            }
        }
        self.items = items;
        self.save(cx);
        cx.notify();
        Ok(())
    }

    /// Adds a highlight and gives its id. The same place again gives the highlight that is there, in the new colour.
    pub fn add(&mut self, draft: Draft, cx: &mut Context<Self>) -> Result<String, SharedString> {
        self.writable()?;
        let new = draft.into_highlight();
        if new.text.is_empty() && new.rects.is_empty() {
            return Err("Không có chữ nào để đánh dấu.".into());
        }
        let mut items = self.items.clone();
        let id = match items.iter().position(|h| same_place(h, &new)) {
            Some(there) => {
                let there = &mut items[there];
                there.color = new.color;
                there.note = there.note.take().or(new.note);
                there.id.clone()
            }
            None if items.len() >= MOST => return Err(format!("Tài liệu đã có {MOST} đoạn đánh dấu; hãy xóa bớt để thêm mới.").into()),
            None => {
                let id = new.id.clone();
                items.push(new);
                id
            }
        };
        self.grow(items, cx)?;
        Ok(id)
    }

    /// An empty note removes the note and leaves the highlight.
    pub fn set_note(&mut self, id: &str, note: &str, cx: &mut Context<Self>) -> Result<(), SharedString> {
        self.writable()?;
        let mut items = self.items.clone();
        let highlight = items.iter_mut().find(|h| h.id == id).ok_or("Đoạn đánh dấu này đã bị xóa.")?;
        highlight.note = clean_note(note);
        self.grow(items, cx)
    }

    pub fn set_color(&mut self, id: &str, color: HighlightColor, cx: &mut Context<Self>) -> Result<(), SharedString> {
        self.writable()?;
        if let Some(highlight) = self.items.iter_mut().find(|h| h.id == id && h.color != color) {
            highlight.color = color;
            self.save(cx);
            cx.notify();
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Removed> {
        let index = self.items.iter().position(|h| h.id == id)?;
        let highlight = self.items.remove(index);
        self.save(cx);
        cx.notify();
        Some(Removed { highlight, index })
    }

    /// Gives false when the highlight is there again already, or cannot be written.
    pub fn bring_back(&mut self, removed: &Removed, cx: &mut Context<Self>) -> bool {
        if self.writable().is_err() || !removed.put_back(&mut self.items) {
            return false;
        }
        self.save(cx);
        cx.notify();
        true
    }

    /// Changes the places of highlights after the translation changed.
    pub fn move_to(&mut self, items: Vec<Highlight>, cx: &mut Context<Self>) {
        if self.writable().is_ok() && self.items != items {
            self.items = items;
            self.save(cx);
            cx.notify();
        }
    }
}

impl Removed {
    pub fn new(highlight: Highlight, index: usize) -> Self {
        Self { highlight, index }
    }

    pub fn put_back(&self, items: &mut Vec<Highlight>) -> bool {
        if items.iter().any(|h| h.id == self.highlight.id) {
            return false;
        }
        items.insert(self.index.min(items.len()), self.highlight.clone());
        true
    }
}
