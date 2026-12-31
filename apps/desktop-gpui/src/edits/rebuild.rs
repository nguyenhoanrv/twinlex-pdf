//! What the next rebuild applies, to look at before it runs. What is unticked is taken back.

use std::collections::HashSet;

use gpui_kit::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, FontWeight, SharedString, Subscription, Window, div, px};

use super::guard::readable;
use super::pending::{Change, Summary, TermChange};
use crate::reader::Reader;

pub struct RebuildDialog {
    reader: Entity<Reader>,
    changes: Vec<Change>,
    unticked: HashSet<usize>,
    summary: Summary,
    _subscription: Subscription,
}

pub fn open(reader: Entity<Reader>, window: &mut Window, cx: &mut App) {
    let Some(edits) = reader.read(cx).edits() else { return };
    let changes = edits.read(cx).changes();
    let view = cx.new(|cx| {
        let summary = reader.read(cx).rebuild_summary(&changes.iter().collect::<Vec<_>>(), cx);
        let subscription = cx.observe(&reader, |_, _, cx| cx.notify());
        RebuildDialog { reader, changes, unticked: HashSet::new(), summary, _subscription: subscription }
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .title("Xem lại trước khi dựng lại")
            .w(px(760.0))
            .on_ok({
                let view = view.clone();
                move |_, window, cx| view.update(cx, |this, cx| this.confirm(window, cx))
            })
            .child(view.clone())
            .footer(view.update(cx, |this, cx| this.footer(cx)))
    });
}

impl RebuildDialog {
    fn tick(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        if on { self.unticked.remove(&i) } else { self.unticked.insert(i) };
        self.summary = self.reader.read(cx).rebuild_summary(&self.split().0, cx);
        cx.notify();
    }

    /// The changes that are ticked, and the others.
    fn split(&self) -> (Vec<&Change>, Vec<&Change>) {
        let (kept, dropped): (Vec<_>, Vec<_>) = self.changes.iter().enumerate().partition(|(i, _)| !self.unticked.contains(i));
        (kept.into_iter().map(|(_, change)| change).collect(), dropped.into_iter().map(|(_, change)| change).collect())
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.changes.is_empty() || self.reader.read(cx).edits_locked(cx).is_some() {
            return false;
        }
        let (kept, dropped) = self.split();
        let (rebuild, dropped): (bool, Vec<Change>) = (!kept.is_empty(), dropped.into_iter().cloned().collect());
        let estimate = self.summary.estimate.clone();
        self.reader.update(cx, |reader, cx| {
            reader.cancel_edits(&dropped, rebuild, window, cx);
            if rebuild {
                reader.rebuild(estimate, window, cx);
            }
        });
        true
    }

    fn footer(&mut self, cx: &mut Context<Self>) -> DialogFooter {
        let locked = self.reader.read(cx).edits_locked(cx);
        let kept = self.changes.len() - self.unticked.len();
        let line: SharedString = match &locked {
            Some(why) => why.clone(),
            None if kept > 0 => self.summary.line().into(),
            None => "Không còn mục nào được chọn.".into(),
        };
        let go = Button::new("rebuild-go");
        let go = if kept > 0 { go.primary().label(format!("Dựng lại {kept} mục")) } else { go.danger().label("Hủy mọi chỗ sửa") };
        DialogFooter::new()
            .items_center()
            .child(div().id("rebuild-summary").test_support().flex_1().min_w_0().text_xs().text_color(cx.theme().muted_foreground).child(line))
            .child(Button::new("rebuild-later").outline().label("Dựng lại sau").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(go.disabled(locked.is_some() || self.changes.is_empty()).on_click(cx.listener(|this, _, window, cx| {
                if this.confirm(window, cx) {
                    window.close_dialog(cx);
                }
            })))
    }

    fn change(&self, change: &Change, cx: &App) -> AnyElement {
        let quiet = cx.theme().muted_foreground;
        let old = |text: String| div().text_color(quiet).line_through().child(text);
        let small = |text: String| div().text_xs().text_color(quiet).child(text);
        match change {
            Change::Paragraph { paragraph, before, after, restore } => v_flex()
                .gap_1()
                .child(small(self.reader.read(cx).map().label(paragraph)))
                .child(old(readable(before)))
                .children(after.as_deref().map(readable))
                .when(*restore, |row| row.child(small("Về bản máy dịch".into())))
                .into_any_element(),
            Change::Term { source, change, before, after } => {
                let (before, after) = (before.clone(), after.clone().unwrap_or_default());
                let row = h_flex().flex_wrap().gap_1().child(div().font_weight(FontWeight::MEDIUM).child(format!("{source}:")));
                match change {
                    TermChange::Added => row.child(format!("thêm mới “{after}”")),
                    TermChange::Removed => row.child(format!("xóa thuật ngữ đã thêm “{}”", before.unwrap_or_default())),
                    TermChange::Changed => row.children(before.map(old)).child("→").child(after),
                    TermChange::Reverted => row.children(before.map(old)).child("→").child(format!("về bản máy rút “{after}”")),
                }
                .into_any_element()
            }
        }
    }

    fn group(&self, title: &'static str, terms: bool, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let border = cx.theme().border;
        let rows: Vec<_> = self
            .changes
            .iter()
            .enumerate()
            .filter(|(_, change)| matches!(change, Change::Term { .. }) == terms)
            .map(|(i, change)| {
                let name = match change {
                    Change::Paragraph { paragraph, .. } => format!("Giữ chỗ sửa ở {}", self.reader.read(cx).map().label(paragraph)),
                    Change::Term { source, .. } => format!("Giữ thuật ngữ {source}"),
                };
                let ticked = !self.unticked.contains(&i);
                let check = Checkbox::new(("change", i)).checked(ticked).accessibility_label(name).on_change(cx.listener(move |this, on: &bool, _, cx| this.tick(i, *on, cx)));
                h_flex()
                    .items_start()
                    .gap_3()
                    .p_3()
                    .border_b_1()
                    .border_color(border)
                    .when(!ticked, |row| row.opacity(0.6))
                    .child(check)
                    .child(div().flex_1().min_w_0().child(self.change(change, cx)))
            })
            .collect();
        (!rows.is_empty()).then(|| {
            v_flex()
                .gap_2()
                .child(div().font_weight(FontWeight::MEDIUM).child(title))
                .child(v_flex().rounded(cx.theme().radius).border_1().border_color(border).children(rows))
        })
    }

    /// "2 đoạn sửa tay, 1 thuật ngữ"
    fn count(&self) -> String {
        let count = |is: fn(&Change) -> bool, what: &str| {
            let n = self.changes.iter().filter(|change| is(change)).count();
            (n > 0).then(|| format!("{n} {what}"))
        };
        let parts = [
            count(|c| matches!(c, Change::Paragraph { restore: false, .. }), "đoạn sửa tay"),
            count(|c| matches!(c, Change::Paragraph { restore: true, .. }), "đoạn về bản máy dịch"),
            count(|c| matches!(c, Change::Term { .. }), "thuật ngữ"),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }
}

impl Render for RebuildDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let body = v_flex().id("rebuild-dialog").test_support().gap_4().text_sm();
        if self.changes.is_empty() {
            return body.child(div().text_color(quiet).child("Không còn chỗ sửa nào chưa dựng lại."));
        }
        let about = format!("{}. Bỏ chọn mục nào thì chỗ sửa đó bị hủy. Chỉ các đoạn liên quan được dịch lại.", self.count());
        body.child(div().text_color(quiet).child(about))
            .children(self.group("Đoạn đã sửa", false, cx))
            .children(self.group("Thuật ngữ đã sửa", true, cx))
    }
}
