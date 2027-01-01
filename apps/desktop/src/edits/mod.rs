//! What the user changed in a translation: paragraphs (`overrides.json`) and terms (`glossary-user.csv`). The core reads both files whenever
//! it runs; until then the PDF does not have the changes.

pub mod dialog;
pub mod glossary;
pub mod guard;
pub mod pending;
pub mod rebuild;
pub mod term_match;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use desktop_core::contracts::overrides::{OverrideItem, OverridesFile};
use desktop_core::sidecar_files::{RebuildBaseline, UserTerm, parse_user_glossary};
use gpui_kit::{Context, SharedString};
use serde_json::Value;

use crate::notes::Status;
use crate::reader::paragraph_map::{Paragraph, ParagraphMap};
use crate::state::AppState;
use crate::translate::estimate::Basis;
use guard::{norm_term, problem, strip};
use pending::{Change, Fate, Summary};

/// A table of terms the core wrote next to the translation. Only its name counts: the folder may have been moved.
pub fn glossary_path(out_dir: &str, result: &Value, key: &str) -> Option<std::path::PathBuf> {
    Some(Path::new(out_dir).join(Path::new(result.get(key)?.as_str()?).file_name()?))
}

/// What the last run left behind, to compare the edits with.
#[derive(Default)]
pub struct LastRun {
    pub map: Arc<ParagraphMap>,
    pub baseline: RebuildBaseline,
    /// The terms the core found, or why they cannot be read; `None` when the translation has no table.
    pub base: Option<Result<Vec<UserTerm>, String>>,
    /// The edits it refused: paragraph and reason.
    pub refused: HashMap<String, String>,
}

/// The files of the last run. Blocks. `map` comes on its own.
pub fn read_last_run(out_dir: &str, result: &Value) -> LastRun {
    let base = glossary_path(out_dir, result, "glossary").map(|path| {
        let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
        parse_user_glossary(&bytes)
    });
    let text = |item: &Value, key: &str| item.get(key).and_then(Value::as_str).map(str::to_owned);
    let refused = result.get("override_rejected").and_then(Value::as_array).into_iter().flatten();
    LastRun { base, refused: refused.filter_map(|item| Some((text(item, "id")?, text(item, "reason")?))).collect(), ..LastRun::default() }
}

/// How a paragraph is marked on the translation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marked {
    /// Its new text is not in the PDF yet.
    Edited,
    Refused,
}

/// Changes to files, each with what was there before, to bring that back.
#[derive(Clone, Default)]
pub struct Undo {
    paragraphs: Vec<(String, Option<OverrideItem>, Option<OverrideItem>)>,
    terms: Vec<(String, Option<UserTerm>, Option<UserTerm>)>,
}

impl Undo {
    pub fn is_empty(&self) -> bool {
        self.paragraphs.is_empty() && self.terms.is_empty()
    }
}

pub struct Edits {
    out_dir: String,
    /// By paragraph. A source text has one edit at most: the core applies it to every paragraph with that text.
    paragraphs: BTreeMap<String, OverrideItem>,
    paragraphs_status: Status,
    terms: Vec<UserTerm>,
    terms_status: Status,
    last_run: LastRun,
    /// `None` until the files of the last run are read.
    is_compared: bool,
    fates: HashMap<String, Fate>,
    not_of_the_machine: Vec<(String, String)>,
    edited: Vec<String>,
    restored: Vec<String>,
    changed_terms: Vec<String>,
    marked: HashMap<String, Marked>,
    previews: HashMap<String, String>,
}

impl Edits {
    pub fn open(out_dir: &str, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let (backend, dir) = (state.read(cx).backend().clone(), out_dir.to_owned());
        let paragraphs = state.read(cx).run_after_saves({
            let (backend, dir) = (backend.clone(), dir.clone());
            async move { backend.load_overrides(dir).await }
        });
        let terms = state.read(cx).run_after_saves(async move { backend.load_user_glossary(dir).await });
        cx.spawn(async move |this, cx| {
            let (paragraphs, terms) = (paragraphs.await, terms.await);
            let _ = this.update(cx, |this, cx| {
                match paragraphs {
                    Ok(file) => (this.paragraphs, this.paragraphs_status) = (file.0.items, Status::Ready),
                    Err(why) => this.paragraphs_status = Status::Broken(why.into()),
                }
                match terms {
                    Ok(terms) => (this.terms, this.terms_status) = (terms, Status::Ready),
                    Err(why) => this.terms_status = Status::Broken(why.into()),
                }
                this.fates.clear();
                this.compare(cx);
            });
        })
        .detach();
        Self {
            out_dir: out_dir.into(),
            paragraphs: BTreeMap::new(),
            paragraphs_status: Status::Loading,
            terms: Vec::new(),
            terms_status: Status::Loading,
            last_run: LastRun::default(),
            is_compared: false,
            fates: HashMap::new(),
            not_of_the_machine: Vec::new(),
            edited: Vec::new(),
            restored: Vec::new(),
            changed_terms: Vec::new(),
            marked: HashMap::new(),
            previews: HashMap::new(),
        }
    }

    pub fn out_dir(&self) -> &str {
        &self.out_dir
    }

    pub fn is_loading(&self) -> bool {
        !self.is_compared || self.paragraphs_status == Status::Loading || self.terms_status == Status::Loading
    }

    /// The core has made the translation, for the first time or again.
    pub fn set_last_run(&mut self, last_run: LastRun, cx: &mut Context<Self>) {
        let memory = last_run.baseline.memory.as_ref();
        self.not_of_the_machine = memory.map(|memory| pending::not_of_the_machine(&last_run.map, memory)).unwrap_or_default();
        self.last_run = last_run;
        self.is_compared = true;
        self.fates.clear();
        self.compare(cx);
    }

    /// Finds out what the PDF does not have yet, after anything changed.
    fn compare(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.is_loading() {
            return;
        }
        let map = &self.last_run.map;
        for (id, edit) in &self.paragraphs {
            self.fates.entry(id.clone()).or_insert_with(|| pending::fate(map, edit));
        }
        self.edited = self.paragraphs.keys().filter(|id| self.fates.get(*id) == Some(&Fate::Waits)).cloned().collect();
        let keys: HashSet<&str> = self.paragraphs.values().map(|edit| edit.source_key.as_str()).collect();
        self.restored = self.not_of_the_machine.iter().filter(|(key, _)| !keys.contains(key.as_str())).map(|(_, id)| id.clone()).collect();
        self.changed_terms = glossary::changed(&self.terms, self.last_run.baseline.applied.as_deref().unwrap_or_default());

        self.marked = self.restored.iter().map(|id| (id.clone(), Marked::Edited)).collect();
        let mut texts: HashMap<&str, &str> = HashMap::new();
        for (id, edit) in &self.paragraphs {
            let Some(shown) = map.get(id).or_else(|| map.with_key(&edit.source_key).next()) else { continue };
            let fate = self.fates.get(id);
            if self.last_run.refused.contains_key(id) || fate == Some(&Fate::Refused) {
                self.marked.insert(shown.id.clone(), Marked::Refused);
            } else if fate == Some(&Fate::Waits) {
                self.marked.insert(shown.id.clone(), Marked::Edited);
                texts.insert(&edit.source_key, &edit.translation);
            }
        }
        let memory = self.last_run.baseline.memory.as_ref();
        for id in &self.restored {
            if let Some((key, machine)) = map.get(id).zip(memory).and_then(|(p, memory)| memory.get_key_value(&p.key)) {
                texts.insert(key, machine);
            }
        }
        self.previews = pending::previews(map, &texts);
    }

    /// How many changes the PDF does not have.
    pub fn waiting(&self) -> usize {
        self.edited.len() + self.restored.len() + self.changed_terms.len()
    }

    pub fn marked(&self) -> &HashMap<String, Marked> {
        &self.marked
    }

    /// Paragraphs with the text, in the core's words, that will stand there after the next rebuild.
    pub fn previews(&self) -> &HashMap<String, String> {
        &self.previews
    }

    /// Why paragraphs cannot be edited.
    pub fn cannot_edit(&self) -> Option<SharedString> {
        match &self.paragraphs_status {
            Status::Broken(why) => Some(why.clone()),
            _ if self.is_loading() => Some("Đang đọc các chỗ sửa…".into()),
            _ => None,
        }
    }

    pub fn terms_status(&self) -> &Status {
        &self.terms_status
    }

    /// The edit of a paragraph, also when it was made on another one with the same source text.
    pub fn edit_of(&self, paragraph: &Paragraph) -> Option<&OverrideItem> {
        self.id_of(paragraph).and_then(|id| self.paragraphs.get(id))
    }

    fn id_of(&self, paragraph: &Paragraph) -> Option<&String> {
        let own = self.paragraphs.get_key_value(&paragraph.id).filter(|(_, edit)| edit.source_key == paragraph.key);
        own.or_else(|| self.paragraphs.iter().find(|(_, edit)| edit.source_key == paragraph.key)).map(|(id, _)| id)
    }

    /// Why the core did not take the edit of a paragraph, in the last run or by its rules.
    pub fn refusal(&self, paragraph: &Paragraph) -> Option<String> {
        let id = self.id_of(paragraph)?;
        let own = || problem(&paragraph.raw_source, &self.paragraphs.get(id)?.translation).map(|problem| problem.code().to_owned());
        self.last_run.refused.get(id).cloned().or_else(own)
    }

    /// Refused edits, with the paragraph and the reason, in the order of the document.
    pub fn refused(&self) -> Vec<(&Paragraph, String)> {
        let map = &self.last_run.map;
        let ids = self.marked.iter().filter(|(_, marked)| **marked == Marked::Refused);
        let mut refused: Vec<_> = ids.filter_map(|(id, _)| map.get(id)).filter_map(|p| Some((p, self.refusal(p)?))).collect();
        refused.sort_by_key(|(p, _)| map.place(&p.id));
        refused
    }

    /// Why the core refused edits whose paragraph is no longer in the document.
    pub fn refused_elsewhere(&self) -> impl Iterator<Item = &String> {
        let is_gone = |id: &String| self.paragraphs.get(id).is_none_or(|edit| self.last_run.map.with_key(&edit.source_key).next().is_none());
        self.last_run.refused.iter().filter(move |(id, _)| self.last_run.map.get(id).is_none() && is_gone(id)).map(|(_, why)| why)
    }

    /// The terms of the core, once they are read; an error when they cannot be.
    pub fn base(&self) -> Option<&Result<Vec<UserTerm>, String>> {
        self.last_run.base.as_ref()
    }

    fn base_terms(&self) -> &[UserTerm] {
        self.base().and_then(|base| base.as_deref().ok()).unwrap_or_default()
    }

    pub fn terms(&self) -> &[UserTerm] {
        &self.terms
    }

    pub fn glossary(&self) -> Vec<glossary::Row> {
        glossary::merge(self.base_terms(), &self.terms)
    }

    pub fn terms_in(&self, paragraph: &Paragraph) -> Vec<glossary::Row> {
        glossary::in_text(&paragraph.source, self.base_terms(), &self.terms)
    }

    // ---------- Changing ----------

    fn save_paragraphs(&mut self, cx: &mut Context<Self>) {
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let (dir, items) = (self.out_dir.clone(), self.paragraphs.clone());
        state.update(cx, |state, cx| {
            state.save(format!("overrides {dir}"), "Không lưu được chỗ sửa (overrides.json)", cx, move || {
                let (backend, dir, items) = (backend.clone(), dir.clone(), items.clone());
                async move { backend.save_overrides(dir, OverridesFile { version: 1, items }).await }
            })
        });
    }

    fn save_terms(&mut self, cx: &mut Context<Self>) {
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let (dir, terms) = (self.out_dir.clone(), self.terms.clone());
        state.update(cx, |state, cx| {
            state.save(format!("terms {dir}"), "Không lưu được thuật ngữ (glossary-user.csv)", cx, move || {
                let (backend, dir, terms) = (backend.clone(), dir.clone(), terms.clone());
                async move { backend.save_user_glossary(dir, terms).await }
            })
        });
    }

    fn put(&mut self, id: String, edit: Option<OverrideItem>, undo: &mut Undo) {
        let before = match &edit {
            Some(edit) => self.paragraphs.insert(id.clone(), edit.clone()),
            None => self.paragraphs.remove(&id),
        };
        self.fates.remove(&id);
        undo.paragraphs.push((id, before, edit));
    }

    fn put_edit(&mut self, paragraph: &Paragraph, text: &str, undo: &mut Undo) -> Result<(), SharedString> {
        if paragraph.key.is_empty() {
            return Err("Đoạn này chưa có khóa nối với lõi (bản dịch cũ); dịch lại để sửa được.".into());
        }
        if let Some(why) = guard::explain(&paragraph.raw_source, text) {
            return Err(why.into());
        }
        let id = self.id_of(paragraph).unwrap_or(&paragraph.id).clone();
        self.put(id, Some(OverrideItem { source_key: paragraph.key.clone(), src_text: paragraph.source.clone(), translation: text.into() }), undo);
        Ok(())
    }

    /// Keeps `text` as the translation of a paragraph, unless the core would refuse it.
    pub fn save(&mut self, paragraph: &Paragraph, text: &str, cx: &mut Context<Self>) -> Result<(), SharedString> {
        self.cannot_edit().map_or(Ok(()), Err)?;
        self.put_edit(paragraph, text, &mut Undo::default())?;
        self.save_paragraphs(cx);
        self.compare(cx);
        Ok(())
    }

    /// Drops the edit of a paragraph: the next rebuild takes the machine's translation.
    pub fn restore(&mut self, paragraph: &Paragraph, cx: &mut Context<Self>) -> Undo {
        let mut undo = Undo::default();
        if self.cannot_edit().is_none()
            && let Some(id) = self.id_of(paragraph).cloned()
        {
            self.put(id, None, &mut undo);
            self.save_paragraphs(cx);
            self.compare(cx);
        }
        undo
    }

    fn put_terms(&mut self, terms: Vec<UserTerm>, source: &str, undo: &mut Undo) {
        let key = norm_term(source);
        let find = |terms: &[UserTerm]| terms.iter().find(|term| norm_term(&term.source) == key).cloned();
        undo.terms.push((key.clone(), find(&self.terms), find(&terms)));
        self.terms = terms;
    }

    /// Gives a term a translation. Gives false when a side is empty or the terms cannot be written.
    pub fn set_term(&mut self, source: &str, target: &str, cx: &mut Context<Self>) -> bool {
        if self.terms_status != Status::Ready {
            return false;
        }
        let Some(terms) = glossary::set(&self.terms, self.base_terms(), source, target) else { return false };
        if terms != self.terms {
            self.terms = terms;
            self.save_terms(cx);
            self.compare(cx);
        }
        true
    }

    fn without_term(&self, source: &str) -> Vec<UserTerm> {
        self.terms.iter().filter(|term| norm_term(&term.source) != norm_term(source)).cloned().collect()
    }

    /// Back to the translation the core found; a term the user added is gone.
    pub fn remove_term(&mut self, source: &str, cx: &mut Context<Self>) {
        if self.terms_status == Status::Ready {
            self.terms = self.without_term(source);
            self.save_terms(cx);
            self.compare(cx);
        }
    }

    // ---------- Rebuilding ----------

    pub fn changes(&self) -> Vec<Change> {
        let edited: Vec<&OverrideItem> = self.edited.iter().filter_map(|id| self.paragraphs.get(id)).collect();
        let restored: Vec<&str> = self.restored.iter().map(String::as_str).collect();
        pending::changes(&self.last_run.map, &edited, &restored, &self.changed_terms, &self.terms, self.base_terms(), &self.last_run.baseline)
    }

    pub fn summary(&self, chosen: &[&Change], basis: &Basis) -> Summary {
        let edited = self.paragraphs.values().map(|edit| edit.source_key.as_str()).collect();
        pending::summarize(&self.last_run.map, chosen, &edited, basis)
    }

    /// Takes changes back to what the PDF has now: of a paragraph an older edit when that is what it shows, of a term the translation the last
    /// run used.
    pub fn cancel(&mut self, changes: &[Change], cx: &mut Context<Self>) -> Undo {
        let mut undo = Undo::default();
        for change in changes {
            match change {
                Change::Paragraph { paragraph, before, restore, .. } => {
                    let machine = self.last_run.baseline.memory.as_ref().and_then(|memory| memory.get(&paragraph.key));
                    let shows_edit = *restore || machine.is_some_and(|machine| strip(machine) != strip(before));
                    if !(shows_edit && self.put_edit(paragraph, before, &mut undo).is_ok())
                        && let Some(id) = self.id_of(paragraph).cloned()
                    {
                        self.put(id, None, &mut undo);
                    }
                }
                Change::Term { source, .. } => {
                    let applied = self.last_run.baseline.applied.as_ref();
                    let old = applied.and_then(|terms| terms.iter().find(|term| norm_term(&term.source) == norm_term(source)));
                    let terms = old.and_then(|old| glossary::set(&self.terms, self.base_terms(), &old.source, &old.target));
                    let terms = terms.unwrap_or_else(|| self.without_term(source));
                    self.put_terms(terms, source, &mut undo);
                }
            }
        }
        self.write(&undo, cx);
        undo
    }

    fn write(&mut self, undo: &Undo, cx: &mut Context<Self>) {
        if !undo.paragraphs.is_empty() {
            self.save_paragraphs(cx);
        }
        if !undo.terms.is_empty() {
            self.save_terms(cx);
        }
        self.compare(cx);
    }

    /// Brings back what was there before `undo` was made. What was changed again since then stays, and gives false.
    pub fn bring_back(&mut self, undo: &Undo, cx: &mut Context<Self>) -> bool {
        let (mut all, mut done) = (true, Undo::default());
        for (id, before, after) in undo.paragraphs.iter().rev() {
            if self.paragraphs.get(id) == after.as_ref() {
                self.put(id.clone(), before.clone(), &mut done);
            } else {
                all = false;
            }
        }
        for (key, before, after) in undo.terms.iter().rev() {
            let at = self.terms.iter().position(|term| norm_term(&term.source) == *key);
            if at.map(|i| &self.terms[i]) != after.as_ref() {
                all = false;
                continue;
            }
            match (at, before) {
                (Some(i), Some(before)) => self.terms[i] = before.clone(),
                (Some(i), None) => drop(self.terms.remove(i)),
                (None, Some(before)) => self.terms.push(before.clone()),
                (None, None) => {}
            }
            done.terms.push((key.clone(), None, None));
        }
        self.write(&done, cx);
        all
    }
}

/// How many other paragraphs change with this one.
pub fn same_source(map: &ParagraphMap, paragraph: &Paragraph) -> usize {
    map.with_key(&paragraph.key).filter(|p| p.id != paragraph.id).count()
}
