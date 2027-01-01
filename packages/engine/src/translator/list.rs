//! Short texts that do not come from BabelDOC, such as the titles of a contents page: many of them go in one request.

use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use super::Translator;
use crate::json::text;
use crate::llm::LlmError;
use crate::review::requests::parse_json_array;

/// The answers of the model in the order of the ids from 0; `None` when one is missing.
fn answers(answer: &str, count: usize) -> Option<Vec<String>> {
    let mut found = vec![String::new(); count];
    for item in parse_json_array(answer)? {
        let id = item.get("id").map(text).and_then(|id| id.parse::<usize>().ok());
        if let (Some(place), Some(output)) = (id.and_then(|id| found.get_mut(id)), item.get("output").and_then(Value::as_str)) {
            let output = one_line(output);
            if !output.is_empty() {
                *place = output;
            }
        }
    }
    found.iter().all(|output| !output.is_empty()).then_some(found)
}

fn one_line(text: &str) -> String {
    crate::text::one_line(&text.nfc().collect::<String>())
}

impl Translator {
    /// A translation that needs no model: of the user, of an unfinished run, or from the memory.
    pub fn known_line(&self, source: &str) -> Option<String> {
        let (translation, origin) = self.known(source)?;
        self.count(origin, 1);
        Some(one_line(&translation))
    }

    /// Whether what one request translated is found by [`Self::known_line`] afterwards.
    pub fn keeps_translations(&self) -> bool {
        self.setup.resume.is_some() || self.setup.replay
    }

    /// Drafts and reviews `sources` with one request, which lists them in BabelDOC's form with ids from 0. `None` when there is no usable
    /// answer; an error is returned when it ends the run.
    pub fn translate_lines(&self, sources: &[&str], request: &str) -> Result<Option<Vec<String>>, LlmError> {
        self.count("llm_items", sources.len());
        let draft = match self.complete(&self.setup.draft, request) {
            Ok(draft) => draft,
            Err(error) if error.stops_run() => return Err(error),
            Err(error) => {
                if let Some(former) = self.take_former(sources, &error) {
                    return Ok(Some(former.iter().map(|line| one_line(line)).collect()));
                }
                self.fail(sources.iter().map(|source| (*source).to_owned()), &error);
                return Ok(None);
            }
        };
        let drafted = answers(&draft, sources.len());
        let mut reviewed = None;
        if drafted.is_some() && self.setup.review.is_some() {
            reviewed = match self.review_batch(request, request, &draft) {
                Ok(reviewed) => reviewed.and_then(|answer| answers(&answer, sources.len())),
                Err(error) if error.stops_run() => return Err(error),
                Err(_) => None, // a failed review does not spoil the draft
            };
        }
        let Some(found) = reviewed.or(drafted) else { return Ok(None) };
        for (source, translation) in sources.iter().zip(&found) {
            self.remember(source, translation);
        }
        self.keep()?;
        Ok(Some(found))
    }
}
