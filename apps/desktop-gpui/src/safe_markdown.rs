//! Markdown that may come from a model, and so may hold text the author of a PDF planted there. Links are plain text and pictures are not loaded.

use std::sync::Arc;

use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::{ElementId, ImageSource, SharedString, px};

pub fn safe_markdown(id: impl Into<ElementId>, text: impl Into<SharedString>) -> TextView {
    TextView::markdown(id, text)
        .selectable(true)
        .link(|_, _| None)
        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| None)))
        // A heading as large as the ones of the app could pass for a message of it.
        .style(TextViewStyle::default().heading_font_size(|_, _| px(14.0)))
}
