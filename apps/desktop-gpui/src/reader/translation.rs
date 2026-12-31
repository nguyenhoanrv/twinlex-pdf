//! What stands in place of the translation while there is none.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, div, px};

use super::{Reader, ReaderEvent};

impl Reader {
    pub(super) fn no_translation(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let card = v_flex()
            .id("no-translation")
            .max_w(px(360.0))
            .items_center()
            .gap_2()
            .p_6()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_lg()
            .child(Icon::new(IconName::FileText).size(px(24.0)).text_color(theme.muted_foreground))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Chưa có bản dịch"))
            .child(div().text_center().text_color(theme.muted_foreground).child("Dịch để đọc bản gốc và bản dịch cạnh nhau. Bạn sẽ thấy ước tính thời gian và chi phí trước khi chạy."))
            .child(
                Button::new("translate-document")
                    .primary()
                    .icon(Icon::new(IconName::Languages))
                    .label("Dịch…")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ReaderEvent::Translate { page: None }))),
            );
        div().size_full().flex().items_center().justify_center().p_6().child(card).into_any_element()
    }
}
