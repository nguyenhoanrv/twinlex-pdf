//! BabelDOC for a document whose scanned pages lie among pages with text. It knows one setting for a whole document, so the steps that depend
//! on it run for each kind of page, and the two halves are put together again.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::ensure;
use babeldoc_engine::ir::{LayoutParserIrDocument, ParagraphFinderIrDocument, ParagraphOcrState, ParserIrDocument, StylesAndFormulasIrDocument};
use babeldoc_engine::translation::{Ask, Translated};
use babeldoc_engine::{Engine, Hooks, Stage, mupdf as around};

/// The progress of one half of a stage. `others` units belong to the other half, which is done already for the second one.
struct Half<'a> {
    hooks: &'a dyn Hooks,
    others: u64,
    is_second: bool,
}

impl Hooks for Half<'_> {
    fn progress(&self, stage: Stage, done: u64, total: u64) {
        self.hooks.progress(stage, done + if self.is_second { self.others } else { 0 }, total + self.others);
    }

    fn is_cancelled(&self) -> bool {
        self.hooks.is_cancelled()
    }
}

/// An engine for the whole document, and another one when only some of its pages are scanned.
pub struct Engines {
    pub main: Engine,
    scan: Option<(Engine, BTreeSet<usize>)>,
}

impl Engines {
    /// `wanted` are the pages to translate, `scanned` those whose text is hidden over the picture of a scan, all from 0. `make` is told
    /// whether the engine is for a scan.
    pub fn new(wanted: &BTreeSet<usize>, scanned: &BTreeSet<usize>, make: impl Fn(bool) -> anyhow::Result<Engine>) -> anyhow::Result<Self> {
        let of_scan: BTreeSet<usize> = wanted & scanned;
        if of_scan.is_empty() || of_scan.len() == wanted.len() {
            return Ok(Self { main: make(!of_scan.is_empty())?, scan: None });
        }
        Ok(Self { main: make(false)?, scan: Some((make(true)?, of_scan)) })
    }

    /// Gets the document ready for the layout model. An error when it is a scan that nobody has read.
    pub fn start(&self, document: ParserIrDocument, hooks: &dyn Hooks) -> anyhow::Result<LayoutParserIrDocument> {
        // the engine for a scan does not look for one
        let engine = self.scan.as_ref().map_or(&self.main, |(engine, _)| engine);
        let (document, is_scan) = engine.detect_scan(document, hooks)?;
        ensure!(!is_scan, "PDF là bản quét, không có chữ để dịch");
        Ok(document)
    }

    /// Finds the paragraphs. On a scanned page every one of them covers the picture below it.
    pub fn paragraphs(&self, document: LayoutParserIrDocument, prepared: &Path, hooks: &dyn Hooks) -> anyhow::Result<ParagraphFinderIrDocument> {
        let Some((engine, scanned)) = &self.scan else { return self.main.paragraphs(document, prepared, &around::MuPdf, hooks) };
        let mut document = document;
        let pages = std::mem::take(document.pages_mut());
        let mut part = document.clone();
        part.pages_mut().extend(pages.iter().filter(|page| scanned.contains(&(page.page_number().0 as usize))).cloned());
        let others = (pages.len(), part.pages().len());
        *document.pages_mut() = pages;
        let part = engine.paragraphs(part, prepared, &around::MuPdf, &Half { hooks, others: others.0 as u64, is_second: false })?;
        let mut all = self.main.paragraphs(document, prepared, &around::MuPdf, &Half { hooks, others: others.1 as u64, is_second: true })?;
        for read in part.pages() {
            let Some(page) = all.pages_mut().iter_mut().find(|page| page.page_number() == read.page_number()) else { continue };
            // both engines find the same paragraphs in the same letters; a box without its colour is white
            let is_same = page.paragraphs().len() == read.paragraphs().len();
            for (n, paragraph) in page.paragraphs_mut().iter_mut().enumerate() {
                paragraph.set_ocr_state(ParagraphOcrState::BackgroundOcr);
                paragraph.set_bg_rgb(if is_same { *read.paragraphs()[n].bg_rgb() } else { None });
            }
        }
        Ok(all)
    }

    /// Translates all paragraphs. What was read says nothing about bold and italic words; text has marks for these.
    pub fn translate(&self, document: StylesAndFormulasIrDocument, ask: &Ask<'_>, hooks: &dyn Hooks) -> anyhow::Result<Translated> {
        let Some((engine, scanned)) = &self.scan else { return self.main.translate(document, ask, hooks) };
        // each half has all the pages, but only its own paragraphs: so these have the same places in both
        let mut text = document;
        let paragraphs: Vec<_> = text.pages_mut().iter_mut().map(|page| std::mem::take(page.paragraphs_mut())).collect();
        let mut scan = text.clone();
        let mut counts = (0, 0);
        for (at, paragraphs) in paragraphs.into_iter().enumerate() {
            let is_scanned = scanned.contains(&(text.pages()[at].page_number().0 as usize));
            let (half, count) = if is_scanned { (&mut scan, &mut counts.1) } else { (&mut text, &mut counts.0) };
            *count += paragraphs.len() as u64;
            half.pages_mut()[at].set_paragraphs(paragraphs);
        }
        let mut all = self.main.translate(text, ask, &Half { hooks, others: counts.1, is_second: false })?;
        let mut read = engine.translate(scan, ask, &Half { hooks, others: counts.0, is_second: true })?;
        for (at, (page, half)) in all.document.pages_mut().iter_mut().zip(read.document.pages_mut()).enumerate() {
            if scanned.contains(&(page.page_number().0 as usize)) {
                page.set_paragraphs(std::mem::take(half.paragraphs_mut()));
                std::mem::swap(&mut all.tracking.page[at], &mut read.tracking.page[at]);
            }
        }
        all.tracking.cross_page.append(&mut read.tracking.cross_page);
        all.tracking.cross_column.append(&mut read.tracking.cross_column);
        let (counts, more) = (all.counts, read.counts);
        all.counts = (counts.0 + more.0, counts.1 + more.1, counts.2 + more.2);
        Ok(all)
    }
}
