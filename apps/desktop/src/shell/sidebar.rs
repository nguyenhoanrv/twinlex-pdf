//! The column that leads to every screen but the reader: icons only in a window up to 1024 px wide, a bar at the bottom up to 760 px.

use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, FontWeight, Role, SharedString, TestSupportExt as _, div, px};

use super::{Screen, Shell, View, library_title};
use crate::actions::{hint, platform_keys};
use crate::library::Library;
use crate::library::model::{DocView, Filter, file_name};
use crate::queue::{Queue, progress};
use crate::theme::{MONO, SERIF};
use crate::ui::{self, Button};
use crate::update;

/// Width of the column, in px.
const FULL: f32 = 236.0;
/// The buttons of a macOS window need the room.
const ICONS: f32 = if cfg!(target_os = "macos") { 80.0 } else { 64.0 };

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

    /// The width left for a screen, without the column and the line around it.
    pub fn beside_column(self, window: f32) -> f32 {
        match self {
            Room::Full => window - FULL - 10.0,
            Room::Icons => window - ICONS - 10.0,
            Room::Bar => window,
        }
    }
}

const VIEWS: [(View, &str, IconName); 4] = [
    (View::Library, "Thư viện", IconName::BookOpen),
    (View::Notebook, "Sổ tay", IconName::PenLine),
    (View::Queue, "Hàng đợi", IconName::Layers),
    (View::Stats, "Thống kê", IconName::ChartColumn),
];

/// The side of a button when the column shows icons only.
const SQUARE: f32 = 44.0;

/// A button of the column. Its label is always there for a screen reader.
fn item(id: &'static str, label: &'static str, tooltip: SharedString, icon: IconName, room: Room) -> Button {
    let button = Button::new(id).nav().icon(Icon::new(icon)).accessibility_label(label);
    if room == Room::Full { wide(button).child(text(label)) } else { square(button).tooltip(tooltip) }
}

fn text(words: impl Into<SharedString>) -> gpui_kit::Div {
    div().flex_1().min_w_0().truncate().text_left().child(words.into())
}

fn wide(button: Button) -> Button {
    button.w_full().justify_start()
}

fn square(button: Button) -> Button {
    button.size(px(SQUARE))
}

impl Shell {
    pub(super) fn sidebar(&self, room: Room, cx: &mut Context<Self>) -> impl IntoElement {
        let full = room == Room::Full;
        let open = Button::new("open-pdf").primary().icon(Icon::new(IconName::Plus)).accessibility_label("Mở PDF").tooltip(hint("Mở PDF", &["⌘", "O"]));
        let open = if full { open.w_full().label("Mở PDF") } else { square(open) }.on_click(cx.listener(|this, _, window, cx| this.pick_pdf(window, cx)));
        let library = Library::global(cx).read(cx);
        let queue = Queue::global(cx).read(cx);
        let jobs = queue.jobs();
        let issues = library.entries().iter().filter(|view| DocView::new(view, jobs).status.is_issue()).count();
        let working = jobs.active().map(|job| {
            let title = library.get(&job.order.pdf).map_or_else(|| file_name(&job.order.pdf), |view| library_title(&view.entry));
            (title, progress::percent(job, Instant::now()), progress::line(job))
        });
        let count = |view| match view {
            View::Notebook => library.notes(),
            View::Queue => jobs.all().len(),
            View::Library | View::Stats => 0,
        };
        let counts = VIEWS.map(|(view, ..)| Some(count(view)).filter(|count| *count > 0));
        let quiet = cx.theme().muted_foreground;
        let mut counts = counts.into_iter();
        let views = VIEWS.map(|(view, label, icon)| {
            let count = counts.next().flatten().filter(|_| full);
            item(label, label, label.into(), icon, room)
                .children(count.map(|count| div().font_family(MONO).text_xs().text_color(quiet).child(count.to_string())))
                .selected(self.screen == Screen::View(view))
                .on_click(cx.listener(move |this, _, window, cx| this.show(view, window, cx)))
        });
        let settings =
            item("settings", "Cài đặt", hint("Cài đặt", &["⌘", ","]), IconName::Settings, room).on_click(|_, window, cx| super::settings::open(window, cx));
        let update = update::dialog::button(full, cx).map(|button| if full { button.w_full() } else { square(button) });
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
                .children(update)
                .child(settings);
        }
        let find = Button::new("palette").outline().icon(Icon::new(IconName::Search)).accessibility_label("Tìm và chạy lệnh").tooltip(hint("Tìm nhanh", &["⌘", "K"]));
        let find = if full {
            let keys = platform_keys(&["⌘", "K"], cfg!(target_os = "macos")).join(if cfg!(target_os = "macos") { "" } else { "+" });
            wide(find).text_color(quiet).child(text("Tìm nhanh")).child(Kbd::label(keys))
        } else {
            square(find)
        };
        let issues = (issues > 0).then(|| {
            let label = SharedString::from(format!("{issues} bài cần xử lý"));
            let danger = cx.theme().danger;
            let button = Button::new("issues").nav().icon(Icon::new(IconName::TriangleAlert)).accessibility_label(label.clone()).text_color(danger);
            if full { wide(button).child(text(label)) } else { square(button).tooltip(label) }
                .on_click(cx.listener(|this, _, window, cx| this.show_documents(Filter::Issue, window, cx)))
        });
        let working = working.filter(|_| full).map(|(title, percent, line)| {
            let bar = Progress::new("sidebar-progress").accessibility_label(format!("Tiến độ {title}"));
            v_flex()
                .id("sidebar-job")
                .test_support()
                .role(Role::Button)
                .aria_label(format!("Xem tiến độ dịch {title}"))
                .w_full()
                .gap_2()
                .p_3()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .cursor_pointer()
                .hover(|card| card.bg(cx.theme().sidebar_accent))
                .child(div().line_clamp(2).font_family(SERIF).text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(percent.map_or_else(|| Progress::new("sidebar-progress").loading(true), |percent| bar.value(percent as f32)))
                .child(div().line_clamp(2).text_xs().text_color(quiet).child(line))
                .on_click(cx.listener(|this, _, window, cx| this.show(View::Queue, window, cx)))
        });
        let keys = Button::new("keys").ghost().icon(Icon::new(IconName::Keyboard)).accessibility_label("Phím tắt").tooltip(hint("Phím tắt", &["⌘", "/"]));
        let keys = keys.on_click(|_, window, cx| super::shortcuts::open(window, cx));
        v_flex()
            .id("sidebar")
            .role(Role::Navigation)
            .aria_label("Điều hướng")
            .flex_none()
            .w(px(if full { FULL } else { ICONS }))
            .h_full()
            .gap_4()
            .px(px(if full { 12.0 } else { 8.0 }))
            .pt_1()
            .pb_3()
            .when(!full, |column| column.items_center())
            .bg(cx.theme().sidebar)
            .child(
                h_flex()
                    .gap_2()
                    .px(px(if full { 8.0 } else { 0.0 }))
                    .py_1()
                    .child(ui::logo(cx))
                    .when(full, |row| row.child(div().font_family(SERIF).text_size(px(17.0)).font_weight(FontWeight::SEMIBOLD).child(crate::APP_NAME))),
            )
            .child(open)
            .child(find.on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx))))
            .child(v_flex().w_full().gap_0p5().when(!full, |list| list.items_center()).children(views))
            .children(issues)
            .child(div().flex_1())
            .children(working)
            .child(
                v_flex().w_full().gap_1().when(!full, |foot| foot.items_center()).children(update).child(
                    h_flex().gap_1().when(!full, |foot| foot.flex_col()).child(div().when(full, |place| place.flex_1()).child(settings)).child(keys),
                ),
            )
    }
}
