//! The models of a run as the steps use them: one question, one answer, from an ordinary thread. A call ends at once when the user stops the
//! run, and the provider's call with it.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::blocking::Blocking;
use crate::gateway::Gateways;
use crate::glossary::Ask;
use crate::llm::{Llm, LlmError, Options, Usage};
use crate::runs;
use crate::settings::Settings;
use crate::translator::Model;

/// A call is tried so often before its error counts.
const ATTEMPTS: u32 = 3;
/// A paragraph without an answer fails the whole run, so the translation is more patient with a provider that is down for a moment.
const DRAFT_ATTEMPTS: u32 = 5;

#[derive(Clone)]
pub struct Calls {
    llm: Arc<Llm>,
    blocking: Blocking,
}

impl Calls {
    fn complete(&self, prompt: &str) -> Result<String, LlmError> {
        let messages = [json!({"role": "user", "content": prompt})];
        let answer = self.blocking.wait(self.llm.complete(&messages, Options::default())).unwrap_or_else(|_| Err(LlmError::cancelled()))?;
        Ok(answer.0)
    }

    pub fn model(&self) -> Model {
        let calls = self.clone();
        Arc::new(move |prompt| calls.complete(prompt))
    }
}

impl Ask for Calls {
    fn ask(&self, prompt: &str) -> Result<String, LlmError> {
        self.blocking.wait(self.llm.ask(prompt, 0.0)).unwrap_or_else(|_| Err(LlmError::cancelled()))
    }
    fn model(&self) -> &str {
        &self.llm.model
    }
    fn usage(&self) -> Usage {
        self.llm.usage()
    }
    fn failed_calls(&self) -> u64 {
        self.llm.failed_calls()
    }
}

/// The models of a run's three passes; each counts its own tokens and money.
#[derive(Clone)]
pub struct Models {
    pub glossary: Calls,
    pub draft: Calls,
    pub review: Calls,
}

impl Models {
    pub fn new(settings: &Settings, gateways: &Arc<Gateways>, blocking: &Blocking) -> Result<Self, LlmError> {
        let calls = |model: &str, qps, attempts| -> Result<Calls, LlmError> {
            let llm = Llm::new(gateways, model, settings.api_base.as_deref(), qps, attempts)?;
            Ok(Calls { llm: Arc::new(llm), blocking: blocking.clone() })
        };
        Ok(Self {
            glossary: calls(&settings.glossary_model, settings.qps, ATTEMPTS)?,
            draft: calls(&settings.model, settings.qps, DRAFT_ATTEMPTS)?,
            review: calls(&settings.review_model, 0.0, ATTEMPTS)?, // one follows each draft, which keeps to the rate
        })
    }

    pub fn usage(&self) -> Vec<(&'static str, Usage)> {
        let calls = [&self.glossary, &self.draft, &self.review];
        runs::PASSES.into_iter().zip(calls.map(|calls| calls.llm.usage())).collect()
    }

    /// The money spent so far.
    pub fn cost(&self) -> Value {
        runs::cost(self.usage().iter().map(|(_, usage)| usage))
    }
}
