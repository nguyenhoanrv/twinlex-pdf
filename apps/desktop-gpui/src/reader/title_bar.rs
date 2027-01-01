//! The bar at the top of the reader: back to the library, the name of the document, and what can be done with it.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _, Toggle, ToggleGroup, ToggleVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, FontWeight, div, px};

use super::{BAR, Reader, ReaderEvent, Side};
use crate::actions::{OpenSettings, SaveTranslation, hint};
use crate::theme::SERIF;

impl Reader {
    /// The original, both sides, or the translation. A narrow window has no room for both.
    fn view_mode(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let modes: Vec<(Option<Side>, &'static str)> = if self.narrow {
            vec![(Some(Side::Source), "Gốc"), (Some(Side::Translation), "Dịch")]
        } else {
            vec![(Some(Side::Source), "Gốc"), (None, "Song song"), (Some(Side::Translation), "Dịch")]
        };
        let now = self.solo();
        ToggleGroup::new("view-mode")
            .segmented()
            .outline()
            .single()
            .small()
            .accessibility_label("Cách xem")
            .children(modes.iter().map(|(side, label)| Toggle::new(*label).label(*label).checked(*side == now)))
            .on_click(cx.listener(move |this, checked: &Vec<bool>, _, cx| {
                if let Some(i) = checked.iter().position(|on| *on) {
                    this.show_side(modes[i].0, cx);
                }
            }))
    }

    pub(super) fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (name, detail) = self.document.names();
        let translated = self.document.is_translated();
        let theme = cx.theme();
        let icon = |id: &'static str, icon: IconName, label: &'static str| {
            Button::new(id).ghost().small().icon(Icon::new(icon)).accessibility_label(label)
        };
        let title = v_flex()
            .flex_1()
            .min_w_0()
            .line_height(px(17.0))
            .child(div().truncate().font_family(SERIF).font_weight(FontWeight::SEMIBOLD).child(name))
            .children(detail.map(|detail| div().truncate().text_xs().text_color(theme.muted_foreground).child(detail)));
        TitleBar::new().h(px(BAR)).bg(theme.sidebar).border_color(gpui_kit::transparent_black()).child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .pr_3()
                .child(icon("close-document", IconName::ArrowLeft, "Về Thư viện").tooltip("Về Thư viện").on_click(cx.listener(|_, _, _, cx| cx.emit(ReaderEvent::Close))))
                .child(title)
                .children(crate::update::dialog::button(!self.narrow, cx).map(|button| button.small()))
                .children(self.standing_button(cx))
                .when(translated || !self.narrow, |bar| bar.child(self.view_mode(cx)))
                .when(translated, |bar| {
                    bar.child(
                        icon("save-translation", IconName::Download, "Lưu bản dịch")
                            .tooltip(hint("Lưu bản dịch", &["⌘", "S"]))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(SaveTranslation), cx)),
                    )
                })
                .child(
                    Button::new("translate")
                        .outline()
                        .small()
                        .label("Dịch…")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ReaderEvent::Translate(crate::translate::Want::Rest)))),
                )
                .child(
                    icon("focus-mode", IconName::Maximize, "Chế độ tập trung")
                        .tooltip(hint("Chế độ tập trung", &["F"]))
                        .on_click(cx.listener(|this, _, _, cx| this.set_focus_mode(true, cx))),
                )
                .child(
                    icon("reader-settings", IconName::Settings, "Cài đặt")
                        .tooltip(hint("Cài đặt", &["⌘", ","]))
                        .on_click(|_, _, cx| cx.dispatch_action(&OpenSettings)),
                ),
        )
    }
}
