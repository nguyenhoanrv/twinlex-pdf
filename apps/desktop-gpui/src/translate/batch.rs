//! The dialog that translates several documents of the library, each as a whole and with the same choices, one after the other.

use std::collections::HashMap;

use desktop_core::sidecar_files::RunRecord;
use desktop_core::translate::expected_out_dir;
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, FontWeight, SharedString, Subscription, Window, div, px};

use super::contents::Contents;
use super::dialog::{blocker, estimate_words};
use super::estimate::{Basis, Estimate};
use super::model_choice::ModelChoice;
use super::options::{Detected, RunOptions};
use super::source_lang::Lang;
use crate::page_set::PageSet;
use crate::queue::Queue;
use crate::queue::jobs::Order;
use crate::state::AppState;
use crate::toasts::Message;

#[derive(Clone, Debug, PartialEq)]
pub struct BatchDoc {
    pub pdf: String,
    pub title: String,
    /// Why it is left out.
    pub skip: Option<&'static str>,
}

struct BatchDialog {
    docs: Vec<BatchDoc>,
    /// Read one after the other.
    contents: HashMap<String, (Entity<Contents>, Subscription)>,
    choice: Entity<ModelChoice>,
    options: Entity<RunOptions>,
    _subscriptions: Vec<Subscription>,
}

/// What a document adds to the batch.
enum Part {
    Skipped(SharedString),
    Counting,
    Ready(Estimate, Lang),
}

pub fn open(docs: Vec<BatchDoc>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| BatchDialog::new(docs, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let choice = view.read(cx).choice.clone();
        if let Some(form) = choice.read(cx).form().cloned() {
            let footer = choice.update(cx, |choice, cx| choice.form_footer(cx));
            return dialog.title("Chọn AI để dịch").w(px(600.0)).on_ok(|_, _, _| false).child(form).when_some(footer, |d, f| d.footer(f));
        }
        let start = view.clone();
        dialog
            .title(format!("Dịch {} tài liệu", view.read(cx).docs.len()))
            .w(px(600.0))
            .on_ok(move |_, window, cx| start.update(cx, |this, cx| this.start(window, cx)))
            .child(view.clone())
            .footer(view.update(cx, |this, cx| this.footer(cx)))
    });
}

impl BatchDialog {
    fn new(docs: Vec<BatchDoc>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let choice = cx.new(|cx| ModelChoice::new(window, cx));
        let options = cx.new(|cx| RunOptions::new(None, true, cx));
        let subscriptions = vec![
            cx.observe(&choice, |_, _, cx| cx.notify()),
            cx.observe(&options, |_, _, cx| cx.notify()),
            cx.observe(&Queue::global(cx), |_, _, cx| cx.notify()),
            cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
        ];
        let mut dialog = Self { docs, contents: HashMap::new(), choice, options, _subscriptions: subscriptions };
        dialog.read_next(cx);
        dialog
    }

    fn read_next(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let reads = |contents: &Contents| contents.failure().is_none() && !contents.is_counted();
        if self.contents.values().any(|(contents, _)| reads(contents.read(cx))) {
            return;
        }
        let Some(doc) = self.docs.iter().find(|doc| doc.skip.is_none() && !self.contents.contains_key(&doc.pdf)) else { return };
        let contents = Contents::read(&doc.pdf, cx);
        let changes = cx.observe(&contents, |this, _, cx| this.read_next(cx));
        self.contents.insert(doc.pdf.clone(), (contents, changes));
    }

    fn model(&self, cx: &App) -> Option<String> {
        Some(AppState::global(cx).read(cx).settings().model.trim().to_owned()).filter(|model| !model.is_empty())
    }

    fn part(&self, doc: &BatchDoc, cx: &App) -> Part {
        if let Some(why) = doc.skip {
            return Part::Skipped(why.into());
        }
        let Some(contents) = self.contents.get(&doc.pdf).map(|(contents, _)| contents.read(cx)) else { return Part::Counting };
        if let Some(why) = contents.failure() {
            return Part::Skipped(format!("Không đọc được PDF để ước tính: {why}").into());
        }
        if !contents.is_counted() {
            return Part::Counting;
        }
        let queue = Queue::global(cx).read(cx);
        let history: Vec<&RunRecord> = queue.runs().iter().map(|run| &run.run).collect();
        let (options, model) = (self.options.read(cx), self.model(cx));
        let lang = options.lang_or(contents.lang());
        let basis = Basis { history: &history, model: model.as_deref(), review: options.review, lang };
        let estimate = basis.estimate(&PageSet::whole(contents.pages()), &PageSet::default(), |page| contents.chars(page));
        estimate.map_or(Part::Counting, |estimate| Part::Ready(estimate, lang))
    }

    /// The documents that can be translated with their estimates, and whether some are still being read.
    fn ready(&self, cx: &App) -> (Vec<(&BatchDoc, Estimate)>, bool) {
        let mut counting = false;
        let mut ready = Vec::new();
        for doc in &self.docs {
            match self.part(doc, cx) {
                Part::Ready(estimate, _) => ready.push((doc, estimate)),
                Part::Counting => counting = true,
                Part::Skipped(_) => {}
            }
        }
        (ready, counting)
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (ready, counting) = self.ready(cx);
        if ready.is_empty() || counting || AppState::global(cx).read(cx).blocker().is_some() {
            return false;
        }
        let options = self.options.read(cx).for_job(self.model(cx));
        let orders: Vec<Order> = ready
            .into_iter()
            .filter_map(|(doc, estimate)| {
                let out_dir = expected_out_dir(&doc.pdf, None)?.to_string_lossy().into_owned();
                Some(Order { pdf: doc.pdf.clone(), out_dir, pages: None, page_count: Some(estimate.pages), options: options.clone(), earlier_models: Vec::new(), estimate: Some(estimate) })
            })
            .collect();
        let queue = Queue::global(cx);
        let said = queue.update(cx, |queue, cx| {
            let busy = queue.jobs().active().is_some();
            let all = orders.len();
            let added = orders.into_iter().filter(|order| queue.jobs().pending(&order.pdf).next().is_none()).collect::<Vec<_>>();
            let count = added.len();
            for order in added {
                queue.translate(order, cx);
            }
            let left = match all - count {
                0 => String::new(),
                n => format!(" {n} bài đã có trong hàng đợi nên được bỏ qua."),
            };
            match (count, busy) {
                (0, _) => "Các bài đã chọn đều đã có trong hàng đợi.".to_owned(),
                (n, true) => format!("Đã thêm {n} bài vào hàng đợi; chúng chạy khi bài đang dịch xong.{left}"),
                (n, false) => format!("Đã thêm {n} bài vào hàng đợi.{left}"),
            }
        });
        Message::new(said).show(window, cx);
        true
    }

    fn footer(&mut self, cx: &mut Context<Self>) -> DialogFooter {
        let (ready, counting) = self.ready(cx);
        let count = ready.len();
        let total = ready.into_iter().map(|(_, estimate)| estimate).reduce(|a, b| a.with(&b)).filter(|_| !counting);
        let blocked = count == 0 || counting || AppState::global(cx).read(cx).blocker().is_some();
        let label = if count > 1 { format!("Bắt đầu dịch {count} bài") } else { "Bắt đầu dịch".into() };
        let start = cx.listener(|this, _, window, cx| {
            if this.start(window, cx) {
                window.close_dialog(cx);
            }
        });
        DialogFooter::new()
            .items_center()
            .child(estimate_words(total.as_ref(), counting, cx))
            .child(Button::new("cancel-batch").outline().label("Hủy").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("start-batch").primary().label(label).disabled(blocked).on_click(start))
    }
}

impl Render for BatchDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let small = |text: SharedString| div().text_xs().text_color(quiet).child(text);
        let rows: Vec<_> = self
            .docs
            .iter()
            .enumerate()
            .map(|(i, doc)| {
                let (under, side) = match self.part(doc, cx) {
                    Part::Skipped(why) => (Some(why), None),
                    Part::Counting => (None, Some("đang ước tính…".into())),
                    Part::Ready(e, lang) => (Some(lang.name().into()), Some(format!("{} trang · {} · {}", e.pages, e.time(), e.price()).into())),
                };
                h_flex()
                    .id(("batch-doc", i))
                    .test_support()
                    .px_3()
                    .py_2()
                    .gap_3()
                    .when(i > 0, |row| row.border_t_1().border_color(cx.theme().border))
                    .child(v_flex().flex_1().min_w_0().child(div().truncate().font_weight(FontWeight::MEDIUM).child(doc.title.clone())).children(under.map(small)))
                    .children(side.map(|side| small(side).flex_none()))
            })
            .collect();
        let pages: usize = self.ready(cx).0.iter().map(|(_, estimate)| estimate.pages).sum();
        let options = self.options.update(cx, |options, cx| options.fields(Detected::Each, cx));
        v_flex()
            .gap_4()
            .text_sm()
            .child(div().text_color(quiet).child("Mỗi bài được dịch cả tài liệu với cùng lựa chọn, lần lượt trong hàng đợi."))
            .child(v_flex().rounded(cx.theme().radius).border_1().border_color(cx.theme().border).children(rows))
            .when(pages > 0, |body| body.child(format!("Tổng cộng {pages} trang")))
            .child(self.choice.clone())
            .children(blocker(cx))
            .child(options)
    }
}
