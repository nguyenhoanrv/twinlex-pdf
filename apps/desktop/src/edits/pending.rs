//! Edits that the translated PDF does not have yet, and what applying them takes. Paragraphs are chosen as the core chooses them
//! (`edits.pending_keys`); both run the cases of `packages/contracts/fixtures/pending-changes-cases.json`.

use std::collections::{BTreeMap, HashMap, HashSet};

use desktop_core::contracts::overrides::OverrideItem;
use desktop_core::contracts::term_match::{occurrence, searchable};
use desktop_core::sidecar_files::{RebuildBaseline, UserTerm};

use super::guard::{norm_term, problem, strip};
use crate::reader::paragraph_map::{Paragraph, ParagraphMap};
use crate::translate::estimate::{Amount, Basis, Estimate};

/// What became of an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// No paragraph has this source text any more.
    Homeless,
    /// The core would refuse it.
    Refused,
    /// Some paragraph does not carry it yet.
    Waits,
    Applied,
}

pub fn fate(map: &ParagraphMap, edit: &OverrideItem) -> Fate {
    let Some(first) = map.with_key(&edit.source_key).next() else { return Fate::Homeless };
    if problem(&first.raw_source, &edit.translation).is_some() {
        Fate::Refused
    } else if map.with_key(&edit.source_key).any(|p| strip(&p.raw_translation) != strip(&edit.translation)) {
        Fate::Waits
    } else {
        Fate::Applied
    }
}

/// Source texts none of whose paragraphs has the machine's translation, with their first paragraph. One that does is enough: the machine
/// may have translated the same text twice. When the memory does not have one, the paragraph carries an edit, unless it stands there in the
/// source language, as the machine would not translate it.
pub fn not_of_the_machine(map: &ParagraphMap, memory: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let differs = |key: &&str| {
        let machine = memory.get(*key).map(String::as_str);
        map.with_key(key).all(|p| strip(&p.raw_translation) != strip(machine.unwrap_or(&p.raw_source)))
    };
    map.keys().filter(differs).filter_map(|key| Some((key.to_owned(), map.with_key(key).next()?.id.clone()))).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermChange {
    Added,
    Changed,
    /// Back to what the core found.
    Reverted,
    Removed,
}

/// One thing the next rebuild applies.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Paragraph {
        paragraph: Paragraph,
        /// In the PDF now.
        before: String,
        /// `None` when the machine's translation is not known.
        after: Option<String>,
        /// The edit was dropped: back to the machine's translation.
        restore: bool,
    },
    Term {
        source: String,
        change: TermChange,
        before: Option<String>,
        after: Option<String>,
    },
}

/// Paragraphs in the order of the document, then terms.
pub fn changes(
    map: &ParagraphMap,
    edited: &[&OverrideItem],
    restored: &[&str],
    terms: &[String],
    user: &[UserTerm],
    base: &[UserTerm],
    baseline: &RebuildBaseline,
) -> Vec<Change> {
    let machine = |p: &Paragraph| baseline.memory.as_ref()?.get(&p.key).cloned();
    let edited = edited.iter().filter_map(|edit| {
        let paragraph = map.with_key(&edit.source_key).next()?.clone();
        Some(Change::Paragraph { before: paragraph.raw_translation.clone(), paragraph, after: Some(edit.translation.clone()), restore: false })
    });
    let restored = restored.iter().filter_map(|id| {
        let paragraph = map.get(id)?.clone();
        Some(Change::Paragraph { before: paragraph.raw_translation.clone(), after: machine(&paragraph), paragraph, restore: true })
    });
    let mut paragraphs: Vec<Change> = edited.chain(restored).collect();
    paragraphs.sort_by_key(|change| match change {
        Change::Paragraph { paragraph, .. } => map.place(&paragraph.id),
        Change::Term { .. } => None,
    });
    let find = |terms: &[UserTerm], source: &str| terms.iter().find(|term| norm_term(&term.source) == norm_term(source)).cloned();
    let terms = terms.iter().map(|source| {
        let (now, old) = (find(user, source), find(baseline.applied.as_deref().unwrap_or_default(), source));
        let machine = find(base, source).map(|term| strip(&term.target).to_owned()).filter(|target| !target.is_empty());
        let name = now.as_ref().or(old.as_ref()).map_or_else(|| source.clone(), |term| term.source.clone());
        let old = old.map(|term| term.target);
        match now {
            Some(now) => {
                let change = if old.is_some() || machine.is_some() { TermChange::Changed } else { TermChange::Added };
                Change::Term { source: name, change, before: old.or(machine), after: Some(now.target) }
            }
            None => {
                let change = if machine.is_some() { TermChange::Reverted } else { TermChange::Removed };
                Change::Term { source: name, change, before: old, after: machine }
            }
        }
    });
    paragraphs.into_iter().chain(terms).collect()
}

/// What a rebuild does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    /// Paragraphs that are made again.
    pub paragraphs: usize,
    /// Of these, the ones that take an edit or the machine's translation from memory: that costs nothing.
    pub applied: usize,
    /// The ones with a changed term, or without a translation of the machine, which the model translates again.
    pub asked: usize,
    pub estimate: Option<Estimate>,
}

impl Summary {
    pub fn line(&self) -> String {
        if self.paragraphs == 0 {
            return "Không đoạn nào phải dịch lại; không gọi AI nên không tốn phí.".into();
        }
        let applied = (self.applied > 0).then(|| format!("{} đoạn áp chỗ sửa tay", self.applied));
        let asked = (self.asked > 0).then(|| format!("{} đoạn phải dịch lại bằng AI", self.asked));
        let parts: Vec<String> = applied.into_iter().chain(asked).collect();
        let cost = self.estimate.as_ref().map_or_else(|| "không gọi AI nên không tốn phí".into(), Estimate::line);
        format!("{} đoạn sẽ dịch lại ({}) · {cost}.", self.paragraphs, parts.join(", "))
    }
}

/// `edited` are the source texts that have an edit: the model is not asked about them.
pub fn summarize(map: &ParagraphMap, chosen: &[&Change], edited: &HashSet<&str>, basis: &Basis) -> Summary {
    let (mut applied, mut unknown) = (HashSet::new(), HashSet::new());
    let mut terms = Vec::new();
    for change in chosen {
        match change {
            Change::Paragraph { paragraph, restore: true, after: None, .. } => {
                unknown.insert(paragraph.key.as_str());
            }
            Change::Paragraph { paragraph, .. } => {
                applied.insert(paragraph.key.as_str());
            }
            Change::Term { source, .. } => terms.push(source.as_str()),
        }
    }
    let with_term: HashSet<&str> = &keys_with(map, &terms) | &unknown;
    let asked: HashSet<&str> = with_term.iter().copied().filter(|key| !edited.contains(key) && !applied.contains(key)).collect();
    let mut summary = Summary::default();
    let (mut chars, mut pages, mut counted) = (0, HashSet::new(), HashSet::new());
    for p in map.all() {
        let key = p.key.as_str();
        summary.paragraphs += (applied.contains(key) || with_term.contains(key)) as usize;
        summary.applied += applied.contains(key) as usize;
        if asked.contains(key) {
            summary.asked += 1;
            pages.insert(p.page);
            // The same text is asked about once.
            chars += if counted.insert(key) { p.source.chars().count() } else { 0 };
        }
    }
    summary.estimate = (summary.asked > 0).then(|| basis.of_amount(pages.len(), Amount { chars, image_pages: 0 }));
    summary
}

/// The source texts that contain one of `terms`.
pub fn keys_with<'a>(map: &'a ParagraphMap, terms: &[&str]) -> HashSet<&'a str> {
    if terms.is_empty() {
        return HashSet::new();
    }
    let contains = |raw: &str| {
        let text = searchable(raw);
        terms.iter().any(|term| occurrence(term, &text).is_some())
    };
    map.keys().filter(|key| map.with_key(key).next().is_some_and(|p| contains(&p.raw_source))).collect()
}

/// What the pages show before the rebuild: for each paragraph the text that will stand there.
pub fn previews(map: &ParagraphMap, texts: &HashMap<&str, &str>) -> HashMap<String, String> {
    let paragraphs = texts.iter().flat_map(|(key, text)| map.with_key(key).map(move |p| (p, *text)));
    paragraphs.filter(|(p, text)| strip(text) != strip(&p.raw_translation)).map(|(p, text)| (p.id.clone(), text.to_owned())).collect()
}
