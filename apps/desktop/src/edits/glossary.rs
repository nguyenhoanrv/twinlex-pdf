//! The terms of a translation: the ones the core found, and what the user made of them.

use std::collections::{HashMap, HashSet};

use desktop_core::contracts::term_match::{Occurrence, occurrence, searchable};
use desktop_core::sidecar_files::UserTerm;

use super::guard::{norm_term, strip};

/// A line of the table the user sees.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub source: String,
    pub target: String,
    /// The translation the core found; `None` for a term the user added.
    pub base: Option<String>,
    /// The user changed or added it.
    pub edited: bool,
}

/// The terms of the core with the user's in their place, and the ones the user added at the end.
pub fn merge(base: &[UserTerm], user: &[UserTerm]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for term in base {
        let (source, target) = (strip(&term.source), strip(&term.target));
        if source.is_empty() || target.is_empty() {
            continue;
        }
        let row = Row { source: source.into(), target: target.into(), base: Some(target.into()), edited: false };
        match at.get(&norm_term(source)) {
            Some(i) => rows[*i] = row,
            None => {
                at.insert(norm_term(source), rows.len());
                rows.push(row);
            }
        }
    }
    for term in user {
        let row = Row { source: strip(&term.source).into(), target: strip(&term.target).into(), base: None, edited: true };
        match at.get(&norm_term(&term.source)) {
            Some(i) => rows[*i] = Row { base: rows[*i].base.take(), ..row },
            None => {
                at.insert(norm_term(&term.source), rows.len());
                rows.push(row);
            }
        }
    }
    rows
}

/// The user's terms after giving `source` a translation. The one the core found needs no line. `None` when a side is empty.
pub fn set(user: &[UserTerm], base: &[UserTerm], source: &str, target: &str) -> Option<Vec<UserTerm>> {
    let (source, target) = (strip(source), strip(target));
    if source.is_empty() || target.is_empty() {
        return None;
    }
    let key = norm_term(source);
    let found = base.iter().find(|term| norm_term(&term.source) == key && !strip(&term.target).is_empty());
    let mut terms = user.to_vec();
    let at = terms.iter().position(|term| norm_term(&term.source) == key);
    if found.is_some_and(|term| strip(&term.target) == target) {
        at.map(|i| terms.remove(i));
        return Some(terms);
    }
    match at {
        Some(i) => terms[i].target = target.into(),
        None => {
            let source = found.map_or(source, |term| strip(&term.source));
            terms.push(UserTerm { source: source.into(), target: target.into() });
        }
    }
    Some(terms)
}

/// Terms added, changed or taken away since the last run.
pub fn changed(now: &[UserTerm], applied: &[UserTerm]) -> Vec<String> {
    let by_key = |terms: &[UserTerm]| terms.iter().map(|term| (norm_term(&term.source), term.target.clone())).collect::<HashMap<_, _>>();
    let (before, after) = (by_key(applied), by_key(now));
    let mut seen = HashSet::new();
    let mut once = |term: &&UserTerm| seen.insert(norm_term(&term.source));
    let changed: Vec<String> = now
        .iter()
        .filter(&mut once)
        .filter(|term| before.get(&norm_term(&term.source)) != after.get(&norm_term(&term.source)))
        .map(|term| term.source.clone())
        .collect();
    let gone = applied.iter().filter(&mut once).map(|term| term.source.clone());
    changed.into_iter().chain(gone).collect()
}

/// The terms to list with a paragraph. `source` is its text for reading, which has the characters of the formulas.
pub fn in_text(source: &str, base: &[UserTerm], user: &[UserTerm]) -> Vec<Row> {
    let text = searchable(source);
    merge(base, user).into_iter().filter(|row| occurrence(&row.source, &text) == Some(Occurrence::Word)).collect()
}
