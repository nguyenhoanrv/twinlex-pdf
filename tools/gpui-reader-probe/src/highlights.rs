//! Highlights and notes of the open document. Kept in memory only: this program is for trying the reader, not for keeping notes.

use crate::Side;
use crate::geometry::{PageBox, contains};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HighlightColor {
    Yellow,
    Blue,
    Red,
    Green,
}

impl HighlightColor {
    pub const ALL: [Self; 4] = [Self::Yellow, Self::Blue, Self::Red, Self::Green];

    pub fn name(self) -> &'static str {
        match self {
            Self::Yellow => "vàng",
            Self::Blue => "xanh dương",
            Self::Red => "đỏ",
            Self::Green => "xanh lá",
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            Self::Yellow => "Ý chính",
            Self::Blue => "Cần xem lại",
            Self::Red => "Dịch sai",
            Self::Green => "Ghi nhớ",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Highlight {
    pub id: u64,
    pub side: Side,
    /// Page and boxes on the displayed page, for every page the highlight covers.
    pub parts: Vec<(usize, Vec<PageBox>)>,
    pub color: HighlightColor,
    pub text: String,
    pub paragraph: Option<String>,
    pub note: String,
}

#[derive(Default)]
pub struct Highlights {
    items: Vec<Highlight>,
    last_id: u64,
}

impl Highlights {
    pub fn all(&self) -> &[Highlight] {
        &self.items
    }

    pub fn add(&mut self, mut highlight: Highlight) -> u64 {
        self.last_id += 1;
        highlight.id = self.last_id;
        self.items.push(highlight);
        self.last_id
    }

    pub fn get(&self, id: u64) -> Option<&Highlight> {
        self.items.iter().find(|h| h.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Highlight> {
        self.items.iter_mut().find(|h| h.id == id)
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|h| h.id != id);
    }

    /// The highlight at a point of a displayed page. The newest one is on top.
    pub fn hit(&self, side: Side, page: usize, x: f32, y: f32) -> Option<&Highlight> {
        self.items.iter().rev().find(|h| {
            h.side == side && h.parts.iter().any(|(p, boxes)| *p == page && boxes.iter().any(|b| contains(*b, x, y, 0.0)))
        })
    }
}
