//! The documents of the library: translated or opened in the app. Every screen reads this one copy of the file.

pub mod hero;
pub mod model;
pub mod screen;

use std::sync::Arc;

use desktop_core::recents::RecentView;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Global, SharedString, Subscription, Task};

use crate::queue::{Queue, QueueEvent};
use crate::state::AppState;
use model::DocView;

pub struct Library {
    /// `None` until the file was read.
    entries: Option<Arc<Vec<RecentView>>>,
    /// How many highlights the documents have together.
    notes: usize,
    reading: Task<()>,
    failed: Option<SharedString>,
    _ended: Subscription,
}

struct GlobalLibrary(Entity<Library>);

impl Global for GlobalLibrary {}

impl Library {
    /// Makes the one library of the app, after its queue. It is not read until `read`.
    pub fn init(cx: &mut App) {
        let library = cx.new(|cx| {
            let ended = cx.subscribe(&Queue::global(cx), |this: &mut Self, _, QueueEvent::Ended(_), cx| this.read(cx));
            Self { entries: None, notes: 0, reading: Task::ready(()), failed: None, _ended: ended }
        });
        cx.set_global(GlobalLibrary(library));
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalLibrary>().0.clone()
    }

    /// Reads the file again, after everything that waits to be written. Only the last reading counts.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let reading = state.read(cx).run_after_saves(async move {
            let entries = backend.list_recents().await?;
            let notes = backend.list_all_notes().await.map_or(0, |all| all.iter().map(|document| document.highlights.len()).sum());
            Ok((entries, notes))
        });
        self.reading = cx.spawn(async move |this, cx| {
            let read = reading.await;
            let _ = this.update(cx, |this, cx| {
                match read {
                    Ok((entries, notes)) => (this.entries, this.notes, this.failed) = (Some(Arc::new(entries)), notes, None),
                    Err(why) => this.failed = Some(why.into()),
                }
                cx.notify();
            });
        });
    }

    /// As before the file was read.
    #[cfg(test)]
    pub fn forget(&mut self, cx: &mut Context<Self>) {
        (self.entries, self.reading) = (None, Task::ready(()));
        cx.notify();
    }

    pub fn is_read(&self) -> bool {
        self.entries.is_some()
    }

    pub fn failed(&self) -> Option<&SharedString> {
        self.failed.as_ref()
    }

    pub fn entries(&self) -> &[RecentView] {
        self.entries.as_ref().map_or(&[], |entries| entries)
    }

    pub fn get(&self, pdf: &str) -> Option<&RecentView> {
        self.entries().iter().find(|view| view.entry.pdf == pdf)
    }

    pub fn notes(&self) -> usize {
        self.notes
    }

    /// Every document with what there is to say about it now.
    pub fn views(cx: &App) -> Vec<DocView> {
        let queue = Queue::global(cx).read(cx);
        Self::global(cx).read(cx).entries().iter().map(|view| DocView::new(view, queue.jobs())).collect()
    }
}
