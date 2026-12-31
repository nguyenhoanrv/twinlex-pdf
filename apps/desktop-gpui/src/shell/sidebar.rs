//! The column that leads to every screen but the reader: icons only in a window up to 1024 px wide, a bar at the bottom up to 760 px.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, FontWeight, Role, SharedString, div, px};

use super::{Screen, Shell, View};
use crate::actions::{hint, platform_keys};
use crate::theme::SERIF;

/// How much room the window leaves for the column.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Room {
    Full,
    Icons,
    Bar,
}

impl Room {
    pub fn of(width: f32) -> Room {
        if width <= 760.0 {
            Room::Bar
        } else if width <= 1024.0 {
            Room::Icons
        } else {
            Room::Full
        }
    }
}

const VIEWS: [(View, &str, IconName); 4] = [
    (View::Library, "Thư viện", IconName::BookOpen),
    (View::Notebook, "Sổ tay", IconName::PenLine),
    (View::Queue, "Hàng đợi", IconName::Layers),
    (View::Stats, "Thống kê", IconName::ChartColumn),
];

/// A button of the column. Its label is always there for a screen reader.
fn item(id: &'static str, label: &'static str, tooltip: SharedString, icon: IconName, room: Room, cx: &App) -> Button {
    let button = Button::new(id).icon(Icon::new(icon)).accessibility_label(label);
    if room == Room::Full {
        button.w_full().justify_start().px_2().child(div().flex_1().text_left().child(label))
    } else {
        button.size(px(40.0)).tooltip(tooltip)
    }
    .text_color(cx.theme().sidebar_foreground)
}

impl Shell {
    pub(super) fn sidebar(&self, room: Room, cx: &mut Context<Self>) -> impl IntoElement {
        let full = room == Room::Full;
        let open = Button::new("open-pdf").primary().icon(Icon::new(IconName::Plus)).accessibility_label("Mở PDF").tooltip(hint("Mở PDF", &["⌘", "O"]));
        let open = if full { open.w_full().label("Mở PDF") } else { open.size(px(40.0)) }.on_click(cx.listener(|this, _, window, cx| this.pick_pdf(window, cx)));
        let views = VIEWS.map(|(view, label, icon)| {
            item(label, label, label.into(), icon, room, cx)
                .ghost()
                .selected(self.screen == Screen::View(view))
                .on_click(cx.listener(move |this, _, _, cx| this.show(Screen::View(view), cx)))
        });
        let settings =
            item("settings", "Cài đặt", hint("Cài đặt", &["⌘", ","]), IconName::Settings, room, cx).ghost().on_click(|_, window, cx| super::settings::open(window, cx));
        if room == Room::Bar {
            return h_flex()
                .id("sidebar")
                .role(Role::Navigation)
                .aria_label("Điều hướng")
                .flex_none()
                .justify_around()
                .p_1p5()
                .bg(cx.theme().sidebar)
                .children(views)
                .child(open)
                .child(settings);
        }
        let find = Button::new("palette").outline().icon(Icon::new(IconName::Search)).accessibility_label("Tìm và chạy lệnh").tooltip(hint("Tìm nhanh", &["⌘", "K"]));
        let find = if full {
            let keys = platform_keys(&["⌘", "K"], cfg!(target_os = "macos")).join(if cfg!(target_os = "macos") { "" } else { "+" });
            find.w_full().justify_start().px_2().child(div().flex_1().text_left().child("Tìm nhanh")).child(Kbd::label(keys))
        } else {
            find.size(px(40.0))
        };
        v_flex()
            .id("sidebar")
            .role(Role::Navigation)
            .aria_label("Điều hướng")
            .flex_none()
            .w(px(if full { 236.0 } else { 64.0 }))
            .h_full()
            .gap_3()
            .px(px(if full { 12.0 } else { 8.0 }))
            .pt_1()
            .pb_3()
            .when(!full, |column| column.items_center())
            .bg(cx.theme().sidebar)
            .child(
                h_flex()
                    .gap_2()
                    .px_1()
                    .child(gpui_kit::svg().path(super::LOGO).size(px(26.0)).text_color(cx.theme().primary))
                    .when(full, |row| row.child(div().font_family(SERIF).text_lg().font_weight(FontWeight::SEMIBOLD).child(crate::APP_NAME))),
            )
            .child(open)
            .child(find.on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx))))
            .child(v_flex().w_full().gap_0p5().when(!full, |list| list.items_center()).children(views))
            .child(div().flex_1())
            .child(settings)
            .child(item("keys", "Phím tắt", hint("Phím tắt", &["⌘", "/"]), IconName::Keyboard, room, cx).ghost().on_click(|_, window, cx| super::shortcuts::open(window, cx)))
    }
}
