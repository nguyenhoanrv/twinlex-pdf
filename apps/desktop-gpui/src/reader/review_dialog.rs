//! Every paragraph the review changed: the draft, what became of it, and why.

use std::rc::Rc;

use desktop_core::sidecar_files::{ReviewEntry, ReviewStatus};
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, AnyElement, Context, Entity, ListAlignment, ListState, Role, Window, div, list, px};

use super::Reader;
use super::paragraph_map::ParagraphMap;
use super::report::{Reviewed, reviewed};
use crate::edits::guard::readable;

/// Of a paragraph that is no longer in the document there is none.
type Page = Option<usize>;

pub struct ReviewDialog {
    reader: Entity<Reader>,
    rows: Rc<Vec<(String, Reviewed)>>,
    /// Pages with a change, and how many.
    pages: Vec<(Page, usize)>,
    page: Option<Page>,
    shown: Vec<usize>,
    /// Paragraphs of the document.
    all: usize,
    list: ListState,
}

pub fn open(reader: Entity<Reader>, map: &ParagraphMap, entries: &[ReviewEntry], window: &mut Window, cx: &mut App) {
    let rows = reviewed(map, entries, ReviewStatus::Changed).into_iter().map(|row| {
        let label = row.paragraph.as_ref().map_or_else(|| "Không rõ trang".into(), |p| map.label(p));
        (label, row)
    });
    let rows: Vec<_> = rows.collect();
    let mut pages: Vec<(Page, usize)> = Vec::new();
    for (_, row) in &rows {
        let page = row.paragraph.as_ref().map(|p| p.page);
        match pages.last_mut().filter(|(last, _)| *last == page) {
            Some((_, count)) => *count += 1,
            None => pages.push((page, 1)),
        }
    }
    let list = ListState::new(rows.len(), ListAlignment::Top, px(600.0));
    let view = cx.new(|_| ReviewDialog { reader, shown: (0..rows.len()).collect(), rows: Rc::new(rows), pages, page: None, all: map.len(), list });
    window.open_dialog(cx, move |dialog, _, _| {
        let close = Button::new("close-review").primary().label("Đóng danh sách").on_click(|_, window, cx| window.close_dialog(cx));
        dialog.title("Các chỗ lượt soát đã sửa").w(px(760.0)).child(view.clone()).footer(DialogFooter::new().child(close))
    });
}

impl ReviewDialog {
    fn show(&mut self, page: Option<Page>, cx: &mut Context<Self>) {
        let wanted = |row: &Reviewed| page.is_none_or(|page| row.paragraph.as_ref().map(|p| p.page) == page);
        self.shown = self.rows.iter().enumerate().filter(|(_, (_, row))| wanted(row)).map(|(i, _)| i).collect();
        self.page = page;
        self.list.reset(self.shown.len());
        cx.notify();
    }

    fn row(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some((label, row)) = self.shown.get(i).and_then(|at| self.rows.get(*at)) else { return div().into_any_element() };
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let small = |text: String| div().text_xs().text_color(quiet).child(text);
        let draft = readable(&row.draft);
        let go = row.paragraph.as_ref().map(|p| p.id.clone()).map(|id| {
            Button::new(("review-go", i)).ghost().small().label("Tới đoạn").on_click(cx.listener(move |this, _, window, cx| {
                window.close_dialog(cx);
                this.reader.update(cx, |reader, cx| {
                    reader.panel.went(cx);
                    reader.go_to_paragraph(&id, cx);
                });
            }))
        });
        h_flex()
            .id(("reviewed", i))
            .test_support()
            .role(Role::ListItem)
            .w_full()
            .items_start()
            .gap_3()
            .p_3()
            .border_b_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(small(label.clone()))
                    .when(!draft.is_empty(), |texts| texts.child(div().text_color(quiet).line_through().child(draft)))
                    .children(row.text.as_deref().map(readable))
                    .children(row.reason.as_ref().map(|reason| small(format!("Lý do: {reason}")).italic())),
            )
            .children(go)
            .into_any_element()
    }
}

impl Render for ReviewDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let count = self.rows.len();
        let body = v_flex().id("review-dialog").test_support().gap_3().text_sm();
        if count == 0 {
            return body.child(div().text_color(quiet).child("Lượt soát chưa sửa đoạn nào của bản dịch này."));
        }
        let about = format!(
            "{count} đoạn trên {}. Bản nháp gạch ngang, bản sau khi soát ở dưới. Đoạn lấy từ bộ nhớ đệm không qua lượt soát lần này nên không có trong danh sách.",
            self.all
        );
        let choices = std::iter::once((None, format!("Tất cả · {count}"))).chain(self.pages.iter().map(|(page, n)| {
            let name = page.map_or_else(|| "Không rõ trang".into(), |page| format!("Trang {}", page + 1));
            (Some(*page), format!("{name} · {n}"))
        }));
        let choices = choices.enumerate().map(|(i, (page, label))| {
            let chip = Button::new(("review-page", i)).ghost().xsmall().rounded(px(99.0)).selected(self.page == page).label(label);
            chip.on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
        });
        let choices: Vec<_> = choices.collect();
        let height = (window.viewport_size().height * 0.5).max(px(200.0));
        body.child(div().text_color(quiet).child(about))
            .child(h_flex().id("review-pages").flex_wrap().gap_1().max_h(px(88.0)).overflow_y_scroll().children(choices))
            .child(
                div()
                    .id("review-rows")
                    .role(Role::List)
                    .aria_label("Các chỗ lượt soát đã sửa")
                    .relative()
                    .h(height)
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(list(self.list.clone(), cx.processor(|this, i: usize, _, cx| this.row(i, cx))).size_full())
                    .child(Scrollbar::vertical(&self.list)),
            )
    }
}
