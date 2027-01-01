//! The list of keys.

use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, FontWeight, Window, div, px};

use crate::actions::{SHORTCUTS, platform_keys};
use crate::ui;

const MAC: bool = cfg!(target_os = "macos");

pub fn open(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        let quiet = cx.theme().muted_foreground;
        let intro = format!("Phím không có {} không chạy khi đang gõ trong ô nhập.", platform_keys(&["⌘"], MAC)[0]);
        let rows = v_flex().gap_4().child(div().text_sm().text_color(quiet).child(intro)).children(SHORTCUTS.map(|(title, rows)| {
                v_flex()
                    .gap_1p5()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(quiet).child(title))
                    .children(rows.iter().map(|(label, combinations)| {
                        let keys = combinations.iter().enumerate().flat_map(|(i, keys)| {
                            let or = (i > 0).then(|| div().text_xs().text_color(quiet).child("hoặc").into_any_element());
                            let keys = h_flex().gap_0p5().children(platform_keys(keys, MAC).into_iter().map(Kbd::label));
                            or.into_iter().chain([keys.into_any_element()])
                        });
                        h_flex().justify_between().gap_4().child(div().flex_1().min_w_0().child(*label)).child(h_flex().flex_none().gap_1p5().children(keys))
                    }))
            }));
        ui::dialog(dialog, "Phím tắt", rows, cx).w(px(560.0))
    });
}
