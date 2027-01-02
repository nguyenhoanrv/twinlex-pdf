//! What there is to translate in a PDF: its pages and chapters, and how much text is on each page. Counted in the background while a dialog
//! shows it.

use std::path::Path;

use desktop_core::contracts::source_lang::{Letters, detect_pages};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, SharedString, Task};

use super::source_lang::Guess;
use crate::reader::document::Document;
use crate::reader::outline::{Chapter, chapters};

/// Pages counted before the screen is told.
const AT_ONCE: usize = 32;

pub struct Contents {
    /// 0 until the file is open.
    pages: usize,
    chapters: Vec<Chapter>,
    /// Characters of the first pages, and the letters of those with text.
    counts: Vec<(usize, Option<Letters>)>,
    failure: Option<SharedString>,
    _reading: Task<()>,
}

fn count(document: &Document, page: usize) -> (usize, Option<Letters>) {
    // A page that cannot be read counts as a picture.
    let text = document.page_text(page).unwrap_or_else(|error| {
        eprintln!("page {}: cannot read its text: {error:#}", page + 1);
        String::new()
    });
    (text.chars().count(), Letters::of_page(&text))
}

impl Contents {
    pub fn read(pdf: &str, cx: &mut App) -> Entity<Self> {
        let pdf = pdf.to_owned();
        cx.new(|cx| Self { pages: 0, chapters: Vec::new(), counts: Vec::new(), failure: None, _reading: Self::reading(pdf, cx) })
    }

    fn reading(pdf: String, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            let opening = cx.background_spawn(async move {
                let document = Document::open(Path::new(&pdf))?;
                // The chapters come from the original: a translation may have lost them.
                let outline = document.outline().unwrap_or_default();
                let chapters = chapters(&outline, document.pages().len());
                anyhow::Ok((document, chapters))
            });
            let (document, chapters) = match opening.await {
                Ok(opened) => opened,
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.failure = Some(format!("{error:#}").into());
                        cx.notify();
                    });
                    return;
                }
            };
            let pages = document.pages().len();
            let shown = this.update(cx, |this, cx| {
                (this.pages, this.chapters) = (pages, chapters);
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
            for start in (0..pages).step_by(AT_ONCE) {
                let document = document.clone();
                let counting = cx.background_spawn(async move { (start..(start + AT_ONCE).min(pages)).map(|page| count(&document, page)).collect::<Vec<_>>() });
                let counted = counting.await;
                let told = this.update(cx, |this, cx| {
                    this.counts.extend(counted);
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
            }
        })
    }

    pub fn pages(&self) -> usize {
        self.pages
    }

    pub fn chapters(&self) -> &[Chapter] {
        &self.chapters
    }

    /// Characters of a page, once they are counted.
    pub fn chars(&self, page: usize) -> Option<usize> {
        self.counts.get(page).map(|(chars, _)| *chars)
    }

    pub fn is_counted(&self) -> bool {
        self.pages > 0 && self.counts.len() == self.pages
    }

    pub fn failure(&self) -> Option<&SharedString> {
        self.failure.as_ref()
    }

    pub fn lang(&self) -> Guess {
        detect_pages(self.counts.iter().filter_map(|(_, letters)| *letters)).into()
    }

    /// Any page has letters.
    pub fn has_text(&self) -> bool {
        self.counts.iter().any(|(chars, _)| *chars > 0)
    }
}
