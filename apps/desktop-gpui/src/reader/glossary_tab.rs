//! The panel with the terms of the translation. A press on a translation writes another one in its place; the next rebuild uses it.

use std::path::Path;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, FontWeight, ListAlignment, ListState, Role, SharedString, Subscription, Window, div, list, px};

use super::Reader;
use crate::edits::glossary::Row;
use crate::edits::glossary_path;
use crate::edits::guard::{norm_term, strip};
use crate::notes::Status;
use crate::shell::log::REVEAL;
use crate::state::AppState;
use crate::toasts::Message;

pub(super) struct GlossaryTab {
    filter: Entity<InputState>,
    /// The original of the term whose translation is being written.
    editing: Option<String>,
    editor: Entity<InputState>,
    new_source: Entity<InputState>,
    new_target: Entity<InputState>,
    /// Why the new term was not added.
    problem: Option<&'static str>,
    /// Every term, and the places of the ones that pass the filter.
    rows: Vec<Row>,
    shown: Vec<usize>,
    /// The terms or the filter changed since `rows` was made.
    is_stale: bool,
    list: ListState,
}

impl GlossaryTab {
    pub fn new(subscriptions: &mut Vec<Subscription>, window: &mut Window, cx: &mut Context<Reader>) -> Self {
        let mut input = |hint: &'static str| cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let (filter, editor) = (input("Lọc thuật ngữ"), input("Bản dịch"));
        let (new_source, new_target) = (input("Thuật ngữ gốc"), input("Bản dịch"));
        subscriptions.push(cx.subscribe(&filter, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.glossary_tab.is_stale = true;
                cx.notify();
            }
        }));
        subscriptions.push(cx.subscribe_in(&editor, window, |this, _, event, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => this.keep_term(true, window, cx),
            InputEvent::Blur => this.keep_term(false, window, cx),
            InputEvent::Focus => {}
        }));
        for input in [&new_source, &new_target] {
            subscriptions.push(cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.glossary_tab.problem = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.add_term(window, cx),
                _ => {}
            }));
        }
        Self {
            filter,
            editing: None,
            editor,
            new_source,
            new_target,
            problem: None,
            rows: Vec::new(),
            shown: Vec::new(),
            is_stale: true,
            list: ListState::new(0, ListAlignment::Top, px(400.0)),
        }
    }

    pub fn show_again(&mut self) {
        self.is_stale = true;
    }

    /// Leaves a term as it was. Gives false when none is being written.
    pub fn cancel(&mut self) -> bool {
        self.editing.take().is_some()
    }

    fn query(&self, cx: &App) -> String {
        self.filter.read(cx).value().trim().to_lowercase()
    }

    fn show(&mut self, rows: Vec<Row>, cx: &App) {
        let query = self.query(cx);
        let wanted = |row: &Row| query.is_empty() || [&row.source, &row.target].iter().any(|text| text.to_lowercase().contains(&query));
        let shown: Vec<usize> = rows.iter().enumerate().filter(|(_, row)| wanted(row)).map(|(i, _)| i).collect();
        let top = self.list.logical_scroll_top();
        self.list.splice(0..self.shown.len(), shown.len());
        self.list.scroll_to(top);
        (self.rows, self.shown, self.is_stale) = (rows, shown, false);
    }
}

impl Reader {
    /// Why terms cannot be changed now.
    fn terms_locked(&self, cx: &App) -> Option<SharedString> {
        self.is_worked_on(cx).then(|| "Đang dịch hoặc dựng lại tài liệu này; chờ xong rồi sửa thuật ngữ.".into())
    }

    fn edit_term(&mut self, source: &str, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.glossary_tab.editing = Some(source.into());
        self.glossary_tab.editor.update(cx, |editor, cx| {
            editor.set_value(target.to_owned(), window, cx);
            editor.focus(window, cx);
        });
        cx.notify();
    }

    /// Keeps what was written. An empty translation is not one: after Enter the caret stays there, after going elsewhere the old one is back.
    fn keep_term(&mut self, entered: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.glossary_tab.editing.clone() else { return };
        let target = self.glossary_tab.editor.read(cx).value();
        let kept = self.terms_locked(cx).is_none() && self.edits().cloned().is_some_and(|edits| edits.update(cx, |edits, cx| edits.set_term(&source, &target, cx)));
        if kept || !entered {
            self.glossary_tab.editing = None;
        }
        if kept && entered {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn add_term(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &self.glossary_tab;
        let [source, target] = [&tab.new_source, &tab.new_target].map(|input| strip(&input.read(cx).value()).to_owned());
        if source.is_empty() || target.is_empty() || self.terms_locked(cx).is_some() {
            return;
        }
        if tab.rows.iter().any(|row| norm_term(&row.source) == norm_term(&source)) {
            self.glossary_tab.problem = Some("Thuật ngữ này đã có trong bảng; bấm vào bản dịch của nó để sửa.");
            cx.notify();
            return;
        }
        let Some(edits) = self.edits().cloned() else { return };
        if edits.update(cx, |edits, cx| edits.set_term(&source, &target, cx)) {
            for input in [self.glossary_tab.new_source.clone(), self.glossary_tab.new_target.clone()] {
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
            self.glossary_tab.new_source.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    /// Saves the table the last run used as a CSV file.
    fn export_terms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(translation) = self.translation() else { return };
        let out_dir = translation.out_dir.clone();
        let path = |key| glossary_path(&out_dir, &translation.result, key);
        let Some(csv) = path("glossary_effective").filter(|path| path.exists()).or_else(|| path("glossary")) else { return };
        let name = csv.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.ask_where(&name, window, cx, move |this, dest, window, cx| {
            let state = AppState::global(cx).read(cx);
            let backend = state.backend().clone();
            let saving = state.run(async move {
                let text = std::fs::read_to_string(&csv).map_err(|error| error.to_string())?;
                backend.save_glossary_csv(out_dir, dest.to_string_lossy().into_owned(), text).await
            });
            let scope = this.document.pdf.clone();
            cx.spawn_in(window, async move |_, cx| {
                let saved = saving.await;
                let _ = cx.update(|window, cx| {
                    match saved {
                        Ok(path) => Message::new(path.clone()).title("Đã lưu bảng thuật ngữ").action(REVEAL, move |_, cx| cx.reveal_path(Path::new(&path))),
                        Err(why) => Message::error(why).title("Không xuất được bảng thuật ngữ"),
                    }
                    .scope(scope)
                    .show(window, cx);
                });
            })
            .detach();
        });
    }

    pub(super) fn glossary_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let say = |text: SharedString| div().px_3().text_sm().text_color(muted).child(text);
        let Some(edits) = self.edits().cloned() else {
            return say("Dịch tài liệu để có bảng thuật ngữ. Bảng được rút tự động ở bước đầu, bạn sửa được rồi dựng lại.".into()).into_any_element();
        };
        let edits = edits.read(cx);
        let broken = match edits.base() {
            _ if edits.is_loading() => return say("Đang đọc…".into()).into_any_element(),
            Some(Err(why)) => Some(format!("Không đọc được bảng thuật ngữ: {why}").into()),
            _ => if let Status::Broken(why) = edits.terms_status() { Some(why.clone()) } else { None },
        };
        if self.glossary_tab.is_stale {
            let rows = edits.glossary();
            self.glossary_tab.show(rows, cx);
        }
        let tab = &self.glossary_tab;
        let (all, shown, query) = (tab.rows.len(), tab.shown.len(), tab.query(cx));
        let edited = tab.rows.iter().filter(|row| row.edited).count();
        let count = if query.is_empty() { format!("{all} thuật ngữ") } else { format!("{shown}/{all} thuật ngữ") };
        let count = if edited > 0 { format!("{count} · {edited} đã sửa") } else { count };
        let locked = self.terms_locked(cx);
        let editable = locked.is_none() && broken.is_none();
        let help = locked.unwrap_or_else(|| "Bấm vào bản dịch để sửa (Enter lưu, Esc hủy), rồi dựng lại: chỉ các đoạn chứa thuật ngữ đã sửa được dịch lại.".into());
        let export = Button::new("export-terms").outline().xsmall().icon(Icon::new(IconName::Download)).label("Xuất CSV").disabled(all == 0);
        let export = export.on_click(cx.listener(|this, _, window, cx| this.export_terms(window, cx)));
        let state = tab.list.clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                h_flex()
                    .px_3()
                    .gap_2()
                    .child(div().id("terms-count").test_support().role(Role::Status).aria_label(count.clone()).flex_1().text_xs().text_color(muted).child(count))
                    .child(export),
            )
            .child(div().px_3().child(Input::new(&tab.filter).small().aria_label("Lọc thuật ngữ").prefix(Icon::new(IconName::Search).small().text_color(muted))))
            .children(broken.map(|why: SharedString| div().id("terms-broken").test_support().px_3().child(Alert::error("why-terms", why))))
            .child(say(help).text_xs())
            .when(shown == 0, |tab| {
                tab.child(say(if all == 0 { "Bảng chưa có thuật ngữ nào.".into() } else { format!("Không có thuật ngữ nào khớp “{query}”.").into() }))
            })
            .child(
                div()
                    .id("terms-list")
                    .role(Role::List)
                    .aria_label("Bảng thuật ngữ")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list(state.clone(), cx.processor(move |this, i: usize, _, cx| this.term_row(i, editable, cx))).size_full())
                    .child(Scrollbar::vertical(&state)),
            )
            .when(editable, |tab| tab.child(self.new_term(cx)))
            .into_any_element()
    }

    fn term_row(&mut self, i: usize, editable: bool, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.glossary_tab;
        let Some(row) = tab.shown.get(i).and_then(|at| tab.rows.get(*at)).cloned() else { return div().into_any_element() };
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let marks = row.edited.then(|| {
            let (tag, about, undo) = match &row.base {
                Some(base) => ("đã sửa", format!("Bản máy rút: {base}"), format!("Quay về bản máy rút: {base}")),
                None => ("đã thêm", "Thuật ngữ bạn thêm".into(), "Xóa thuật ngữ đã thêm".into()),
            };
            let source = row.source.clone();
            let reset = Button::new(("term-reset", i)).ghost().xsmall().icon(Icon::new(IconName::RotateCcw)).accessibility_label(format!("Bỏ chỗ sửa của {source}")).tooltip(undo);
            h_flex()
                .flex_none()
                .gap_1()
                .child(div().id(("term-tag", i)).tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx)).child(Tag::secondary().small().child(tag)))
                .when(editable, |marks| {
                    marks.child(reset.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(edits) = this.edits().cloned() {
                            edits.update(cx, |edits, cx| edits.remove_term(&source, cx));
                        }
                    })))
                })
        });
        let target = if tab.editing.as_deref() == Some(row.source.as_str()) {
            let empty = strip(&tab.editor.read(cx).value()).is_empty();
            v_flex()
                .gap_1()
                .child(Input::new(&tab.editor).small().aria_label(format!("Bản dịch của {}", row.source)))
                .when(empty, |field| field.child(div().text_xs().text_color(theme.danger).child("Bản dịch không được để trống")))
                .into_any_element()
        } else {
            let (source, target) = (row.source.clone(), row.target.clone());
            div()
                .id(("term", i))
                .test_support()
                .role(Role::Button)
                .aria_label(format!("Sửa bản dịch của {source}: {target}"))
                .mx_neg_1()
                .px_1()
                .rounded(theme.radius)
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(row.target)
                .when(editable, |text| {
                    text.cursor_text().hover(|text| text.bg(theme.sidebar_accent)).on_click(cx.listener(move |this, _, window, cx| this.edit_term(&source, &target, window, cx)))
                })
                .into_any_element()
        };
        let row = v_flex()
            .py_1p5()
            .gap_0p5()
            .border_b_1()
            .border_color(theme.border)
            .child(h_flex().gap_2().child(div().flex_1().min_w_0().text_xs().text_color(quiet).child(row.source)).children(marks))
            .child(target);
        div().w_full().px_3().child(row).into_any_element()
    }

    fn new_term(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tab = &self.glossary_tab;
        let empty = [&tab.new_source, &tab.new_target].iter().any(|input| strip(&input.read(cx).value()).is_empty());
        v_flex()
            .px_3()
            .gap_2()
            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("Thêm thuật ngữ"))
            .child(Input::new(&tab.new_source).small().aria_label("Thuật ngữ gốc mới"))
            .children(tab.problem.map(|why| div().id("term-problem").test_support().text_xs().text_color(cx.theme().danger).child(why)))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&tab.new_target).small().aria_label("Bản dịch của thuật ngữ mới")))
                    .child(Button::new("term-add").small().label("Thêm").disabled(empty).on_click(cx.listener(|this, _, window, cx| this.add_term(window, cx)))),
            )
    }
}
