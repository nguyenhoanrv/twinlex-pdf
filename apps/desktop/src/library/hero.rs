//! The document being read, at the top of the library: where it was left, a passage of that page, and both pages side by side.

use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, EventEmitter, FontWeight, Hsla, ObjectFit, Role, SharedString, Subscription, Task, TestSupportExt as _, Window, div, img, px, rgb, rgba};

use super::model::DocView;
use crate::page_pictures::{PagePictures, Shot};
use crate::page_set::PageSet;
use crate::reader::Side;
use crate::reader::geometry::PageBox;
use crate::reader::page_bar::ticks;
use crate::reader::paragraph_map::ParagraphMap;
use crate::state::AppState;
use crate::theme::{ReaderColors, SERIF};
use crate::ui::Button;

/// Width the pages are drawn at, in px.
const PAGE: f32 = 420.0;
const HEIGHT: f32 = 400.0;
/// The line over each page.
const HEAD: f32 = 34.0;
/// A shorter paragraph is a heading or a caption, not worth quoting.
const LONG_ENOUGH: usize = 120;

const BACKGROUND: [u32; 2] = [0x14203d, 0x1b2848];
/// Behind the pages that are shown off, here and on the Welcome screen.
pub fn ground(cx: &App) -> Hsla {
    rgb(BACKGROUND[usize::from(cx.theme().is_dark())]).into()
}

const TEXT: u32 = 0xf3f6fc;
pub const QUIET: u32 = 0xb4c0d9;
pub const DONE: u32 = 0x8aa6ff;
const PAPER_TEXT: u32 = 0x131a2a;

/// What stands on the page the document was left at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Passage {
    pub quote: Option<SharedString>,
    boxes: [Option<PageBox>; 2],
}

pub struct Hero {
    doc: DocView,
    passage: Passage,
    pictures: Entity<PagePictures>,
    _reading: Task<()>,
    _drawn: Subscription,
}

/// The user wants to read on.
pub struct ReadOn;

impl EventEmitter<ReadOn> for Hero {}

impl Hero {
    pub fn new(doc: DocView, cx: &mut Context<Self>) -> Self {
        let pictures = cx.new(|_| PagePictures::new(4));
        let drawn = cx.observe(&pictures, |_, _, cx| cx.notify());
        let mut this = Self { doc, passage: Passage::default(), pictures, _reading: Task::ready(()), _drawn: drawn };
        this.read(cx);
        this
    }

    pub fn show(&mut self, doc: DocView, cx: &mut Context<Self>) {
        let place = |doc: &DocView| (doc.entry.pdf.clone(), doc.entry.last_page, doc.entry.date.clone(), doc.has_translation());
        let moved = place(&self.doc) != place(&doc);
        self.doc = doc;
        if moved {
            let translation = self.doc.translation();
            self.pictures.update(cx, |pictures, cx| pictures.forget(&translation, cx));
            self.read(cx);
        }
    }

    pub fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pictures.update(cx, |pictures, cx| pictures.clear(window, cx));
    }

    /// From 0.
    fn page(&self) -> usize {
        self.doc.entry.last_page.map_or(0, |page| page.saturating_sub(1) as usize)
    }

    /// Finds the passage: a highlight on the page, else the first long paragraph.
    fn read(&mut self, cx: &mut Context<Self>) {
        self.passage = Passage::default();
        if !self.doc.has_translation() {
            self._reading = Task::ready(());
            return;
        }
        let state = AppState::global(cx);
        let backend = state.read(cx).backend().clone();
        let (dir, page) = (self.doc.entry.out_dir.clone(), self.page());
        let reading = state.read(cx).run_after_saves(async move {
            let notes = backend.load_notes(dir.clone()).await.map_or_else(|_| Vec::new(), |notes| notes.0.highlights);
            let map = backend.load_paragraph_map(dir).await.ok().flatten().and_then(|file| ParagraphMap::parse(&file).ok()).unwrap_or_default();
            let marked = notes.into_iter().find(|h| h.page as usize == page + 1 && !h.text.is_empty());
            let paragraph = match &marked {
                Some(highlight) => map.get(&highlight.paragraph_id),
                None => map.on_page(page).find(|paragraph| paragraph.translation.chars().count() > LONG_ENOUGH),
            };
            let quote = marked.map(|h| h.text).or_else(|| paragraph.map(|p| p.translation.clone()));
            Ok(Passage { quote: quote.map(Into::into), boxes: Side::BOTH.map(|side| paragraph.and_then(|p| p.boxes(side).first().copied())) })
        });
        self._reading = cx.spawn(async move |this, cx| {
            let Ok(passage) = reading.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.passage = passage;
                cx.notify();
            });
        });
    }

    fn leaf(&self, side: Side, height: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let page = self.page();
        let file = if side == Side::Source { self.doc.entry.pdf.clone() } else { self.doc.translation() };
        let picture = self.pictures.update(cx, |pictures, cx| pictures.get(Shot::page(file, page, PAGE), window, cx));
        let marked = self.passage.boxes[side.index()].map(|[x0, y0, x1, y1]| {
            div()
                .absolute()
                .left(gpui_kit::relative(x0 - 0.006))
                .top(gpui_kit::relative(y0 - 0.003))
                .w(gpui_kit::relative(x1 - x0 + 0.012))
                .h(gpui_kit::relative(y1 - y0 + 0.006))
                .rounded(px(3.0))
                .bg(rgba(0x1a4be026))
        });
        let dim = ReaderColors::of(cx).page_dim;
        // The whole page, as large as the height allows.
        let room = height - HEAD;
        v_flex()
            .flex_1()
            .min_w_0()
            .h(px(height))
            .overflow_hidden()
            .rounded_t(px(8.0))
            .bg(rgb(0xffffff))
            .text_color(rgb(PAPER_TEXT))
            .shadow_lg()
            .child(
                h_flex()
                    .flex_none()
                    .h(px(HEAD))
                    .px_3()
                    .justify_between()
                    .text_sm()
                    .border_b_1()
                    .border_color(rgba(0x0000001a))
                    .child(div().font_weight(FontWeight::MEDIUM).child(side.label()))
                    .child(div().text_color(rgb(0x434e64)).child(format!("Trang {}", page + 1))),
            )
            .child(div().flex().justify_center().items_center().h(px(room)).children(picture.map(|picture| {
                div()
                    .relative()
                    .flex_none()
                    .w(px(room * picture.ratio))
                    .max_w_full()
                    // A wide page is limited by the width, and the passage is placed in fractions of the page.
                    .aspect_ratio(picture.ratio)
                    .child(img(picture.image).size_full().object_fit(ObjectFit::Contain))
                    .children(marked)
            })))
            .child(div().absolute().inset_0().bg(dim))
            .relative()
            .into_any_element()
    }
}

/// One tick for each page: the translated ones in `done`, the page being read in `now`. Said in words beside it.
pub fn page_strip(pages: usize, translated: &PageSet, reading: Option<usize>, colors: [Hsla; 3]) -> gpui_kit::Div {
    let [tick, done, now] = colors;
    h_flex().h(px(8.0)).gap(px(1.0)).children(ticks(pages, translated).into_iter().map(move |(from, to, is_done)| {
        let is_now = reading.is_some_and(|page| (from..=to).contains(&page));
        let color = if is_now { now } else if is_done { done } else { tick };
        div().flex_1().h(px(if is_now { 8.0 } else { 5.0 })).rounded(px(1.0)).bg(color)
    }))
}

impl Render for Hero {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width.as_f32();
        let (narrow, both) = (width <= 760.0, width > 1180.0);
        let page = self.page();
        let translated = self.doc.translated_pages();
        let sides: Vec<Side> = match (translated.has(page), both) {
            (true, true) => Side::BOTH.to_vec(),
            (true, false) => vec![Side::Translation],
            (false, _) => vec![Side::Source],
        };
        let height = if narrow { 208.0 } else { HEIGHT - 32.0 };
        let leaves: Vec<_> = sides.into_iter().map(|side| self.leaf(side, height, window, cx)).collect();
        let author = self.pictures.read(cx).author(&self.doc.entry.pdf).map(str::to_owned);
        let quote = self.passage.quote.clone().map(|quote| format!("“{quote}”")).or(author);
        let color = |hex: u32| Hsla::from(rgb(hex));
        let pages = self.doc.entry.total_pages.map_or(0, |pages| pages as usize);
        let title = self.doc.title.clone();
        let words = v_flex()
            .flex_1()
            .min_w_0()
            .justify_center()
            .items_start()
            .gap_4()
            .when(narrow, |words| words.flex_none().w_full().p_6())
            .when(!narrow, |words| words.px(px(40.0)).py_6())
            .child(div().w_full().line_clamp(3).font_family(SERIF).text_size(px(30.0)).line_height(px(37.0)).font_weight(FontWeight::SEMIBOLD).child(title.clone()))
            .children(quote.map(|quote| div().w_full().line_clamp(3).font_family(SERIF).text_size(px(17.0)).line_height(px(25.0)).text_color(rgb(QUIET)).child(quote)))
            .child(
                Button::new("read-on")
                    .hero()
                    .large()
                    .label(format!("Đọc tiếp trang {}", page + 1))
                    .accessibility_label(format!("Đọc tiếp {title}, trang {}", page + 1))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ReadOn))),
            )
            .when(pages > 1, |words| {
                words.child(page_strip(pages, &translated, Some(page), [color(TEXT).opacity(0.25), color(DONE), color(0xffffff)]).w(px(220.0)).max_w_full())
            });
        h_flex()
            .id("reading-now")
            .test_support()
            .role(Role::Region)
            .aria_label("Đang đọc dở")
            .w_full()
            .items_stretch()
            .when(narrow, |hero| hero.flex_col())
            .when(!narrow, |hero| hero.h(px(HEIGHT)))
            .overflow_hidden()
            .rounded(cx.theme().radius_lg)
            .bg(ground(cx))
            .text_color(rgb(TEXT))
            .child(words)
            .child(
                h_flex()
                    .items_end()
                    .gap_3()
                    .map(|leaf| if narrow { leaf.w_full().px_6() } else { leaf.w(gpui_kit::relative(if both { 0.59 } else { 0.5 })).pt(px(32.0)).pr(px(32.0)) })
                    .children(leaves),
            )
    }
}
