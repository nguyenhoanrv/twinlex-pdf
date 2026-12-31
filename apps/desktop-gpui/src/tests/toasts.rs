use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{SharedString, Task, TestAppContext};

use super::Ui;
use crate::toasts::{Message, Undo, close_scope, deleted};

type Log = Rc<RefCell<Vec<&'static str>>>;

fn undo(log: &Log, name: &'static str, works: bool) -> Undo {
    let log = log.clone();
    Rc::new(move |_, _| {
        log.borrow_mut().push(name);
        Task::ready(works)
    })
}

impl Ui<'_> {
    fn toasts(&mut self) -> usize {
        self.frame();
        self.window(|window, cx| window.notifications(cx).len())
    }

    fn wait(&mut self, seconds: u64) {
        for _ in 0..seconds {
            self.cx.executor().advance_clock(std::time::Duration::from_secs(1));
            self.cx.run_until_parked();
            self.frame();
        }
    }
}

#[gpui_kit::test]
fn a_message_leaves_by_itself_and_an_error_stays(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.window(|window, cx| {
        Message::new("Đã lưu").show(window, cx);
        Message::error("Hỏng").show(window, cx);
    });
    assert_eq!(ui.toasts(), 2);
    ui.wait(10);
    assert_eq!(ui.toasts(), 1);
}

#[gpui_kit::test]
fn deletions_in_a_row_share_one_undo_newest_first(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let log = Log::default();
    let scope = Some(SharedString::from("/sách-vi"));
    ui.window(|window, cx| {
        deleted("ghi chú", scope.clone(), undo(&log, "a", true), window, cx);
        deleted("ghi chú", scope.clone(), undo(&log, "b", true), window, cx);
    });
    assert_eq!(ui.toasts(), 1);
    ui.window(|window, cx| deleted("ghi chú", None, undo(&log, "khác", true), window, cx));
    assert_eq!(ui.toasts(), 2, "tài liệu khác thì có thông báo riêng");
    ui.window(|window, cx| close_scope("/sách-vi", window, cx));
    ui.wait(1);
    assert_eq!(ui.toasts(), 1);
    ui.click("toast-action");
    assert_eq!(*log.borrow(), ["khác"]);

    ui.window(|window, cx| {
        for name in ["a", "b", "c"] {
            deleted("highlight", scope.clone(), undo(&log, name, true), window, cx);
        }
    });
    ui.wait(1);
    ui.click("toast-action");
    assert_eq!(*log.borrow(), ["khác", "c", "b", "a"]);
}

#[gpui_kit::test]
fn an_undo_that_fails_is_reported(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let log = Log::default();
    ui.window(|window, cx| Message::new("Đã gỡ bài").undo(undo(&log, "x", false)).show(window, cx));
    ui.frame();
    ui.click("toast-action");
    ui.wait(10);
    assert_eq!(ui.toasts(), 1, "thông báo lỗi ở lại");
}
