//! The calls for one request: the draft, a second try for paragraphs that lost a placeholder or a number, and the review.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::Translator;
use crate::json::{indented, line, text};
use crate::llm::LlmError;
use crate::memory::source_key;
use crate::number_check::missing_numbers;
use crate::polish::repair_from_japanese;
use crate::review::guards::{NUMBER, STRICT, refusal};
use crate::review::prompt;
use crate::review::requests::{Kind, outputs, parse_json_array, source_of_single, sources_of_batch, split_batch, with_items, without_cjk_spaces};
use crate::text::strip;

/// What a translation lost of its paragraph.
#[derive(Default)]
struct Faults {
    placeholders: Vec<String>,
    numbers: Vec<String>,
}

impl Faults {
    fn is_empty(&self) -> bool {
        self.placeholders.is_empty() && self.numbers.is_empty()
    }
}

static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{v\d+\}").expect("a valid pattern"));

fn placeholders(text: &str) -> Vec<String> {
    PLACEHOLDER.find_iter(text).map(|found| found.as_str().to_owned()).collect()
}

/// The reminder that goes with the second try.
fn reminder(faults: &[Faults], source_lang: &str) -> String {
    let placeholders: BTreeSet<&str> = faults.iter().flat_map(|faults| &faults.placeholders).map(String::as_str).collect();
    let mut numbers: Vec<&str> = Vec::new();
    for number in faults.iter().flat_map(|faults| &faults.numbers) {
        if !numbers.contains(&number.as_str()) {
            numbers.push(number);
        }
    }
    let mut note = String::new();
    if !placeholders.is_empty() {
        let placeholders = placeholders.into_iter().collect::<Vec<_>>().join(", ");
        note += &format!(
            "\n\nLƯU Ý: lần dịch trước làm mất placeholder {placeholders}. Giữ nguyên MỌI placeholder dạng {{vN}} và thẻ <style> của nguồn, \
             đúng chỗ tương ứng trong câu dịch."
        );
    }
    if !numbers.is_empty() {
        let units = if source_lang == "ja" { " (万 là mười nghìn, 億 là một trăm triệu)." } else { "." };
        note += &format!(
            "\n\nLƯU Ý: lần dịch trước làm sai hoặc mất các số sau của nguồn: {}. Giữ đúng giá trị của MỌI số, kể cả khi đổi đơn vị{units}",
            numbers.join("; ")
        );
    }
    note
}

impl Translator {
    /// Drafts and reviews one request.
    pub(super) fn translate(&self, request: &str, kind: Kind) -> Result<String, LlmError> {
        let japanese = self.setup.source_lang == "ja";
        // only the text the models get changes; keys and guards follow `request`
        let sent = if japanese { without_cjk_spaces(request) } else { request.to_owned() };
        let mut answer = self.complete(&self.setup.draft, &sent)?;
        if strip(&answer).is_empty() {
            self.count("passthrough", 1);
            return Ok(answer);
        }
        answer = self.without_faults(&sent, kind, answer)?;
        match &self.setup.review {
            None => self.count("passthrough", 1),
            Some(_) => {
                let reviewed = match kind {
                    Kind::Batch => self.review_batch(request, &sent, &answer),
                    Kind::Single => self.review_single(request, &sent, &answer),
                };
                self.count("reviewed", 1);
                match reviewed {
                    Ok(reviewed) => answer = reviewed.unwrap_or(answer),
                    Err(error) if error.stops_run() => return Err(error),
                    Err(_) => {} // a failed review does not spoil the translation
                }
            }
        }
        if japanese && !strip(&answer).is_empty() {
            answer = self.polish(request, kind, answer);
        }
        Ok(answer)
    }

    /// Numbers are compared only with the review off: with it on, the reviewer and the guard look after them.
    fn faults(&self, source: &str, translation: &str) -> Faults {
        let mut there = placeholders(translation);
        let mut lost = placeholders(source);
        lost.retain(|token| match there.iter().position(|other| other == token) {
            Some(at) => {
                there.swap_remove(at);
                false
            }
            None => true,
        });
        lost.sort_unstable();
        if self.setup.review.is_some() || self.is_reference(source) {
            return Faults { placeholders: lost, numbers: Vec::new() };
        }
        let lang = &self.setup.source_lang;
        // what `polish` repairs by itself needs no second call
        let repaired = (lang == "ja").then(|| repair_from_japanese(source, translation).0);
        Faults { placeholders: lost, numbers: missing_numbers(source, repaired.as_deref().unwrap_or(translation), lang) }
    }

    /// The new translation of a paragraph when it has every placeholder and, where a number was the fault, every number; else the old one.
    fn better(&self, source: &str, old: &str, new: String, fault: &Faults) -> String {
        let left = self.faults(source, &new);
        let allowed = if fault.placeholders.is_empty() { 0 } else { fault.numbers.len() };
        if !left.placeholders.is_empty() || left.numbers.len() > allowed {
            return old.to_owned();
        }
        if !fault.numbers.is_empty() && left.numbers.is_empty() {
            self.count("number_fixed", 1);
            let reason = format!("retranslated, numbers differed from source: {}", fault.numbers.join("; "));
            self.log_change(Some(&reason), source, old, &new, true);
        }
        new
    }

    /// A model sometimes drops placeholders (exponents, formulas, footnote marks), and that text vanishes from the translation, or gets a
    /// number wrong. Those paragraphs are translated once more, with a reminder.
    fn without_faults(&self, request: &str, kind: Kind, draft: String) -> Result<String, LlmError> {
        let retry = match kind {
            Kind::Single => self.retry_single(request, &draft),
            Kind::Batch => self.retry_batch(request, &draft),
        };
        match retry {
            Ok(better) => Ok(better.unwrap_or(draft)),
            Err(error) if error.stops_run() => Err(error), // the next run translates the paragraph again
            Err(_) => Ok(draft),
        }
    }

    fn count_retries(&self, faults: &[Faults]) {
        for (counter, count) in [
            ("placeholder_retries", faults.iter().filter(|faults| !faults.placeholders.is_empty()).count()),
            ("number_retries", faults.iter().filter(|faults| !faults.numbers.is_empty()).count()),
        ] {
            if count > 0 {
                self.count(counter, count);
            }
        }
    }

    fn retry_single(&self, request: &str, draft: &str) -> Result<Option<String>, LlmError> {
        let source = source_of_single(request);
        let faults = [self.faults(source, draft)];
        if faults[0].is_empty() {
            return Ok(None);
        }
        self.count_retries(&faults);
        let new = self.complete(&self.setup.draft, &(request.to_owned() + &reminder(&faults, &self.setup.source_lang)))?;
        Ok(Some(self.better(source, draft, new, &faults[0])))
    }

    fn retry_batch(&self, request: &str, draft: &str) -> Result<Option<String>, LlmError> {
        let (Some(batch), Some(mut items)) = (split_batch(request), parse_json_array(draft)) else { return Ok(None) };
        let Some(drafts) = outputs(&items).filter(|drafts| !drafts.is_empty()) else { return Ok(None) };
        let sources = sources_of_batch(request);
        let source = |id: &str| sources.get(id).and_then(Value::as_str).unwrap_or_default();
        let found = drafts.iter().map(|(id, draft)| (id.as_str(), self.faults(source(id), draft))).filter(|(_, faults)| !faults.is_empty());
        let (ids, faults): (Vec<&str>, Vec<Faults>) = found.unzip();
        if ids.is_empty() {
            return Ok(None);
        }
        self.count_retries(&faults);
        let wrong: Vec<Value> = batch.items.into_iter().filter(|item| ids.contains(&text(&item["id"]).as_str())).collect();
        let prompt = with_items(request, &wrong) + &reminder(&faults, &self.setup.source_lang);
        let answer = parse_json_array(&self.complete(&self.setup.draft, &prompt)?).unwrap_or_default();
        for new in answer.iter().filter_map(|item| outputs(std::slice::from_ref(item))?.pop()) {
            let Some(at) = ids.iter().position(|id| *id == new.0) else { continue };
            for (item, (_, old)) in items.iter_mut().zip(&drafts).filter(|(_, (id, _))| *id == new.0) {
                item["output"] = self.better(source(&new.0), old, new.1.clone(), &faults[at]).into();
            }
        }
        Ok(Some(line(&items.into())))
    }

    fn log_change(&self, reason: Option<&str>, source: &str, draft: &str, last: &str, with_size: bool) {
        let mut review = json!({"ts": null, "status": "changed"});
        if let Some(reason) = reason {
            review["reason"] = reason.into();
        }
        review["source_key"] = source_key(&self.as_before(source)).into();
        review["draft"] = draft.into();
        review["final"] = last.into();
        if with_size {
            review["src_chars"] = source.chars().count().into();
        }
        self.log_review(review);
    }

    fn log_refusal(&self, reason: &str, source: &str, draft: &str, edited: &str) {
        self.log_review(json!({
            "ts": null, "status": "rejected", "reason": reason, "source_key": source_key(&self.as_before(source)), "draft": draft, "edited": edited,
        }));
    }

    fn review(&self, is_batch: bool, sent: &str, draft: &str) -> Result<String, LlmError> {
        let Some(model) = &self.setup.review else { return Ok(String::new()) };
        self.complete(model, &prompt(&self.setup.source_lang, is_batch, sent, draft))
    }

    /// The reviewed translation, or `None` when the draft stays. `sent` is the request as the models get it.
    fn review_single(&self, request: &str, sent: &str, draft: &str) -> Result<Option<String>, LlmError> {
        let source = source_of_single(request);
        if self.is_reference(source) {
            self.count("reviewed_items", 1);
            if strip(draft) == source {
                return Ok(None);
            }
            self.count("changed_items", 1);
            self.count("changed", 1);
            self.log_change(Some("reference kept verbatim"), source, draft, source, false);
            return Ok(Some(source.to_owned()));
        }
        let edited = self.review(false, sent, draft)?;
        let edited = strip(&edited);
        self.count("reviewed_items", 1);
        if edited.is_empty() || edited == strip(draft) {
            return Ok(None);
        }
        if let Some(reason) = refusal(source, draft, edited, &self.setup.source_lang) {
            self.log_refusal(&reason, source, draft, edited);
            self.count("rejected", 1);
            return Ok(None);
        }
        self.count("changed_items", 1);
        self.count("changed", 1);
        self.log_change(None, source, draft, edited, true);
        Ok(Some(edited.to_owned()))
    }

    /// As [`Self::review_single`], for the JSON lists of a batch.
    pub(super) fn review_batch(&self, request: &str, sent: &str, draft: &str) -> Result<Option<String>, LlmError> {
        let items = parse_json_array(draft).filter(|items| !items.is_empty());
        let Some((items, drafts)) = items.and_then(|items| outputs(&items).map(|drafts| (items, drafts))) else {
            self.count("rejected", 1);
            return Ok(None);
        };
        let listed: Value = items.clone().into();
        let answer = self.review(true, sent, &indented(&listed, 1))?;
        let Some(edits) = parse_json_array(&answer).filter(|edits| !edits.is_empty()) else {
            self.count("rejected", 1);
            return Ok(None);
        };
        let edited_of = |id: &str| {
            let of_id = edits.iter().rev().find(|edit| edit.is_object() && text(&edit["id"]) == id)?;
            Some(strip(&of_id.get("output").map(text).unwrap_or_default()).to_owned())
        };
        let sources = sources_of_batch(request);
        self.count("reviewed_items", items.len());
        let (mut last, mut changed, mut outcomes) = (Vec::new(), 0, Vec::new());
        for (item, (id, draft)) in items.iter().zip(&drafts) {
            let source = sources.get(id).and_then(Value::as_str).unwrap_or_default();
            let mut keep = |output: &str| last.push(json!({"id": item["id"], "output": output}));
            if self.is_reference(source) {
                if strip(draft) != strip(source) {
                    self.log_change(Some("reference kept verbatim"), source, draft, source, false);
                    changed += 1;
                }
                keep(source);
                continue;
            }
            let has_digit = NUMBER.is_match(&STRICT.replace_all(source, " "));
            let edited = edited_of(id).filter(|edited| !edited.is_empty() && edited != strip(draft));
            let refused = edited.as_deref().and_then(|edited| refusal(source, draft, edited, &self.setup.source_lang));
            let is_changed = edited.is_some() && refused.is_none();
            outcomes.push(json!({"src_chars": source.chars().count(), "has_digit": has_digit, "changed": is_changed}));
            match (edited, refused) {
                (Some(edited), None) => {
                    keep(&edited);
                    changed += 1;
                    self.log_change(None, source, draft, &edited, true);
                }
                (edited, refused) => {
                    if let (Some(edited), Some(reason)) = (edited, refused) {
                        self.log_refusal(&reason, source, draft, &edited);
                    }
                    keep(draft);
                }
            }
        }
        // every reviewed paragraph, also unchanged ones: data for a rule that reviews only some
        self.log_review(json!({"ts": null, "status": "items", "items": outcomes}));
        self.count("changed_items", changed);
        self.count("changed", changed);
        Ok((changed > 0).then(|| line(&last.into())))
    }

    /// Repairs what goes wrong again and again in translations from Japanese.
    fn polish(&self, request: &str, kind: Kind, answer: String) -> String {
        let repair = |source: &str, translation: &str| {
            if source.is_empty() || strip(translation) == strip(source) {
                return translation.to_owned(); // reference entries stay as they are
            }
            let (repaired, reasons) = repair_from_japanese(source, translation);
            if !reasons.is_empty() {
                self.log_change(Some(&reasons.join("; ")), source, translation, &repaired, true);
            }
            repaired
        };
        if kind == Kind::Single {
            return repair(source_of_single(request), &answer);
        }
        let Some(mut items) = parse_json_array(&answer).filter(|items| !items.is_empty()) else { return answer };
        let Some(drafts) = outputs(&items) else { return answer };
        let (sources, before) = (sources_of_batch(request), items.clone());
        for (item, (id, translation)) in items.iter_mut().zip(&drafts) {
            item["output"] = repair(sources.get(id).and_then(Value::as_str).unwrap_or_default(), translation).into();
        }
        if items == before { answer } else { line(&items.into()) }
    }
}
