//! What floats over the pages: the bar with the page number, and the button that leaves the focus mode.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _, Toggle, ToggleVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex};
use gpui_kit::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Focusable as _, Pixels, Point, Role, Subscription, Task, Window, div, px};

use super::layout::ZOOM_STEP;
use crate::page_set::PageSet;
use super::{HEAD, Reader, Side};
use crate::actions::hint;
use crate::theme::{MONO, ReaderColors};

/// The bar comes back this long after the last scroll, or when the pointer gets near.
const BACK_AFTER: Duration = Duration::from_secs(1);
const NEAR_BAR: f32 = 110.0;

/// The button stays this long once the pointer has left the top of the pages.
const EXIT_SHOWS_FOR: Duration = Duration::from_millis(2500);
const NEAR_EXIT: f32 = 80.0;

/// More pages than this share the ticks of the strip.
const MOST_TICKS: usize = 60;
/// A narrower window has no room for the strip and the zoom.
const ROOM_FOR_ZOOM: f32 = 1024.0;

pub(super) struct PageBar {
    input: Entity<InputState>,
    /// While this waits the bar is away.
    away: Option<Task<()>>,
    /// The page number in the field.
    shown: Option<usize>,
}

impl PageBar {
    pub fn new(subscriptions: &mut Vec<Subscription>, window: &mut Window, cx: &mut Context<Reader>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        subscriptions.push(cx.subscribe_in(&input, window, |this, input, event, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let pages = this.pages(cx);
                if let Some(page) = input.read(cx).value().trim().parse().ok().filter(|page| (1..=pages).contains(page)) {
                    this.go_to_page(page - 1, cx);
                }
                window.focus(&this.focus, cx);
            }
            // Back to the page being read.
            InputEvent::Blur => {
                this.page_bar.shown = None;
                cx.notify();
            }
            _ => {}
        }));
        Self { input, away: None, shown: None }
    }

    pub fn scrolled(&mut self, window: &Window, cx: &mut Context<Reader>) {
        if self.input.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        self.away = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BACK_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                this.page_bar.away = None;
                cx.notify();
            });
        }));
    }
}

/// The first and the last page of each tick, and whether all its pages are in `done`.
pub fn ticks(pages: usize, done: &PageSet) -> Vec<(usize, usize, bool)> {
    let count = pages.min(MOST_TICKS);
    (0..count)
        .map(|i| {
            let (from, to) = (i * pages / count, (i + 1) * pages / count - 1);
            (from, to, done.has_all(from..=to))
        })
        .collect()
}

impl Reader {
    pub(super) fn pages(&self, cx: &Context<Self>) -> usize {
        self.pane(self.leading_side()).read(cx).layout().page_count()
    }

    pub(super) fn show_exit(&mut self, cx: &mut Context<Self>) {
        self.exit_shown = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(EXIT_SHOWS_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.exit_shown = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Brings back what hides itself when the pointer comes near.
    pub(super) fn pointer_moved(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.page_bar.away.is_some() && at.y > self.area.bottom() - px(NEAR_BAR) {
            self.page_bar.away = None;
            cx.notify();
        }
        if self.focus_mode && at.y < self.area.top() + px(NEAR_EXIT) {
            self.show_exit(cx);
        }
    }

    pub(super) fn focus_exit(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        (self.focus_mode && self.exit_shown.is_some()).then(|| {
            div().absolute().top(px(HEAD + 12.0)).left_0().right_0().flex().justify_center().child(
                div().id("focus-exit").test_support().occlude().p_1().rounded(cx.theme().radius_lg).bg(cx.theme().popover).border_1().border_color(cx.theme().border).shadow_lg().child(
                    Button::new("leave-focus")
                        .ghost()
                        .small()
                        .label("Thoát chế độ tập trung")
                        .child(Kbd::label("Esc"))
                        .on_click(cx.listener(|this, _, _, cx| this.set_focus_mode(false, cx))),
                ),
            )
        })
    }

    pub(super) fn page_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let pages = self.pages(cx);
        let page = self.reading_page(cx);
        if pages == 0 || self.page_bar.away.is_some() {
            return None;
        }
        let input = self.page_bar.input.clone();
        if self.page_bar.shown != Some(page) && !input.read(cx).focus_handle(cx).is_focused(window) {
            self.page_bar.shown = Some(page);
            input.update(cx, |input, cx| input.set_value((page + 1).to_string(), window, cx));
        }
        let wide = window.viewport_size().width.as_f32() > ROOM_FOR_ZOOM;
        let zoom = format!("{:.0}%", self.pane(self.leading_side()).read(cx).layout().zoom() * 100.0);
        let strip = (wide && self.document.is_translated() && pages > 1).then(|| self.strip(pages, page, cx));
        let line = || Separator::vertical().h(px(20.0));
        let bar = h_flex()
            .id("page-bar").test_support()
            .role(Role::Toolbar)
            .aria_label("Trang và thu phóng")
            .occlude()
            .gap_1()
            .p_1()
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().border)
            .shadow_lg()
            .children(strip)
            .child(
                Button::new("previous-page")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::ChevronLeft))
                    .accessibility_label("Trang trước")
                    .tooltip(hint("Trang trước", &["←"]))
                    .disabled(page == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(false, cx))),
            )
            .child(Input::new(&input).small().aria_label("Số trang").w(px(52.0)).font_family(MONO))
            .child(div().font_family(MONO).text_sm().text_color(cx.theme().muted_foreground).child(format!("/ {pages}")))
            .child(
                Button::new("next-page")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::ChevronRight))
                    .accessibility_label("Trang sau")
                    .tooltip(hint("Trang sau", &["→"]))
                    .disabled(page + 1 == pages)
                    .on_click(cx.listener(|this, _, _, cx| this.turn_page(true, cx))),
            )
            .when(wide, |bar| {
                bar.child(line())
                    .child(
                        Button::new("zoom-out")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Minus))
                            .accessibility_label("Thu nhỏ")
                            .tooltip(hint("Thu nhỏ", &["⌘", "−"]))
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.0 / ZOOM_STEP, this.leading_side(), None, cx))),
                    )
                    .child(
                        Button::new("zoom-fit")
                            .ghost()
                            .small()
                            .w(px(60.0))
                            .accessibility_label(format!("Thu phóng {zoom}. Bấm để vừa khung"))
                            .label(zoom)
                            .tooltip(hint("Vừa khung", &["⌘", "0"]))
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_fit(cx))),
                    )
                    .child(
                        Button::new("zoom-in")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Plus))
                            .accessibility_label("Phóng to")
                            .tooltip(hint("Phóng to", &["⌘", "+"]))
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_by(ZOOM_STEP, this.leading_side(), None, cx))),
                    )
            })
            .when(self.document.is_translated() && !self.narrow, |bar| {
                bar.child(line()).child(
                    Toggle::new("sync")
                        .ghost()
                        .small()
                        .icon(Icon::new(IconName::Link2))
                        .tooltip(hint("Cuộn đồng bộ hai khung", &["⇧", "⌘", "L"]))
                        .checked(self.sync.enabled())
                        .on_click(cx.listener(|this, on: &bool, _, cx| this.set_sync(*on, cx))),
                )
            });
        let area = self.area;
        Some(
            div()
                .absolute()
                .left(area.left())
                .w(area.size.width)
                .top(area.bottom() - px(60.0))
                .h(px(44.0))
                .flex()
                .justify_center()
                .child(bar),
        )
    }

    /// One tick for each page: blue when it is translated, tall for the page being read. A press goes there.
    fn strip(&self, pages: usize, page: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let done = self.translated_pages(pages).unwrap_or_else(|| PageSet::whole(pages));
        let (tick, primary, foreground) = (ReaderColors::of(cx).tick, cx.theme().primary, cx.theme().foreground);
        let ticks = ticks(pages, &done).into_iter().map(|(from, to, done)| {
            let now = (from..=to).contains(&page);
            div()
                .id(("tick", from))
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .cursor_pointer()
                .child(div().w_full().h(px(if now { 18.0 } else { 10.0 })).rounded(px(1.0)).bg(if now {
                    foreground
                } else if done {
                    primary
                } else {
                    tick
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.go_to_page(from, cx)))
        });
        let count = pages.min(MOST_TICKS);
        h_flex().h(px(30.0)).mx_2().gap(px(1.0)).w(px((count as f32 * 16.0).min(220.0))).children(ticks)
    }

    /// The line over a pane: its name and language, and in a narrow window which of the two shows.
    pub(super) fn head(&self, side: Side, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let japanese = self.document.translation.as_ref().is_some_and(|t| t.from_japanese);
        let language = match side {
            Side::Source if japanese => "Tiếng Nhật",
            Side::Source => "Tiếng Anh",
            Side::Translation => "Tiếng Việt",
        };
        let theme = cx.theme();
        let dots = (self.narrow && self.document.is_translated()).then(|| {
            let hint = match side {
                Side::Source => "Vuốt sang trái để xem bản dịch",
                Side::Translation => "Vuốt sang phải để xem bản gốc",
            };
            h_flex().id("swipe-hint").test_support().role(Role::Image).aria_label(hint).tooltip(move |window, cx| Tooltip::new(hint).build(window, cx)).gap_1().ml_1().children(Side::BOTH.map(|s| {
                let on = s == side;
                div().h(px(6.0)).w(px(if on { 16.0 } else { 6.0 })).rounded_full().bg(if on { theme.primary } else { theme.muted_foreground.opacity(0.3) })
            }))
        });
        h_flex()
            .flex_none()
            .h(px(HEAD))
            .justify_center()
            .gap_2()
            .text_sm()
            .child(div().font_weight(gpui_kit::FontWeight::MEDIUM).child(side.label()))
            .child(div().text_color(theme.foreground.opacity(0.75)).child(language))
            .children(dots)
    }
}
