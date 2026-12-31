//! Said once: that a paragraph can be clicked. Points at a paragraph of the translation that is in view.

use gpui_kit::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, FontWeight, Role, div, px};

use super::floating::CLICK_HINT;
use super::{Reader, Side};
use crate::toasts::Message;

/// Only a paragraph this long is plain to see as one.
const MIN_LETTERS: usize = 90;
const HEIGHT: f32 = 130.0;
const WIDTH: f32 = 300.0;

const SWIPE_HINT: &str = "swipe";

impl Reader {
    pub(super) fn first_hint(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.floating.is_some() || self.focus_mode || self.panel.is_over_pages() || self.solo() == Some(Side::Source) || self.was_told(CLICK_HINT, cx) {
            return None;
        }
        let pane = self.pane(Side::Translation).read(cx);
        let view = pane.bounds();
        let (top, bottom, left, right) = (view.top().as_f32(), view.bottom().as_f32(), view.left().as_f32(), view.right().as_f32());
        let (x, y) = pane.layout().visible(pane.scroll_top()).flat_map(|page| self.map.on_page(page)).find_map(|paragraph| {
            let area = self.on_screen(&paragraph.id, Side::Translation, cx)?;
            if paragraph.translation.chars().count() < MIN_LETTERS || area.top < top + 20.0 || area.bottom > bottom - 20.0 {
                return None;
            }
            let y = if area.bottom + HEIGHT < bottom {
                area.bottom + 8.0
            } else if area.top - HEIGHT > top {
                area.top - HEIGHT
            } else {
                return None;
            };
            Some((area.left.min(right - WIDTH - 8.0).max(left + 8.0), y))
        })?;
        let theme = cx.theme();
        Some(
            v_flex()
                .id("first-hint")
                .test_support()
                .role(Role::Note)
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(WIDTH))
                .occlude()
                .items_start()
                .gap_2()
                .p_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .text_sm()
                .shadow_lg()
                .child(div().font_weight(FontWeight::SEMIBOLD).child("Bấm vào một đoạn bất kỳ"))
                .child("để đánh dấu, ghi chú, hỏi AI hoặc sửa bản dịch.")
                .child(Button::new("hint-seen").primary().small().label("Đã hiểu").on_click(cx.listener(|this, _, _, cx| this.told(CLICK_HINT, cx)))),
        )
    }

    /// The first time one side shows alone in a narrow window.
    pub(super) fn say_how_to_swipe(&self, window: &mut gpui_kit::Window, cx: &mut Context<Self>) {
        if self.narrow && self.document.is_translated() && !self.was_told(SWIPE_HINT, cx) {
            self.told(SWIPE_HINT, cx);
            Message::new("Vuốt ngang để đổi giữa bản gốc và bản dịch").scope(self.document.pdf.clone()).show(window, cx);
        }
    }
}
