//! Searching the text of the document. Results come page by page while the search goes on.

use std::time::Duration;

use desktop_core::library_search::Query;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Subscription, Task, UniformListScrollHandle, Window};

use super::document::Found;
use super::pane::Mark;
use super::sidebar::Tab;
use super::{Reader, Side};
use crate::theme::ReaderColors;

/// The search starts this long after the last key.
const AFTER_TYPING: Duration = Duration::from_millis(250);

/// Pages searched before the results so far show.
const PAGES_AT_ONCE: usize = 12;

pub(super) struct Find {
    pub input: Entity<InputState>,
    /// What the results are for, empty before the first search.
    pub query: String,
    pub results: Vec<Found>,
    pub active: Option<usize>,
    pub running: bool,
    pub list: UniformListScrollHandle,
    side: Side,
    task: Task<()>,
}

impl Find {
    pub fn new(subscriptions: &mut Vec<Subscription>, window: &mut Window, cx: &mut Context<Reader>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Từ hoặc cụm từ").clean_on_escape());
        subscriptions.push(cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
            InputEvent::Change => this.find(AFTER_TYPING, cx),
            InputEvent::PressEnter { shift, .. } => {
                if this.find.query == this.find.typed(cx) {
                    this.find_step(!shift, cx);
                } else {
                    this.find(Duration::ZERO, cx);
                }
            }
            _ => {}
        }));
        Self {
            input,
            query: String::new(),
            results: Vec::new(),
            active: None,
            running: false,
            list: UniformListScrollHandle::new(),
            side: Side::Translation,
            task: Task::ready(()),
        }
    }

    pub fn side(&self) -> Side {
        self.side
    }

    fn typed(&self, cx: &Context<Reader>) -> String {
        self.input.read(cx).value().trim().to_owned()
    }

    fn clear(&mut self) {
        self.query.clear();
        self.results.clear();
        self.active = None;
        self.running = false;
        self.task = Task::ready(());
    }

    /// The file of one side changed: what was found there is gone.
    pub fn forget(&mut self, side: Side) {
        if self.side == side {
            self.clear();
        }
    }

    pub fn marks(&self, colors: &ReaderColors) -> impl Iterator<Item = Mark> + use<'_> {
        let (found, now) = (colors.found, colors.found_now);
        self.results.iter().enumerate().map(move |(i, place)| Mark {
            uncertain: false,
            page: place.page,
            boxes: place.boxes.clone(),
            color: if Some(i) == self.active { now } else { found },
        })
    }
}

impl Reader {
    /// Shows the search tab with the caret in it.
    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_focus_mode(false, cx);
        self.panel.open(Tab::Find, cx);
        self.find.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    pub fn find_in(&mut self, side: Side, cx: &mut Context<Self>) {
        if self.find.side != side {
            self.find.side = side;
            self.find(Duration::ZERO, cx);
        }
    }

    fn find(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let typed = self.find.typed(cx);
        self.find.clear();
        cx.notify();
        if !self.document.is_translated() {
            self.find.side = Side::Source;
        }
        let side = self.find.side;
        let Some(document) = self.pane(side).read(cx).document().cloned() else { return };
        if Query::new(&typed).is_none() {
            return;
        }
        self.find.running = true;
        self.find.task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            // The first place from here on, as when searching with the eyes.
            let Ok(from) = this.update(cx, |this, cx| {
                this.find.query = typed.clone();
                this.pane(side).read(cx).reading_page()
            }) else {
                return;
            };
            let pages = document.pages().len();
            for start in (0..pages).step_by(PAGES_AT_ONCE) {
                let (document, typed) = (document.clone(), typed.clone());
                let found = cx.background_spawn(async move {
                    let mut found = Vec::new();
                    let Some(query) = Query::new(&typed) else { return found };
                    for page in start..(start + PAGES_AT_ONCE).min(pages) {
                        match document.find(page, &query) {
                            Ok(places) => found.extend(places),
                            Err(error) => eprintln!("page {}: cannot search it: {error:#}", page + 1),
                        }
                    }
                    found
                });
                let found = found.await;
                let done = start + PAGES_AT_ONCE >= pages;
                let went = this.update(cx, |this, cx| {
                    this.find.results.extend(found);
                    this.find.running = !done;
                    if this.find.active.is_none() {
                        let next = this.find.results.iter().position(|place| place.page >= from);
                        if let Some(i) = next.or(done.then_some(0)).filter(|i| *i < this.find.results.len()) {
                            this.show_found(i, cx);
                        }
                    }
                    cx.notify();
                });
                if went.is_err() {
                    return;
                }
            }
        });
    }

    pub fn found(&self) -> &[Found] {
        &self.find.results
    }

    /// The place being looked at.
    pub fn found_at(&self) -> Option<usize> {
        self.find.active
    }

    pub fn is_searching(&self) -> bool {
        self.find.running
    }

    /// The next or the previous place, round the end.
    pub fn find_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.find.results.len();
        if let Some(active) = self.find.active.filter(|_| count > 0) {
            self.show_found(if forward { (active + 1) % count } else { (active + count - 1) % count }, cx);
        }
    }

    pub fn show_found(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(place) = self.find.results.get(index) else { return };
        let (side, page, area) = (self.find.side, place.page, super::geometry::union(&place.boxes));
        self.find.active = Some(index);
        self.find.list.scroll_to_item(index, gpui_kit::ScrollStrategy::Center);
        if self.solo().is_some_and(|solo| solo != side) {
            self.show_side(Some(side), cx);
        }
        let pane = self.pane(side).clone();
        if let Some(top) = area.and_then(|area| pane.read(cx).reveal(page, area)) {
            pane.update(cx, |pane, cx| pane.scroll_to(top, cx));
            // The other side comes along, to the same place.
            self.sync.lead(side);
        }
        cx.notify();
    }
}
