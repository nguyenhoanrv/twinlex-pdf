//! Choosing what to translate, and what it will take.

pub mod batch;
pub mod contents;
pub mod dialog;
pub mod estimate;
pub mod model_choice;
pub mod options;
pub mod page_input;
pub mod plans;
pub mod source_lang;

/// What the dialog starts with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Want {
    /// Everything that is not translated yet.
    #[default]
    Rest,
    /// The chapter of a page.
    ChapterOf(usize),
    /// A page alone.
    Page(usize),
}
