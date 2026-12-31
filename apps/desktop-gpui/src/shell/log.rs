//! The log of the core: of a job that works, line by line as it comes, or the last lines of one that ended.

use std::path::Path;

use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, ScrollHandle, SharedString, Subscription, TestSupportExt as _, Window, div, px};

use crate::queue::Queue;
use crate::queue::jobs::Job;
use crate::theme::MONO;

pub const REVEAL: &str = if cfg!(target_os = "macos") { "Hiện trong Finder" } else { "Mở thư mục" };

struct LogView {
    job: String,
    lines: Vec<SharedString>,
    live: bool,
    scroll: ScrollHandle,
    _queue: Subscription,
}

fn lines_of(job: &Job) -> Vec<SharedString> {
    let lines = job.failure().map_or(job.log_lines(), |failure| &failure.tail);
    lines.iter().map(|line| line.clone().into()).collect()
}

/// Shows the log of a job of the queue.
pub fn open(job: &Job, window: &mut Window, cx: &mut App) {
    let path = job.failure().and_then(|failure| failure.log_path.clone()).unwrap_or_else(|| Path::new(&job.order.out_dir).join("run.log").to_string_lossy().into_owned());
    let view = cx.new(|cx| {
        let queue = cx.observe(&Queue::global(cx), LogView::follow);
        LogView { job: job.id.clone(), lines: lines_of(job), live: job.phase.is_active(), scroll: ScrollHandle::new(), _queue: queue }
    });
    let there = Path::new(&path).exists();
    window.open_dialog(cx, move |dialog, _, _| {
        let path = path.clone();
        let reveal = Button::new("reveal-log").outline().label(REVEAL).disabled(!there).on_click(move |_, _, cx| cx.reveal_path(Path::new(&path)));
        dialog.title("Nhật ký lõi dịch").w(px(680.0)).child(view.clone()).footer(DialogFooter::new().child(reveal))
    });
}

impl LogView {
    fn follow(&mut self, queue: gpui_kit::Entity<Queue>, cx: &mut Context<Self>) {
        // One that is done has left the queue: its last lines stay.
        let job = queue.read(cx).jobs().get(&self.job);
        self.live = job.is_some_and(|job| job.phase.is_active());
        if let Some(lines) = job.map(lines_of).filter(|lines| *lines != self.lines) {
            self.lines = lines;
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }
}

impl Render for LogView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = match (self.live, self.lines.len()) {
            (true, _) => "Đang chạy, nhật ký hiện ngay khi có.".into(),
            (false, 0) => "Chưa có dòng nhật ký nào.".into(),
            (false, n) => format!("{n} dòng cuối của lần chạy."),
        };
        v_flex()
            .gap_3()
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(about))
            .child(
                v_flex()
                    .id("log-lines")
                    .test_support()
                    .h(px(300.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .p_3()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().muted)
                    .font_family(MONO)
                    .text_xs()
                    .children(self.lines.iter().map(|line| div().child(line.clone()))),
            )
    }
}
