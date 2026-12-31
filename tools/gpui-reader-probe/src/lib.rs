//! Side-by-side PDF reader on GPUI: the original on the left, the translation on the right.

pub mod document;
pub mod geometry;
pub mod highlights;
pub mod layout;
pub mod page_cache;
pub mod pane;
pub mod paragraph_map;
pub mod reader;
pub mod sync;
pub mod theme;

/// Types generated from `packages/contracts`, shared with the desktop app.
#[path = "../../../apps/desktop/src-tauri/src/contracts/paragraphs.rs"]
#[allow(dead_code)]
mod paragraph_contract;

#[cfg(test)]
mod tests;

/// The two panes, in the order they stand on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Source,
    Translation,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Source, Side::Translation];

    pub fn other(self) -> Self {
        match self {
            Side::Source => Side::Translation,
            Side::Translation => Side::Source,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Side::Source => "Bản gốc",
            Side::Translation => "Bản dịch",
        }
    }
}
