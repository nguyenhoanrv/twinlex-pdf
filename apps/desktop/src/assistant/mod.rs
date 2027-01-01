//! The assistant that explains a passage and answers questions about a document. The core answers; its events come here and go to the answer they
//! belong to.

pub mod answer;
pub mod chat;
pub mod search;

use std::collections::HashMap;

use answer::Answer;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Global, WeakEntity};
use serde_json::Value;

use crate::inbox::Inbox;
use crate::state::AppState;

pub struct Assistant {
    words: Inbox<Value>,
    /// The answers that are not over.
    open: HashMap<String, WeakEntity<Answer>>,
}

struct GlobalAssistant(Entity<Assistant>);

impl Global for GlobalAssistant {}

impl Assistant {
    /// After the state of the app, whose backend sends the events.
    pub fn init(cx: &mut App) {
        let words = AppState::global(cx).update(cx, |state, _| state.take_assist_words());
        let assistant = cx.new(|cx| {
            let mut this = Self { words, open: HashMap::new() };
            this.words.deliver(cx, Self::told);
            this
        });
        cx.set_global(GlobalAssistant(assistant));
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalAssistant>().0.clone()
    }

    /// Takes what came since the last time, in tests.
    #[cfg(test)]
    pub fn hear(&mut self, cx: &mut Context<Self>) {
        for word in self.words.hear() {
            self.told(word, cx);
        }
    }

    fn listen(&mut self, id: String, answer: WeakEntity<Answer>) {
        self.open.retain(|_, answer| answer.upgrade().is_some());
        self.open.insert(id, answer);
    }

    /// Lines without an id are about the process; every question it had is told so in an event of its own.
    fn told(&mut self, line: Value, cx: &mut Context<Self>) {
        let Some(id) = line["id"].as_str() else { return };
        let Some(answer) = self.open.get(id).and_then(WeakEntity::upgrade) else { return };
        let over = answer.update(cx, |answer, cx| {
            answer.told(&line["event"], cx);
            !answer.is_open()
        });
        if over {
            self.open.remove(id);
        }
    }
}
