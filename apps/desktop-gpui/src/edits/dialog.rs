//! Changing the translation of a paragraph. Placeholders and tags are chips that cannot be broken, and what the core would refuse cannot be
//! saved.

use std::collections::HashSet;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{InlineToken, InputContent, InputEvent, Textarea, TextareaState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, FontWeight, Role, SharedString, Subscription, Window, div, px};

use super::glossary::Row;
use super::guard::{Difference, explain, token_label, token_ranges, tokens};
use crate::actions::hint;
use crate::reader::Reader;
use crate::reader::paragraph_map::Paragraph;
use crate::theme::SERIF;
use crate::toasts::Message;

/// A window narrower than this shows the two texts one above the other.
const SIDE_BY_SIDE: f32 = 760.0;

pub struct EditDialog {
    reader: Entity<Reader>,
    paragraph: Paragraph,
    label: String,
    input: Entity<TextareaState>,
    /// What the paragraph says now.
    before: SharedString,
    edited: bool,
    refusal: Option<String>,
    /// Other paragraphs that change with this one.
    same: usize,
    terms: Vec<Row>,
    /// The placeholders and tags of the source text, each once.
    known: Vec<String>,
    failure: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

/// `text` with its placeholders and tags as chips. Only the ones the source text has: a "<" typed by the user must not swallow what follows.
fn with_chips(text: SharedString, known: &[String]) -> InputContent {
    let known: HashSet<&str> = known.iter().map(String::as_str).collect();
    let mut content = InputContent::new(text.clone());
    for range in token_ranges(&text) {
        let token = &text[range.clone()];
        if known.contains(token) {
            let chip = InlineToken::new(token.to_owned(), token.to_owned()).with_label(token_label(token));
            // A tag over two lines cannot be a chip; it stays text.
            content = content.clone().with_token(range, chip).unwrap_or(content);
        }
    }
    content
}

pub fn open(reader: Entity<Reader>, paragraph: Paragraph, window: &mut Window, cx: &mut App) {
    let Some(edits) = reader.read(cx).edits().cloned() else { return };
    let view = cx.new(|cx| {
        let edits = edits.read(cx);
        let edit = edits.edit_of(&paragraph);
        let before: SharedString = edit.map_or(&paragraph.raw_translation, |edit| &edit.translation).replace("\r\n", "\n").replace('\r', "\n").into();
        let mut known: Vec<String> = Vec::new();
        for token in tokens(&paragraph.raw_source) {
            if !known.iter().any(|known| known == token) {
                known.push(token.to_owned());
            }
        }
        let (edited, refusal, terms) = (edit.is_some(), edits.refusal(&paragraph), edits.terms_in(&paragraph));
        let map = reader.read(cx).map();
        let (label, same) = (map.label(&paragraph), super::same_source(map, &paragraph));
        let content = with_chips(before.clone(), &known);
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx);
            input.set_value(content, window, cx);
            input
        });
        let subscriptions = [cx.subscribe_in(&input, window, EditDialog::typed), cx.observe(&reader, |_, _, cx| cx.notify())];
        EditDialog { reader, paragraph, label, input, before, edited, refusal, same, terms, known, failure: None, _subscriptions: subscriptions }
    });
    let input = view.read(cx).input.clone();
    window.open_dialog(cx, move |dialog, window, cx| {
        let title = h_flex().gap_2().child("Sửa bản dịch").when(view.read(cx).edited, |title| title.child(Tag::secondary().small().child("Đã sửa tay")));
        dialog
            .title(title)
            .w(px(if window.viewport_size().width < px(SIDE_BY_SIDE) { 560.0 } else { 880.0 }))
            // Enter belongs to the text.
            .on_ok(|_, _, _| false)
            .child(view.clone())
            .footer(view.update(cx, |this, cx| this.footer(cx)))
    });
    // A dialog takes the focus for itself when it opens.
    input.update(cx, |input, cx| input.focus(window, cx));
}

impl EditDialog {
    fn typed(&mut self, input: &Entity<TextareaState>, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Change => {
                self.failure = None;
                // Tags that were typed or pasted become chips. While an accent is being composed nothing may change; the next letter does it.
                let content = with_chips(input.read(cx).value(), &self.known);
                let _ = input.update(cx, |input, cx| input.set_tokens(content, cx));
                cx.notify();
            }
            InputEvent::PressEnter { secondary: true, .. } => self.save(true, window, cx),
            _ => {}
        }
    }

    fn text(&self, cx: &App) -> SharedString {
        self.input.read(cx).value()
    }

    fn can_save(&self, cx: &App) -> bool {
        let text = self.text(cx);
        text != self.before && explain(&self.paragraph.raw_source, &text).is_none() && self.reader.read(cx).edits_locked(cx).is_none()
    }

    fn save(&mut self, rebuild: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_save(cx) {
            return;
        }
        let Some(edits) = self.reader.read(cx).edits().cloned() else { return };
        let text = self.text(cx);
        if let Err(why) = edits.update(cx, |edits, cx| edits.save(&self.paragraph, &text, cx)) {
            self.failure = Some(why);
            cx.notify();
            return;
        }
        window.close_dialog(cx);
        self.reader.update(cx, |reader, cx| {
            if rebuild {
                reader.rebuild_all(window, cx);
                return;
            }
            let this = cx.weak_entity();
            Message::new("Chữ mới đang hiện trên trang. Dựng lại để ghi vào file PDF.")
                .title("Đã lưu chỗ sửa")
                .scope(reader.path().to_owned())
                .action("Xem và dựng lại", move |window, cx| {
                    let _ = this.update(cx, |reader, cx| reader.open_rebuild(window, cx));
                })
                .show(window, cx);
        });
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        self.reader.update(cx, |reader, cx| reader.drop_edit(&self.paragraph, window, cx));
    }

    /// Puts a tag that was deleted back, where the caret is.
    fn insert(&self, token: &str, window: &mut Window, cx: &mut Context<Self>) {
        let chip = InlineToken::new(token.to_owned(), token.to_owned()).with_label(token_label(token));
        self.input.update(cx, |input, cx| {
            // Refused only while an accent is being composed.
            let _ = input.replace_with_token(chip, window, cx);
            input.focus(window, cx);
        });
    }

    fn footer(&mut self, cx: &mut Context<Self>) -> DialogFooter {
        let locked = self.reader.read(cx).edits_locked(cx).is_some();
        let blocked = !self.can_save(cx);
        let restore = self.edited.then(|| {
            Button::new("edit-restore")
                .ghost()
                .icon(Icon::new(IconName::RotateCcw))
                .label("Về bản máy dịch")
                .tooltip("Bỏ bản sửa tay, dùng lại bản dịch của máy ở lần dựng lại sau")
                .disabled(locked)
                .on_click(cx.listener(|this, _, window, cx| this.restore(window, cx)))
        });
        DialogFooter::new()
            .items_center()
            .children(restore)
            .child(div().flex_1())
            .child(Button::new("edit-cancel").outline().label("Hủy").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(
                Button::new("edit-save")
                    .outline()
                    .label("Lưu chỗ sửa")
                    .tooltip("Lưu, để sửa thêm đoạn khác rồi dựng lại một lần")
                    .disabled(blocked)
                    .on_click(cx.listener(|this, _, window, cx| this.save(false, window, cx))),
            )
            .child(
                Button::new("edit-rebuild")
                    .primary()
                    .label("Lưu và dựng lại")
                    .tooltip(hint("Chữ mới hiện ngay trên trang, file PDF được dựng lại ngầm", &["⌘", "Enter"]))
                    .disabled(blocked)
                    .on_click(cx.listener(|this, _, window, cx| this.save(true, window, cx))),
            )
    }

    fn chips(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let missing = Difference::of_tokens(&self.paragraph.raw_source, &self.text(cx)).missing;
        let quiet = cx.theme().muted_foreground;
        let chips: Vec<_> = self
            .known
            .iter()
            .enumerate()
            .map(|(i, token)| {
                if !missing.contains(token) {
                    return div().px_1().rounded(px(4.0)).bg(cx.theme().muted).text_xs().child(token_label(token)).into_any_element();
                }
                let token = token.clone();
                Button::new(("missing-token", i))
                    .danger()
                    .xsmall()
                    .label(format!("{} +", token_label(&token)))
                    .tooltip(format!("Đã bị xóa. Bấm để chèn lại {token} vào chỗ con trỏ."))
                    .on_click(cx.listener(move |this, _, window, cx| this.insert(&token, window, cx)))
                    .into_any_element()
            })
            .collect();
        (!chips.is_empty()).then(|| h_flex().flex_wrap().gap_1().child(div().text_xs().text_color(quiet).child("Giữ nguyên:")).children(chips))
    }
}

/// The terms of the glossary in a paragraph: the translation, then the original.
pub fn term_list(terms: &[Row], cx: &App) -> impl IntoElement + use<> {
    let quiet = cx.theme().muted_foreground;
    h_flex().id("terms").test_support().role(Role::List).aria_label("Thuật ngữ trong đoạn").flex_wrap().gap_x_4().gap_y_1().text_sm().children(
        terms.iter().map(|term| {
            h_flex()
                .gap_1p5()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(term.target.clone()))
                .child(div().text_color(quiet).child(term.source.clone()))
        }),
    )
}

impl Render for EditDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let heading = |text: &'static str| div().font_weight(FontWeight::MEDIUM).child(text);
        let source = if self.paragraph.source.is_empty() { "(không có chữ gốc)".into() } else { self.paragraph.source.clone() };
        let original = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(heading("Bản gốc"))
            .child(
                div()
                    .id("edit-source")
                    .test_support()
                    .max_h(px(280.0))
                    .overflow_y_scroll()
                    .p_3()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().muted)
                    .font_family(SERIF)
                    .text_size(px(15.0))
                    .line_height(px(23.0))
                    .child(source),
            )
            .when(!self.terms.is_empty(), |side| side.child(term_list(&self.terms, cx)));
        let why = self.failure.clone().or_else(|| explain(&self.paragraph.raw_source, &self.text(cx)).map(SharedString::from));
        let translation = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(heading("Bản dịch"))
            .children(self.chips(cx))
            .child(Textarea::new(&self.input).aria_label("Bản dịch").h(px(220.0)))
            .child(div().text_xs().text_color(quiet).child("Giữ nguyên các con số và ký hiệu như bản gốc, nếu không lõi dịch sẽ từ chối chỗ sửa."))
            .children(why.map(|why| div().id("edit-problem").test_support().role(Role::Alert).text_sm().text_color(cx.theme().danger).child(why)));
        let narrow = window.viewport_size().width < px(SIDE_BY_SIDE);
        let texts = if narrow { v_flex() } else { h_flex().items_start() };
        let refusal = self.refusal.as_ref().map(|why| {
            Alert::error("edit-refused", format!("Lần sửa trước bị từ chối: {why}. Trang đang hiện bản máy dịch; sửa lại cho đúng rồi lưu."))
        });
        let same = (self.same > 0).then(|| Alert::warning("edit-same", format!("Có {} đoạn khác có chữ gốc giống hệt. Chúng cũng đổi theo.", self.same)));
        let locked = self.reader.read(cx).edits_locked(cx).map(|why| div().id("edit-locked").test_support().text_color(cx.theme().danger).child(why));
        v_flex()
            .id("edit-dialog")
            .test_support()
            .gap_4()
            .text_sm()
            .child(div().text_color(quiet).child(self.label.clone()))
            .child(texts.gap_4().child(original).child(translation))
            .children(refusal)
            .children(same)
            .children(locked)
    }
}
