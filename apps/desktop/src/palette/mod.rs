//! The box that opens documents, finds words in the whole library, and runs commands.

pub mod commands;

use std::rc::Rc;
use std::time::Duration;

use desktop_core::library_search::{Query, SearchHit};
use gpui_kit::assets::IconName;
use gpui_kit::component::command::{Command as Box, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{ActiveTheme as _, Icon, IndexPath, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, EventEmitter, FontWeight, HighlightStyle, SharedString, StyledText, Subscription, Task, TestSupportExt as _, Window, div, px};

use crate::library::Library;
use crate::library::hero::page_strip;
use crate::library::model::{DocView, file_name};
use crate::page_pictures::{PagePictures, Shot, page_frame};
use crate::state::AppState;
use crate::theme::{ReaderColors, SERIF};
use commands::{Command, Group};

const MOST_DOCUMENTS: usize = 7;
const MOST_HITS: usize = 6;
/// A shorter query is in too many paragraphs to be useful.
const SHORTEST_QUERY: usize = 3;
/// The library is searched this long after the last key.
const WAIT: Duration = Duration::from_millis(150);
/// A narrower window has no room for the picture.
const WITH_PEEK: f32 = 760.0;
const PEEK: f32 = 198.0;

#[derive(Clone, Debug)]
pub enum PaletteEvent {
    Open { pdf: String },
    /// A paragraph with the words that were looked for.
    Hit(SearchHit),
    Run(commands::Run),
}

#[derive(Clone)]
enum Pick {
    Document(Rc<DocView>),
    Hit(Rc<SearchHit>),
    Command(Command),
}

pub struct Palette {
    state: Entity<CommandState>,
    documents: Vec<Rc<DocView>>,
    commands: Vec<Command>,
    query: String,
    hits: Vec<Rc<SearchHit>>,
    searching: Task<()>,
    /// What stands beside the list.
    selected: Option<Pick>,
    pictures: Entity<PagePictures>,
    _drawn: Subscription,
}

impl EventEmitter<PaletteEvent> for Palette {}

/// `text` has `query`, without accents when it was typed without any. An empty query is in everything.
fn has(text: &str, query: &str) -> bool {
    Query::new(query).is_none_or(|query| query.find(text).is_some())
}

/// Shows the palette over the window. The caller hears of what was picked, after it closed.
pub fn open(commands: Vec<Command>, window: &mut Window, cx: &mut App) -> Entity<Palette> {
    let palette = cx.new(|cx| Palette::new(commands, window, cx));
    let view = palette.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        let closed = view.clone();
        dialog
            .w(px(780.0))
            .p_0()
            .bg(cx.theme().popover)
            .close_button(false)
            .margin_top(window.viewport_size().height * 0.12)
            .on_close(move |_, window, cx| closed.update(cx, |this, cx| this.release(window, cx)))
            .child(view.clone())
    });
    let state = palette.read(cx).state.clone();
    window.defer(cx, move |window, cx| state.update(cx, |state, cx| state.focus(window, cx)));
    palette
}

impl Palette {
    fn new(commands: Vec<Command>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pictures = cx.new(|_| PagePictures::new(20));
        let drawn = cx.observe(&pictures, |_, _, cx| cx.notify());
        let documents = Library::views(cx).into_iter().filter(|doc| doc.pdf_exists).map(Rc::new).collect();
        let mut this = Self {
            state: cx.new(|cx| CommandState::new(window, cx)),
            documents,
            commands,
            query: String::new(),
            hits: Vec::new(),
            searching: Task::ready(()),
            selected: None,
            pictures,
            _drawn: drawn,
        };
        this.selected = this.groups().first().and_then(|(_, picks)| picks.first().cloned());
        this
    }

    fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pictures.update(cx, |pictures, cx| pictures.clear(window, cx));
    }

    /// What matches, under its headings. Places in this list are the ones the kit reports.
    fn groups(&self) -> Vec<(&'static str, Vec<Pick>)> {
        let named = |doc: &&Rc<DocView>| {
            let entry = &doc.entry;
            has(&format!("{} {} {}", doc.title, entry.title.as_deref().unwrap_or_default(), file_name(&entry.pdf)), &self.query)
        };
        let commands = |group: Group| {
            let named = move |command: &&Command| command.group == group && has(&if group == Group::Go { format!("đi tới {}", command.title) } else { command.title.into() }, &self.query);
            self.commands.iter().filter(named).cloned().map(Pick::Command).collect()
        };
        let groups = [
            ("Mở bài", self.documents.iter().filter(named).take(MOST_DOCUMENTS).cloned().map(Pick::Document).collect()),
            ("Trong nội dung", self.hits.iter().cloned().map(Pick::Hit).collect()),
            (Group::Go.label(), commands(Group::Go)),
            (Group::Command.label(), commands(Group::Command)),
        ];
        groups.into_iter().filter(|(_, picks): &(_, Vec<Pick>)| !picks.is_empty()).collect()
    }

    fn pick(&self, at: IndexPath) -> Option<Pick> {
        self.groups().get(at.section)?.1.get(at.row).cloned()
    }

    pub fn ask(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.trim().into();
        self.hits.clear();
        self.searching = Task::ready(());
        if self.query.chars().count() >= SHORTEST_QUERY {
            let query = self.query.clone();
            self.searching = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(WAIT).await;
                let Ok(searching) = this.update(cx, |_, cx| {
                    let state = AppState::global(cx).read(cx);
                    let backend = state.backend().clone();
                    state.run(async move { backend.search_library(query, MOST_HITS).await })
                }) else {
                    return;
                };
                let hits = searching.await.unwrap_or_else(|why| {
                    eprintln!("cannot search the library: {why}");
                    Vec::new()
                });
                let _ = this.update(cx, |this, cx| {
                    this.hits = hits.into_iter().map(Rc::new).collect();
                    this.selected = this.selected.take().or_else(|| this.pick(IndexPath::default()));
                    cx.notify();
                });
            });
        }
        self.selected = self.pick(IndexPath::default());
        cx.notify();
    }

    fn run(&mut self, at: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pick) = self.pick(at) else { return };
        window.close_dialog(cx);
        // Once the box is gone: what runs may open one of its own, or want the focus.
        cx.defer_in(window, move |_, _, cx| {
            cx.emit(match pick {
                Pick::Document(doc) => PaletteEvent::Open { pdf: doc.entry.pdf.clone() },
                Pick::Hit(hit) => PaletteEvent::Hit(SearchHit::clone(&hit)),
                Pick::Command(command) => PaletteEvent::Run(command.run),
            });
        });
    }

    fn title_of(&self, pdf: &str) -> String {
        self.documents.iter().find(|doc| doc.entry.pdf == pdf).map_or_else(|| file_name(pdf), |doc| doc.title.clone())
    }

    fn item(&self, pick: &Pick) -> CommandItem {
        match pick {
            Pick::Document(doc) => CommandItem::new().icon(IconName::BookOpen).label(doc.title.clone()),
            Pick::Command(command) => CommandItem::new().icon(command.icon).label(command.title),
            Pick::Hit(hit) => {
                let where_ = format!("{}, trang {}", self.title_of(&hit.pdf), hit.page);
                let text = format!("{}{}{}", hit.before, hit.hit, hit.after);
                let bold = (hit.before.len()..hit.before.len() + hit.hit.len(), HighlightStyle { font_weight: Some(FontWeight::BOLD), ..Default::default() });
                CommandItem::new().label(format!("{text}, {where_}")).child(move |_, cx| {
                    let quiet = cx.theme().muted_foreground;
                    h_flex().w_full().min_w_0().gap_2().child(Icon::new(IconName::Search).small().text_color(quiet)).child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(StyledText::new(SharedString::from(text.clone())).with_highlights([bold.clone()])))
                            .child(div().truncate().text_xs().text_color(quiet).child(where_.clone())),
                    )
                })
            }
        }
    }

    /// What is selected: the page of the document, or what the command does.
    fn peek(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui_kit::Div> {
        let quiet = cx.theme().muted_foreground;
        let (doc, page) = match self.selected.as_ref()? {
            Pick::Command(command) => {
                let how = if command.group == Group::Go { "Nhấn Enter để mở" } else { "Nhấn Enter để chạy" };
                return Some(
                    v_flex()
                        .gap_3()
                        .child(Icon::new(command.icon).size(px(24.0)).text_color(quiet))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(command.title))
                        .child(div().text_xs().text_color(quiet).child(how)),
                );
            }
            Pick::Document(doc) => (doc, None),
            Pick::Hit(hit) => (self.documents.iter().find(|doc| doc.entry.pdf == hit.pdf)?, Some(hit.page.saturating_sub(1) as usize)),
        };
        let picture = page_frame(&self.pictures, Shot::page(doc.entry.pdf.clone(), page.unwrap_or(0), PEEK), window, cx);
        let theme = cx.theme();
        let pages = doc.entry.total_pages.map_or(0, |pages| pages as usize);
        let strip = (pages > 0).then(|| page_strip(pages, &doc.translated_pages(), page, [ReaderColors::of(cx).tick, theme.primary, theme.foreground]));
        Some(
            v_flex()
                .gap_3()
                .child(picture)
                .child(div().line_clamp(2).font_family(SERIF).font_weight(FontWeight::SEMIBOLD).child(doc.title.clone()))
                .children(strip)
                .children(page.map(|page| div().text_xs().text_color(quiet).child(format!("Trang {}", page + 1)))),
        )
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = (window.viewport_size().height * 0.64).min(px(480.0));
        let ask = cx.listener(|this, query: &str, _, cx| this.ask(query, cx));
        let select = cx.listener(|this, at: &IndexPath, _, cx| {
            this.selected = this.pick(*at);
            cx.notify();
        });
        let run = cx.listener(|this, at: &IndexPath, window, cx| this.run(*at, window, cx));
        let list = Box::new(&self.state)
            .filterable(false)
            .large()
            .bordered(false)
            .bg(gpui_kit::transparent_black())
            .max_h(height)
            .placeholder("Tìm bài, nội dung hoặc lệnh")
            .empty(|_, _, cx| {
                div()
                    .id("palette-empty")
                    .test_support()
                    .px_3()
                    .py_8()
                    .text_center()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Không tìm thấy gì. Thử tên bài, tên tác giả hoặc một từ trong nội dung.")
            })
            .on_query(ask)
            .on_select(move |at, window, cx| select(&at, window, cx))
            .on_confirm(move |at, window, cx| run(&at, window, cx));
        let list = self.groups().iter().fold(list, |list, (label, picks)| list.group(CommandGroup::new().label(*label).items(picks.iter().map(|pick| self.item(pick)))));
        let peek = (window.viewport_size().width.as_f32() > WITH_PEEK).then(|| {
            let peek = self.peek(window, cx);
            div().flex_none().w(px(230.0)).p_4().border_l_1().border_color(cx.theme().border).bg(cx.theme().muted.opacity(0.4)).rounded_r(cx.theme().radius_lg).overflow_hidden().children(peek)
        });
        h_flex().id("palette-box").test_support().w_full().min_h(px(320.0)).items_stretch().child(div().flex_1().min_w_0().child(list)).children(peek)
    }
}
