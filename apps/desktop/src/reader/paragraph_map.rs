//! `paragraphs.json`: which box of the original belongs to which boxes of the translation.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization as _;

use super::Side;
use super::geometry::{PageBox, Rotation, area, contains, overlap};
use desktop_core::contracts::paragraphs::{ParagraphRecord, ParagraphRecordKind};

/// Slack for clicks at the edge of a paragraph: its box hugs the text.
const HIT_PAD: f32 = 0.004;

#[derive(Clone, Debug, PartialEq)]
pub struct Paragraph {
    pub id: String,
    /// From 0.
    pub page: usize,
    /// Both texts are composed (NFC): places in them are counted that way in `notes.json`.
    pub source: String,
    pub translation: String,
    pub heading: bool,
    /// What the core knows the source text by. Paragraphs with the same text share it, and with it an edit.
    pub key: String,
    /// The texts as the core works on them, with placeholders and tags.
    pub raw_source: String,
    pub raw_translation: String,
    boxes: [Vec<PageBox>; 2],
}

impl Paragraph {
    /// Boxes on one side, on the unrotated page.
    pub fn boxes(&self, side: Side) -> &[PageBox] {
        &self.boxes[side.index()]
    }

    pub fn text(&self, side: Side) -> &str {
        match side {
            Side::Source => &self.source,
            Side::Translation => &self.translation,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ParagraphMap {
    paragraphs: Vec<Paragraph>,
    by_id: HashMap<String, usize>,
    by_page: HashMap<usize, Vec<usize>>,
    by_key: HashMap<String, Vec<usize>>,
}

fn page_box(b: &[f64; 4]) -> Option<PageBox> {
    let b = b.map(|v| v as f32);
    (b.iter().all(|v| v.is_finite()) && b[2] >= b[0] && b[3] >= b[1]).then_some(b)
}

impl ParagraphMap {
    /// Paragraphs that do not match the contract are left out; a file that is not a paragraph map is an error.
    pub fn parse(file: &Value) -> Result<Self> {
        ensure!(file["version"] == 1, "unknown version {}", file["version"]);
        let records = file["paragraphs"].as_array().context("no paragraphs")?;
        let mut map = Self::default();
        let mut seen = HashSet::new();
        for record in records {
            let Ok(record) = serde_json::from_value::<ParagraphRecord>(record.clone()) else {
                continue;
            };
            let Some(source) = page_box(&record.src_box) else {
                continue;
            };
            if record.id.is_empty() || !seen.insert(record.id.clone()) {
                continue;
            }
            let mut translation: Vec<PageBox> = record.dst_boxes.iter().filter_map(|b| page_box(b)).collect();
            if translation.is_empty() {
                translation.push(source);
            }
            let page = usize::try_from(record.page.get())? - 1;
            let index = map.paragraphs.len();
            map.by_id.insert(record.id.clone(), index);
            map.by_page.entry(page).or_default().push(index);
            if !record.source_key.is_empty() {
                map.by_key.entry(record.source_key.clone()).or_default().push(index);
            }
            map.paragraphs.push(Paragraph {
                id: record.id,
                page,
                source: record.src_text.nfc().collect(),
                translation: record.dst_text.nfc().collect(),
                heading: record.kind == ParagraphRecordKind::Body && record.layout_label.as_deref() == Some("title"),
                key: record.source_key,
                raw_source: record.src_raw,
                raw_translation: record.dst_raw,
                boxes: [vec![source], translation],
            });
        }
        Ok(map)
    }

    pub fn len(&self) -> usize {
        self.paragraphs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.paragraphs.is_empty()
    }

    pub fn all(&self) -> &[Paragraph] {
        &self.paragraphs
    }

    pub fn get(&self, id: &str) -> Option<&Paragraph> {
        self.by_id.get(id).map(|i| &self.paragraphs[*i])
    }

    /// The paragraphs with a source text, in the order of the document.
    pub fn with_key(&self, key: &str) -> impl Iterator<Item = &Paragraph> {
        self.by_key.get(key).into_iter().flatten().map(|i| &self.paragraphs[*i])
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.by_key.keys().map(String::as_str)
    }

    /// Where a paragraph stands in the document.
    pub fn place(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// "Trang 3 · đoạn 2"
    pub fn label(&self, paragraph: &Paragraph) -> String {
        let nth = self.on_page(paragraph.page).position(|p| p.id == paragraph.id);
        let page = paragraph.page + 1;
        nth.map_or_else(|| format!("Trang {page}"), |i| format!("Trang {page} · đoạn {}", i + 1))
    }

    pub fn on_page(&self, page: usize) -> impl Iterator<Item = &Paragraph> {
        self.by_page.get(&page).into_iter().flatten().map(|i| &self.paragraphs[*i])
    }

    /// The paragraph at a point of the displayed page (fractions). Of overlapping boxes the smallest wins: it is the most specific.
    pub fn hit(&self, side: Side, page: usize, x: f32, y: f32, rotation: Rotation) -> Option<&Paragraph> {
        let [u, v, ..] = rotation.unshow([x, y, x, y]);
        self.on_page(page)
            .flat_map(|p| p.boxes(side).iter().map(move |b| (p, *b)))
            .filter(|(_, b)| contains(*b, u, v, HIT_PAD))
            .min_by(|a, b| area(a.1).total_cmp(&area(b.1)))
            .map(|(p, _)| p)
    }

    /// The paragraph that holds most of a selection, given its boxes on displayed pages.
    pub fn holding(&self, side: Side, parts: &[(usize, Rotation, Vec<PageBox>)]) -> Option<&Paragraph> {
        let mut best: Option<(&Paragraph, f32)> = None;
        for (page, rotation, rects) in parts {
            for paragraph in self.on_page(*page) {
                let shared: f32 = rects
                    .iter()
                    .flat_map(|r| paragraph.boxes(side).iter().map(|b| overlap(*b, rotation.unshow(*r))))
                    .sum();
                if shared > best.map_or(0.0, |(_, s)| s) {
                    best = Some((paragraph, shared));
                }
            }
        }
        best.map(|(p, _)| p)
    }
}
