//! Stand-ins for the model, and the requests BabelDOC would write.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::glossary::Ask;
use crate::json::{indented, line};
use crate::llm::{LlmError, Usage};
use crate::memory::source_key;
use crate::review::requests::{BATCH_MARKER, SINGLE_MARKER, kind_of, source_of_single, sources_of_batch};
use crate::review::requests::{Kind, parse_json_array};
use crate::translator::Model;

pub fn error(message: &str, code: &str) -> LlmError {
    LlmError { message: message.into(), code: Some(code.into()), retry_after: None }
}

/// Gives its answers in turn, and keeps the prompts it got.
#[derive(Default)]
pub struct Script {
    answers: Mutex<VecDeque<Result<String, LlmError>>>,
    prompts: Mutex<Vec<String>>,
}

impl Script {
    pub fn new(answers: impl IntoIterator<Item = Result<String, LlmError>>) -> Arc<Self> {
        Arc::new(Self { answers: Mutex::new(answers.into_iter().collect()), prompts: Mutex::default() })
    }

    pub fn of(answers: &[&str]) -> Arc<Self> {
        Self::new(answers.iter().map(|answer| Ok((*answer).to_owned())))
    }

    pub fn model(self: &Arc<Self>) -> Model {
        let script = self.clone();
        Arc::new(move |prompt| script.answer(prompt))
    }

    fn answer(&self, prompt: &str) -> Result<String, LlmError> {
        self.prompts.lock().unwrap().push(prompt.to_owned());
        self.answers.lock().unwrap().pop_front().expect("the model was called more often than expected")
    }

    pub fn prompts(&self) -> Vec<String> {
        self.prompts.lock().unwrap().clone()
    }

    pub fn calls(&self) -> usize {
        self.prompts().len()
    }
}

impl Ask for Script {
    fn ask(&self, prompt: &str) -> Result<String, LlmError> {
        self.answer(prompt)
    }
    fn model(&self) -> &str {
        "fake/model"
    }
    fn usage(&self) -> Usage {
        Usage { calls: self.calls() as u64, ..Usage::default() }
    }
    fn failed_calls(&self) -> u64 {
        0
    }
}

/// Answers every paragraph with "VI:" and its text, without those of `skipped` ids, and keeps the prompts.
pub fn echo(skipped: &'static [&'static str]) -> (Model, Arc<Mutex<Vec<String>>>) {
    let prompts = Arc::<Mutex<Vec<String>>>::default();
    let seen = prompts.clone();
    let model = move |prompt: &str| {
        seen.lock().unwrap().push(prompt.to_owned());
        Ok(match kind_of(prompt) {
            Some(Kind::Batch) => {
                let sources = sources_of_batch(prompt).into_iter().filter(|(id, _)| !skipped.contains(&id.as_str()));
                line(&sources.map(|(id, source)| json!({"id": id, "output": format!("VI:{}", source.as_str().unwrap())})).collect())
            }
            Some(Kind::Single) => format!("VI:{}", source_of_single(prompt)),
            None => "ok".into(),
        })
    };
    (Arc::new(model), prompts)
}

pub fn batch_of(items: &Value) -> String {
    format!("Luật...\n\n{BATCH_MARKER}\n\n{}", indented(items, 2))
}

/// A batch with the ids 0, 1, 2...
pub fn batch(texts: &[&str]) -> String {
    batch_of(&texts.iter().enumerate().map(|(id, text)| json!({"id": id, "input": text, "layout_label": "text"})).collect())
}

pub fn single(text: &str) -> String {
    format!("Luật...\n\n{SINGLE_MARKER}\n\n{text}")
}

/// The model's answer to a batch with the ids 0, 1, 2...
pub fn answers(texts: &[&str]) -> String {
    line(&texts.iter().enumerate().map(|(id, text)| json!({"id": id, "output": text})).collect())
}

/// The outputs of an answer, in order.
pub fn outputs(answer: &str) -> Vec<String> {
    parse_json_array(answer).unwrap().iter().map(|item| item["output"].as_str().unwrap().to_owned()).collect()
}

pub fn key(text: &str) -> String {
    source_key(text)
}
