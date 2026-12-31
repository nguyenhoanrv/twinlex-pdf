//! The card in which the assistant explains what is selected.

use desktop_core::assist::{AskRequest, AssistMode};
use desktop_core::contracts::assist_request::AskRequestScope;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::TextSelection as WindowSelection;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClipboardItem, Context, Entity, FontWeight, Role, SharedString, Subscription, Window, div, px};

use super::floating::{Floating, Target};
use super::geometry::union;
use super::sidebar::Tab;
use super::Reader;
use crate::assistant::answer::{Answer, Stage};
use crate::assistant::chat::{Passage, cut, new_id};
use crate::notes::text::clean;
use crate::notes::{LONGEST_NOTE, Status};
use crate::reader::document::{SelectedPart, TextSelection};
use crate::safe_markdown::safe_markdown;
use crate::toasts::Message;

/// What is sent of the selected text, as much as the core takes.
const LONGEST: usize = 4000;
/// A longer quote is cut to two lines until the user wants all of it.
const LONG_QUOTE: usize = 160;

#[derive(Clone, Copy, Default, PartialEq)]
enum Saving {
    #[default]
    Not,
    Running,
    Done,
    Failed,
}

/// What the card holds beside its place on the page. Closing it takes the question back.
pub(super) struct Explanation {
    pub answer: Entity<Answer>,
    whole_quote: bool,
    copied: bool,
    saving: Saving,
    _changed: Subscription,
}

impl Reader {
    pub fn explanation(&self) -> Option<&Entity<Answer>> {
        self.explanation.as_ref().map(|explanation| &explanation.answer)
    }

    /// Why nothing can be asked now.
    pub(super) fn cannot_ask(&self, cx: &App) -> Option<SharedString> {
        let Some(chat) = self.chat() else { return Some("Dịch tài liệu để hỏi về nó.".into()) };
        match chat.read(cx).status() {
            Status::Broken(why) => Some(why.clone()),
            _ => None,
        }
    }

    /// The words the user picked in the open card stand in for the whole paragraph.
    fn picked(&self, target: &Target, window: &mut Window, cx: &mut App) -> Option<Target> {
        let words = clean(&WindowSelection::selected_text(window, cx));
        self.card_paragraph().filter(|_| !words.is_empty())?;
        let paragraph = self.map.get(target.paragraph.as_ref()?)?;
        let side = [target.side, target.side.other()].into_iter().find(|side| clean(paragraph.text(*side)).contains(&words))?;
        let part = SelectedPart { page: paragraph.page, boxes: self.shown_boxes(paragraph, side, cx), text: words };
        Some(Target { side, highlight: None, selection: TextSelection { parts: vec![part] }, quote: None, ..target.clone() })
    }

    /// Finds the words picked in the card on the page, to mark only them if the explanation is kept.
    fn find_picked(&self, target: &Target, cx: &mut Context<Self>) {
        let Some((id, words)) = target.paragraph.clone().zip(target.selection.parts.first().map(|part| part.text.clone())) else { return };
        let (pages, side, answer) = (self.files(cx), target.side, self.explanation().cloned());
        let finding = cx.background_spawn(async move { pages.select(&id, side, &words) });
        cx.spawn(async move |this, cx| {
            let Some(found) = finding.await else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(Floating::Explain(target)) = this.floating.as_mut().filter(|_| this.explanation.as_ref().map(|e| &e.answer) == answer.as_ref()) {
                    target.selection = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn passage(target: &Target) -> Passage {
        Passage { quote: cut(&clean(&target.selection.text()), LONGEST), paragraph: target.paragraph.clone(), side: target.side }
    }

    /// Asks for an explanation of what is selected, or of the paragraph of the open card.
    pub fn explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target().cloned() else { return };
        if self.writing || self.explanation.is_some() {
            return;
        }
        let Some(out_dir) = self.translation().map(|t| t.out_dir.clone()) else { return };
        let picked = self.picked(&target, window, cx);
        let in_card = picked.is_some();
        let target = picked.unwrap_or(target);
        let passage = Self::passage(&target);
        if passage.quote.is_empty() {
            return;
        }
        let request = AskRequest {
            mode: AssistMode::Explain,
            model: String::new(),
            out_dir,
            selection: Some(passage.quote),
            paragraph_id: passage.paragraph,
            side: Some(passage.side.into()),
            messages: None,
            scope: Some(AskRequestScope::Passage),
        };
        let answer = Answer::ask(new_id(), request, cx);
        let changed = cx.observe(&answer, |_, _, cx| cx.notify());
        self.explanation = Some(Explanation { answer, whole_quote: false, copied: false, saving: Saving::Not, _changed: changed });
        if in_card {
            self.find_picked(&target, cx);
        }
        self.floating = Some(Floating::Explain(target));
        WindowSelection::clear(window, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Opens the conversation with what is selected as the passage to ask about.
    pub fn ask_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target().cloned() else { return };
        let passage = Self::passage(&self.picked(&target, window, cx).unwrap_or(target));
        self.drop_selection(cx);
        self.close_floating(window, cx);
        self.open_chat(Some(passage), window, cx);
    }

    /// Goes on in the conversation, which starts with the explanation.
    fn go_on_asking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, explanation)) = self.target().cloned().zip(self.explanation().map(|a| a.read(cx).text().clone())) else { return };
        let passage = Self::passage(&target);
        if let Some(chat) = self.chat().cloned() {
            chat.update(cx, |chat, cx| chat.go_on_from(&passage, &explanation, cx));
        }
        self.drop_selection(cx);
        self.close_floating(window, cx);
        self.open_chat(Some(passage), window, cx);
    }

    /// Keeps the explanation as the note of what it is about, under a note that is there.
    fn save_explanation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, text)) = self.target().cloned().zip(self.explanation().map(|a| a.read(cx).text().trim().to_owned())) else { return };
        let Some((notes, answer)) = self.notes().cloned().zip(self.explanation().cloned()) else { return };
        self.saw(Saving::Running, cx);
        let color = self.last_color;
        cx.spawn_in(window, async move |this, cx| {
            let marked = match &target.highlight {
                Some(id) => Ok(id.clone()),
                None => match this.update(cx, |this, cx| this.add_highlights(target.side, target.selection, color, Some(text.clone()), cx)) {
                    Ok(marking) => marking.await,
                    Err(_) => return,
                },
            };
            let saved = marked.and_then(|id| {
                notes.update(cx, |notes, cx| {
                    let old = notes.get(&id).and_then(|h| h.note.clone()).unwrap_or_default();
                    if old.contains(&text) {
                        return Ok(());
                    }
                    let note = if old.is_empty() { text.clone() } else { format!("{old}\n\n{text}") };
                    if note.chars().count() > LONGEST_NOTE {
                        return Err(format!("Ghi chú dài tối đa {LONGEST_NOTE} ký tự.").into());
                    }
                    notes.set_note(&id, &note, cx)
                })
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.explanation() == Some(&answer) {
                    this.saw(if saved.is_ok() { Saving::Done } else { Saving::Failed }, cx);
                }
                match saved {
                    Ok(()) => {
                        let reader = cx.weak_entity();
                        Message::new("Đã lưu giải thích thành ghi chú")
                            .scope(this.path().to_owned())
                            .action("Xem", move |_, cx| {
                                let _ = reader.update(cx, |this, cx| this.open_tab(Tab::Notes, cx));
                            })
                            .show(window, cx);
                    }
                    Err(why) => Message::error(why).title("Không lưu được ghi chú").show(window, cx),
                }
            });
        })
        .detach();
    }

    fn saw(&mut self, saving: Saving, cx: &mut Context<Self>) {
        if let Some(explanation) = &mut self.explanation {
            explanation.saving = saving;
            cx.notify();
        }
    }

    pub(super) fn explain_card(&self, target: &Target, cx: &mut Context<Self>) -> Option<AnyElement> {
        let explanation = self.explanation.as_ref()?;
        let part = target.selection.parts.last()?;
        let area = self.pane(target.side).read(cx).on_screen(part.page, union(&part.boxes)?)?;
        let answer = explanation.answer.read(cx);
        let quote = clean(&target.selection.text());
        let long = quote.chars().count() > LONG_QUOTE;
        let sent = cut(&quote, LONGEST);
        let quote = if sent.len() < quote.len() { format!("“{sent} […]”") } else { format!("“{sent}”") };
        let whole = explanation.whole_quote;
        let muted = cx.theme().muted_foreground;
        let body = v_flex()
            .id("explain-text")
            .gap_2()
            .flex_shrink(1.0)
            .min_h_0()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .items_start()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().muted)
                    .text_xs()
                    .text_color(muted)
                    .child(div().w_full().when(long && !whole, |quote| quote.line_clamp(2).text_ellipsis()).child(quote))
                    .when(long, |card| {
                        card.child(Button::new("explain-quote").link().xsmall().label(if whole { "Thu gọn" } else { "Xem thêm" }).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(explanation) = &mut this.explanation {
                                    explanation.whole_quote = !explanation.whole_quote;
                                    cx.notify();
                                }
                            },
                        )))
                    }),
            )
            .children(answer.has_text().then(|| div().flex_none().text_sm().child(safe_markdown("explanation", answer.text().clone()))))
            .children(answer_state(answer, cx));
        let kept = answer.is_kept();
        let (stage, about, text) = (answer.stage().clone(), answer.about(), answer.text().clone());
        let content = v_flex()
            .id("explain-card")
            .test_support()
            .role(Role::Dialog)
            .aria_label("Giải thích")
            .key_context("Card")
            .occlude()
            .gap_2()
            .p_3()
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .child(Icon::new(IconName::Sparkles).small())
                    .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Giải thích"))
                    .child(
                        Button::new("explain-close")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("Đóng (Esc)")
                            .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx))),
                    ),
            )
            .child(body)
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .flex_wrap()
                    .child(div().flex_1().min_w(px(120.0)).text_xs().text_color(muted).child(about))
                    .when(answer.is_open(), |row| {
                        row.child(stop_button("explain-stop", &stage, explanation.answer.clone()))
                    })
                    .when(kept, |row| {
                        let (saving, cannot_mark, cannot_ask) = (explanation.saving, self.cannot_mark(cx), self.cannot_ask(cx));
                        row.child(
                            Button::new("explain-copy")
                                .ghost()
                                .small()
                                .icon(if explanation.copied { IconName::Check } else { IconName::Copy })
                                .label(if explanation.copied { "Đã chép" } else { "Sao chép" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                                    if let Some(explanation) = &mut this.explanation {
                                        explanation.copied = true;
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            Button::new("explain-ask")
                                .ghost()
                                .small()
                                .label("Hỏi tiếp")
                                .disabled(cannot_ask.is_some())
                                .tooltip(cannot_ask.unwrap_or_else(|| "Mở tab Hỏi AI với phần đã chọn và lời giải thích này".into()))
                                .on_click(cx.listener(|this, _, window, cx| this.go_on_asking(window, cx))),
                        )
                        .child(
                            Button::new("explain-save")
                                .primary()
                                .small()
                                .label(match saving {
                                    Saving::Done => "Đã lưu",
                                    Saving::Failed => "Thử lưu lại",
                                    _ => "Lưu thành ghi chú",
                                })
                                .disabled(cannot_mark.is_some() || matches!(saving, Saving::Running | Saving::Done))
                                .tooltip(cannot_mark.unwrap_or_else(|| "Đánh dấu phần đã chọn và lưu lời giải thích làm ghi chú".into()))
                                .on_click(cx.listener(|this, _, window, cx| this.save_explanation(window, cx))),
                        )
                    }),
            );
        Some(self.place_card(area, target.side, content, cx))
    }

    pub(super) fn explain_button(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
        let blocked = self.translation().is_none().then(|| SharedString::from("Dịch tài liệu để hỏi về nó."));
        Button::new(id)
            .ghost()
            .small()
            .icon(Icon::new(IconName::Sparkles))
            .label("Giải thích")
            .disabled(blocked.is_some())
            .tooltip(blocked.unwrap_or_else(|| "Giải thích (E)".into()))
            .on_click(cx.listener(|this, _, window, cx| this.explain(window, cx)))
    }

    pub(super) fn ask_button(&self, id: &'static str, cx: &mut Context<Self>) -> Button {
        let blocked = self.cannot_ask(cx);
        Button::new(id)
            .ghost()
            .small()
            .label("Hỏi AI")
            .disabled(blocked.is_some())
            .tooltip(blocked.unwrap_or_else(|| "Hỏi AI về phần này".into()))
            .on_click(cx.listener(|this, _, window, cx| this.ask_about(window, cx)))
    }
}

/// What stands under the text of an answer: that it is awaited, was stopped, or failed.
pub(super) fn answer_state(answer: &Answer, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    match answer.stage() {
        Stage::Waiting => {
            Some(h_flex().id("answer-waiting").test_support().role(Role::Status).aria_label("Đang chờ trả lời").child(Spinner::new().small()).into_any_element())
        }
        Stage::Stopped => Some(div().text_xs().text_color(theme.muted_foreground).child("Đã dừng.").into_any_element()),
        Stage::Failed(why) => {
            Some(div().id("answer-failed").test_support().role(Role::Alert).text_sm().text_color(theme.danger).child(why.clone()).into_any_element())
        }
        _ => None,
    }
}

pub(super) fn stop_button(id: impl Into<gpui_kit::ElementId>, stage: &Stage, answer: Entity<Answer>) -> Button {
    let stopping = *stage == Stage::Stopping;
    Button::new(id)
        .outline()
        .xsmall()
        .icon(Icon::new(IconName::Square))
        .label(if stopping { "Đang dừng…" } else { "Dừng" })
        .disabled(stopping)
        .on_click(move |_, _, cx| answer.update(cx, Answer::stop))
}
