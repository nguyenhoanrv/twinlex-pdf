//! Where highlights stand: in the text of their paragraph, on their page, and on the other side. Reads the pages, so callers run it off the UI
//! thread.

use std::ops::Range;
use std::sync::Arc;

use super::text::{Letter, clean, find_all, offset, places};
use super::{Draft, Highlight, HighlightColor, boxes_of, page_of, sentences, to_file};
use crate::reader::Side;
use crate::reader::document::{Document, SelectedPart, TextSelection};
use crate::reader::geometry::{PageBox, Rotation, overlap};
use crate::reader::paragraph_map::{Paragraph, ParagraphMap};

/// The two files of a translation and the map between them.
#[derive(Clone, Default)]
pub struct Pages {
    pub documents: [Option<Document>; 2],
    pub map: Arc<ParagraphMap>,
}

/// Words marked or selected in a paragraph.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Quote {
    pub side: Side,
    pub paragraph: String,
    pub text: String,
    /// Where they start in the paragraph, when it is known.
    pub offset: i64,
}

/// The place whose boxes share the most area with `selected`.
fn most_shared(places: &[Vec<PageBox>], selected: &[PageBox]) -> usize {
    let shared = |boxes: &Vec<PageBox>| -> f32 { boxes.iter().flat_map(|a| selected.iter().map(|b| overlap(*a, *b))).sum() };
    let mut best = (0, 0.0);
    for (i, place) in places.iter().enumerate() {
        let shared = shared(place);
        if shared > best.1 {
            best = (i, shared);
        }
    }
    best.0
}

impl Pages {
    fn rotation(&self, side: Side, page: usize) -> Rotation {
        let document = self.documents[side.index()].as_ref();
        document.and_then(|document| document.pages().get(page)).map(|page| page.rotation).unwrap_or_default()
    }

    /// Boxes of a paragraph on the displayed page.
    fn boxes(&self, paragraph: &Paragraph, side: Side) -> Vec<PageBox> {
        let rotation = self.rotation(side, paragraph.page);
        paragraph.boxes(side).iter().map(|b| rotation.show(*b)).collect()
    }

    fn letters(&self, paragraph: &Paragraph, side: Side) -> Vec<Letter> {
        let Some(document) = &self.documents[side.index()] else { return Vec::new() };
        document.letters_in(paragraph.page, &self.boxes(paragraph, side)).unwrap_or_else(|error| {
            eprintln!("page {}: cannot read its text: {error:#}", paragraph.page + 1);
            Vec::new()
        })
    }

    /// Which place of `text` in a paragraph is meant by boxes on its page.
    fn locate(&self, paragraph: &Paragraph, side: Side, text: &str, selected: &[PageBox]) -> Option<Range<usize>> {
        let mut found = find_all(paragraph.text(side), text);
        // The page tells apart words that occur more than once.
        let at = if found.len() > 1 { most_shared(&places(&self.letters(paragraph, side), text), selected).min(found.len() - 1) } else { 0 };
        (!found.is_empty()).then(|| found.swap_remove(at))
    }

    /// What marking a selection makes: a highlight for each page, in the paragraph that holds most of what is selected there. The note goes to
    /// the page with the most text.
    pub fn drafts(&self, side: Side, selection: &TextSelection, color: HighlightColor, note: Option<&str>) -> Vec<Draft> {
        let parts = selection.parts.iter().filter(|part| !part.boxes.is_empty()).map(|part| (part, clean(&part.text)));
        let mut drafts: Vec<Draft> = parts
            .filter(|(_, text)| !text.is_empty())
            .map(|(part, text)| {
                let paragraph = self.map.holding(side, &[(part.page, self.rotation(side, part.page), part.boxes.clone())]);
                let place = paragraph.and_then(|p| Some((p, self.locate(p, side, &text, &part.boxes)?)));
                Draft {
                    side,
                    page: part.page,
                    boxes: part.boxes.clone(),
                    color,
                    paragraph: paragraph.map(|p| p.id.clone()).unwrap_or_default(),
                    offset: place.map_or(-1, |(p, range)| offset(p.text(side), range.start)),
                    note: None,
                    text,
                }
            })
            .collect();
        if let Some(main) = drafts.iter_mut().rev().max_by_key(|draft| draft.text.len()) {
            main.note = note.map(str::to_owned);
        }
        drafts
    }

    /// Words of a paragraph as if they had been selected on the page. All of its boxes when the words are not found there.
    pub fn select(&self, id: &str, side: Side, words: &str) -> Option<TextSelection> {
        let paragraph = self.map.get(id)?;
        let on_page = places(&self.letters(paragraph, side), words).into_iter().next().filter(|boxes| !boxes.is_empty());
        let boxes = on_page.unwrap_or_else(|| self.boxes(paragraph, side));
        Some(TextSelection { parts: vec![SelectedPart { page: paragraph.page, boxes, text: words.into() }] })
    }

    /// Boxes on the other side of the sentences that match `quote`. `None` stands for the whole paragraph.
    pub fn counterpart(&self, quote: &Quote) -> Option<Vec<PageBox>> {
        let paragraph = self.map.get(&quote.paragraph)?;
        let (side, other) = (quote.side, quote.side.other());
        let (own, across) = (paragraph.text(side), paragraph.text(other));
        let range = find_all(own, &quote.text).into_iter().find(|range| offset(own, range.start) == quote.offset)?;
        let target = sentences::matching(own, across, range)?;
        let sentence = &across[target.clone()];
        let in_text = find_all(across, sentence);
        let mut on_page = places(&self.letters(paragraph, other), sentence);
        if on_page.len() != in_text.len() {
            return None;
        }
        let boxes = on_page.swap_remove(in_text.iter().position(|range| range.start == target.start)?);
        (!boxes.is_empty()).then_some(boxes)
    }

    /// Finds the highlights again after the translation changed. `old` is the map they were made with, when it is known. A highlight whose words
    /// are gone covers the whole paragraph and is marked to be looked at.
    pub fn follow(&self, highlights: &[Highlight], old: Option<&ParagraphMap>) -> Vec<Highlight> {
        highlights.iter().map(|h| self.follow_one(h, old)).collect()
    }

    fn follow_one(&self, h: &Highlight, old: Option<&ParagraphMap>) -> Highlight {
        let side = Side::from(h.side);
        let current = self.map.get(&h.paragraph_id);
        let before = old.and_then(|map| map.get(&h.paragraph_id));
        let unchanged = current.zip(before).is_some_and(|(now, before)| now.text(side) == before.text(side));
        // A page that was laid out again may break its lines elsewhere, also in the paragraphs whose text stays.
        let in_place = unchanged && old.is_some_and(|old| old.on_page(page_of(h)).eq(self.map.on_page(page_of(h))));
        // The original does not change.
        if in_place || (side == Side::Source && current.is_some()) {
            return h.clone();
        }
        let Some(paragraph) = current.or_else(|| self.with_text(h, side)) else {
            // Made without a map there is nothing to compare with.
            let lost = !h.paragraph_id.is_empty();
            return Highlight { needs_review: h.needs_review.or(lost.then_some(true)), ..h.clone() };
        };
        let text = paragraph.text(side);
        let found = find_all(text, &h.text);
        let nearest = found.iter().enumerate().min_by_key(|(_, range)| (offset(text, range.start) - h.offset).abs());
        let whole = || Highlight {
            paragraph_id: paragraph.id.clone(),
            page: paragraph.page as u32 + 1,
            rects: to_file(&self.boxes(paragraph, side)),
            needs_review: Some(true),
            ..h.clone()
        };
        // Not found in a text that is still the same: it was never there, and only covers the paragraph when it was made to before.
        let lost = || if unchanged && h.needs_review != Some(true) { h.clone() } else { whole() };
        let Some((index, range)) = nearest else { return lost() };
        let at = offset(text, range.start);
        if side == Side::Source {
            return Highlight { paragraph_id: paragraph.id.clone(), offset: at, ..h.clone() };
        }
        if before.is_none() && paragraph.id == h.paragraph_id && at == h.offset {
            return h.clone();
        }
        let mut on_page = places(&self.letters(paragraph, side), &h.text);
        if on_page.is_empty() {
            return lost();
        }
        let boxes = on_page.swap_remove(index.min(on_page.len() - 1));
        Highlight {
            paragraph_id: paragraph.id.clone(),
            page: paragraph.page as u32 + 1,
            offset: at,
            rects: to_file(&boxes),
            needs_review: None,
            ..h.clone()
        }
    }

    /// The paragraph on the page of a highlight that has its words; of several, the one it covers most of.
    fn with_text(&self, h: &Highlight, side: Side) -> Option<&Paragraph> {
        if h.text.is_empty() {
            return None;
        }
        let page = page_of(h);
        let found: Vec<&Paragraph> = self.map.on_page(page).filter(|p| !find_all(p.text(side), &h.text).is_empty()).collect();
        if found.len() < 2 {
            return found.first().copied();
        }
        let holding = self.map.holding(side, &[(page, self.rotation(side, page), boxes_of(h))]);
        holding.filter(|p| found.iter().any(|f| f.id == p.id)).or(found.first().copied())
    }
}
