//! Turns the raw pairs a model found into a table: one row for each term, with the translation most chunks agree on.

use indexmap::IndexMap;
use serde_json::{Value, json};

use super::table::{Terms, norm};
use crate::json::{text, truthy};
use crate::text::strip;

const VIETNAMESE: &str = "ăâđêôơưàáảãạằắẳẵặầấẩẫậèéẻẽẹềếểễệìíỉĩịòóỏõọồốổỗộờớởỡợùúủũụừứửữựỳýỷỹỵ";

/// A term of the document. `json` is what the report keeps.
#[derive(Clone, Debug)]
pub struct Entry {
    pub source: String,
    pub target: String,
    count: usize,
    /// How many chunks gave this translation, and how many translations there were; `None` for a term of the field's own table.
    votes: Option<(usize, usize)>,
    pub dropped: bool,
}

impl Entry {
    pub fn is_of_document(&self) -> bool {
        self.votes.is_some()
    }

    pub fn json(&self) -> Value {
        let mut entry = json!({"src": self.source, "tgt": self.target, "count": self.count});
        entry["origin"] = if self.is_of_document() { "doc" } else { "core" }.into();
        if let Some((votes, alternatives)) = self.votes {
            entry["votes"] = votes.into();
            entry["alternatives"] = alternatives.into();
        }
        entry
    }
}

/// A plural and its singular are one term.
fn singular(key: &str) -> String {
    let length = key.chars().count();
    let ends = |endings: &[&str]| endings.iter().any(|ending| key.ends_with(ending));
    if ends(&["ies"]) && length > 4 {
        format!("{}y", &key[..key.len() - 3])
    } else if ends(&["ses", "xes", "ches", "shes"]) && length > 4 {
        key[..key.len() - 2].to_owned()
    } else if ends(&["s"]) && !ends(&["ss"]) && length > 3 {
        key[..key.len() - 1].to_owned()
    } else {
        key.to_owned()
    }
}

#[derive(Default)]
struct Group {
    first: String,
    /// How often each spelling came.
    sources: IndexMap<String, usize>,
    /// Translations by their norm, with the votes.
    targets: IndexMap<String, (String, usize)>,
}

/// The first of the items with the highest rank.
fn best<T, K: Ord>(items: impl Iterator<Item = T>, rank: impl Fn(&T) -> K) -> Option<T> {
    items.reduce(|best, item| if rank(&item) > rank(&best) { item } else { best })
}

pub struct Merged {
    /// The most frequent first.
    pub entries: Vec<Entry>,
    /// Terms the document does not contain.
    pub absent: usize,
    /// Terms the field's table has already, whose translation it decides.
    pub in_core: usize,
}

pub fn merge(raw: &[(String, String)], document: &str, core: &Terms) -> Merged {
    let document = document.to_lowercase();
    let mut groups: IndexMap<String, Group> = IndexMap::new();
    for (source, target) in raw {
        let group = groups.entry(singular(&norm(source))).or_insert_with(|| Group { first: source.clone(), ..Group::default() });
        *group.sources.entry(source.clone()).or_default() += 1;
        group.targets.entry(norm(target)).or_insert_with(|| (target.clone(), 0)).1 += 1;
    }
    let mut merged = Merged { entries: Vec::new(), absent: 0, in_core: 0 };
    for (key, group) in groups {
        let count = [key.as_str(), &norm(&group.first)].iter().map(|term| document.matches(term).count()).find(|count| *count > 0);
        let Some(count) = count else {
            merged.absent += 1;
            continue;
        };
        let alternatives = group.targets.len();
        let source = best(group.sources.into_iter(), |(_, count)| *count).map(|(source, _)| source).unwrap_or_default();
        if let Some((source, target)) = core.get(&key).or_else(|| core.get(&norm(&source))).cloned() {
            merged.entries.push(Entry { source, target, count, votes: None, dropped: false });
            merged.in_core += 1;
            continue;
        }
        let rank = |(target, votes): &(String, usize)| (*votes, std::cmp::Reverse(target.chars().count()));
        let (target, votes) = best(group.targets.into_values(), rank).unwrap_or_default();
        merged.entries.push(Entry { source, target, count, votes: Some((votes, alternatives)), dropped: false });
    }
    merged.entries.sort_by_key(|entry| std::cmp::Reverse(entry.count));
    merged
}

fn is_vietnamese(text: &str) -> bool {
    text.to_lowercase().chars().any(|c| VIETNAMESE.contains(c))
}

/// A name, an abbreviation or a capitalised phrase, which may stay in English.
fn is_name(source: &str) -> bool {
    let all_capitals = source.chars().any(char::is_uppercase) && !source.chars().any(char::is_lowercase);
    all_capitals || source.split_whitespace().all(|word| word.chars().next().is_none_or(|c| c.is_uppercase() || !c.is_alphabetic()))
}

/// Applies the reviewer's answer to the entries it was asked about, and returns what changed, for the report.
pub fn apply_review<'a>(entries: impl IntoIterator<Item = &'a mut Entry>, answer: &[Value]) -> Vec<Value> {
    let verdict_on = |source: &str| {
        let of_source = |verdict: &&Value| verdict.is_object() && norm(&verdict.get("src").map(text).unwrap_or_default()) == norm(source);
        answer.iter().rev().find(of_source)
    };
    let mut changes = Vec::new();
    for entry in entries {
        let Some(verdict) = verdict_on(&entry.source) else { continue };
        let note = verdict.get("note").cloned().unwrap_or_else(|| "".into());
        let change = json!({"src": entry.source, "from": entry.target});
        let with = |mut change: Value, more: Value| {
            change.as_object_mut().into_iter().for_each(|change| change.extend(more.as_object().cloned().unwrap_or_default()));
            change
        };
        match verdict.get("action").and_then(Value::as_str) {
            Some("drop") => {
                entry.dropped = true;
                changes.push(with(change, json!({"action": "drop", "note": note})));
            }
            Some("fix") if truthy(&verdict["tgt"]) && norm(&text(&verdict["tgt"])) != norm(&entry.target) => {
                let target = strip(&text(&verdict["tgt"])).to_owned();
                // the Vietnamese translation of an ordinary phrase would become English
                let is_suspicious = is_vietnamese(&entry.target) && !is_vietnamese(&target) && !is_name(&entry.source);
                let action = if is_suspicious { "rejected-fix" } else { "fix" };
                changes.push(with(change, json!({"to": target, "action": action, "note": note})));
                if !is_suspicious {
                    entry.target = target;
                }
            }
            _ => {}
        }
    }
    changes
}
