//! What the core reports while it looks through a whole book: the progress of the index, and the passages it read.

use desktop_core::contracts::chat::ChatCitation;
use serde_json::Value;

/// The step that looks through the book, as the core names it.
pub const SEARCH: &str = "search_book";
pub const INDEX: &str = "book_index";

/// Pages listed in the card of a search.
const MOST_PAGES: usize = 8;
const MB: f64 = 1024.0 * 1024.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    /// What the numbers in the answer stand for.
    pub passages: Vec<ChatCitation>,
    /// Scanned pages that are not translated have no text to look through.
    pub skipped_pages: u64,
}

/// A citation that points somewhere. A box or a paragraph that makes no sense is left out.
fn citation(raw: &Value) -> Option<ChatCitation> {
    let number = |key: &str| raw[key].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
    let side = |i: usize| raw["box"][i].as_f64().filter(|v| (0.0..=1.0).contains(v));
    let area = side(0).zip(side(1)).zip(side(2).zip(side(3))).map(|((x0, y0), (x1, y1))| [x0, y0, x1, y1]);
    Some(ChatCitation {
        n: number("n")?,
        page: number("page")?,
        paragraph_id: raw["paragraph_id"].as_str().filter(|id| !id.is_empty()).map(str::to_owned),
        translated: raw["translated"].as_bool()?,
        box_: area.filter(|b| b[0] <= b[2] && b[1] <= b[3]),
    })
}

impl Search {
    /// The result of the step, a JSON text.
    pub fn parse(content: &str) -> Option<Self> {
        let raw: Value = serde_json::from_str(content).ok()?;
        let passages = raw["passages"].as_array()?.iter().filter_map(citation).collect();
        Some(Self { passages, skipped_pages: raw["skipped_pages"].as_u64().unwrap_or_default() })
    }

    /// "Đã đọc 3 đoạn ở tr. 3, 12".
    pub fn text(&self) -> String {
        if self.passages.is_empty() {
            return "Không có đoạn nào để đọc".into();
        }
        let mut pages: Vec<u32> = Vec::new();
        for passage in &self.passages {
            if !pages.contains(&passage.page) {
                pages.push(passage.page);
            }
        }
        let listed: Vec<String> = pages.iter().take(MOST_PAGES).map(u32::to_string).collect();
        let more = if pages.len() > MOST_PAGES { ", …" } else { "" };
        format!("Đã đọc {} đoạn ở tr. {}{more}", self.passages.len(), listed.join(", "))
    }
}

/// The index of a book is made once, when it is first asked about.
#[derive(Clone, Debug, PartialEq)]
pub struct Indexing {
    pub label: String,
    pub percent: Option<f32>,
}

impl Indexing {
    /// `None` once it is made.
    pub fn parse(content: &Value) -> Option<Self> {
        let number = |key: &str| content[key].as_f64().unwrap_or_default().max(0.0);
        let (done, total) = (number("done"), number("total"));
        let percent = (total > 0.0).then(|| (done / total * 100.0).min(100.0) as f32);
        match content["stage"].as_str() {
            Some("done") => None,
            Some("download") => {
                Some(Self { label: format!("Đang tải model tìm kiếm ({:.0}/{:.0} MB, chỉ lần đầu)", done / MB, total / MB), percent })
            }
            Some("index") => Some(Self { label: format!("Đang lập chỉ mục sách ({done:.0}/{total:.0} đoạn, chỉ lần đầu)"), percent }),
            _ => Some(Self { label: "Đang chuẩn bị chỉ mục sách…".into(), percent: None }),
        }
    }
}
