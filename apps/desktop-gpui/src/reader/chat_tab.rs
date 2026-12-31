//! The panel to ask about the document in: about a passage, or about the whole book, whose answers name the pages they come from.

use desktop_core::contracts::chat::{ChatCitation, ChatEntry, ChatRole, ChatScope};
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _, Toggle, ToggleGroup, ToggleVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClipboardItem, Context, Entity, Role, SharedString, Subscription, Window, div};

use super::explain::{answer_state, stop_button};
use super::geometry::{PageBox, overlap};
use super::sidebar::Tab;
use super::{Reader, ReaderEvent, Side};
use crate::assistant::answer::{Answer, Searching};
use crate::assistant::chat::{Chat, LONGEST_QUESTION, Passage, with_pages};
use crate::notes::Status;
use crate::safe_markdown::{Cite, Cites, cited_markdown};
use crate::theme::ReaderColors;
use crate::translate::Want;

const SUGGESTIONS: [&str; 3] = ["Tóm tắt ý chính của tài liệu này", "Giải thích các thuật ngữ quan trọng", "Tài liệu đưa ra kết luận gì?"];

const SCOPES: [(ChatScope, &str); 2] = [(ChatScope::Passage, "Đoạn này"), (ChatScope::Book, "Cả sách")];

pub(super) struct ChatTab {
    chat: Option<(Entity<Chat>, Subscription)>,
    input: Entity<TextareaState>,
    scope: ChatScope,
    /// What the next question is about.
    passage: Option<Passage>,
    /// Asked whether everything should go.
    clearing: bool,
    list: Entity<MessageScrollerState>,
    /// The answer that was copied last.
    copied: Option<String>,
}

impl ChatTab {
    pub fn new(subscriptions: &mut Vec<Subscription>, window: &mut Window, cx: &mut Context<Reader>) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).submit_on_enter(true).placeholder("Hỏi về bài này…"));
        subscriptions.push(cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        }));
        let list = cx.new(|cx| MessageScrollerState::new(0, cx));
        Self { chat: None, input, scope: ChatScope::Passage, passage: None, clearing: false, list, copied: None }
    }
}

fn is_translated(reader: &Reader, citation: &ChatCitation) -> bool {
    citation.translated || reader.map.on_page(page_of(citation)).next().is_some()
}

/// From 0.
fn page_of(citation: &ChatCitation) -> usize {
    (citation.page as usize).saturating_sub(1)
}

impl Reader {
    pub fn chat(&self) -> Option<&Entity<Chat>> {
        self.chat_tab.chat.as_ref().map(|(chat, _)| chat)
    }

    /// The conversation stays when the document is translated again.
    pub(super) fn open_chat_of(&mut self, out_dir: &str, cx: &mut Context<Self>) {
        if self.chat().is_some_and(|chat| chat.read(cx).out_dir() == out_dir) {
            return;
        }
        let chat = cx.new(|cx| Chat::open(out_dir, cx));
        let changed = cx.observe(&chat, |this, chat, cx| {
            let count = chat.read(cx).items().len();
            this.chat_tab.list.update(cx, |list, cx| {
                let shown = list.item_count();
                if count < shown {
                    list.reset(count, cx);
                } else if count > shown {
                    list.append(count - shown, cx);
                } else if count > 0 {
                    list.remeasure_items(count - 1..count, cx);
                }
            });
            cx.notify();
        });
        self.chat_tab.chat = Some((chat, changed));
    }

    /// Opens the panel with the caret in the question. A passage is what the question will be about.
    pub fn open_chat(&mut self, passage: Option<Passage>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_focus_mode(false, cx);
        self.open_tab(Tab::Chat, cx);
        if passage.is_some() {
            self.chat_tab.passage = passage;
            self.chat_tab.scope = ChatScope::Passage;
        }
        self.say_what_to_ask(window, cx);
        self.chat_tab.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn say_what_to_ask(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = match (self.chat_tab.scope, &self.chat_tab.passage) {
            (ChatScope::Book, _) => "Hỏi về cả cuốn sách…",
            (_, Some(_)) => "Hỏi về phần đã chọn…",
            _ => "Hỏi về bài này…",
        };
        self.chat_tab.input.update(cx, |input, cx| input.set_placeholder(text, window, cx));
        cx.notify();
    }

    fn is_too_long(&self, cx: &App) -> bool {
        self.chat_tab.input.read(cx).value().chars().count() > LONGEST_QUESTION
    }

    fn can_ask(&self, cx: &App) -> bool {
        self.chat().map(|chat| chat.read(cx)).is_some_and(|chat| *chat.status() == Status::Ready && chat.answering(cx).is_none())
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.chat_tab.input.read(cx).value().trim().to_owned();
        if !question.is_empty() && self.can_ask(cx) && !self.is_too_long(cx) {
            self.chat_tab.input.update(cx, |input, cx| input.set_value("", window, cx));
            self.ask(&question, cx);
        }
    }

    pub fn ask(&mut self, question: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.chat().cloned() else { return };
        let (passage, scope) = (self.chat_tab.passage.clone(), self.chat_tab.scope);
        chat.update(cx, |chat, cx| chat.ask(question, passage, scope, cx));
        self.chat_tab.list.update(cx, |list, cx| list.scroll_to_end(cx));
    }

    pub fn ask_the_book(&mut self, book: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_tab.scope = if book { ChatScope::Book } else { ChatScope::Passage };
        self.say_what_to_ask(window, cx);
        self.chat_tab.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// Goes to what an answer cites: its paragraph, or the one that was translated there since, else the page.
    pub fn go_to_citation(&mut self, citation: &ChatCitation, cx: &mut Context<Self>) {
        let page = page_of(citation);
        let own = citation.paragraph_id.as_deref().filter(|id| self.map.get(id).is_some()).map(str::to_owned);
        let there = || {
            let cited: PageBox = citation.box_?.map(|v| v as f32);
            let shared = |p: &super::Paragraph| p.boxes(Side::Source).iter().map(|b| overlap(*b, cited)).sum::<f32>();
            let most = self.map.on_page(page).map(|p| (shared(p), p)).max_by(|a, b| a.0.total_cmp(&b.0))?;
            (most.0 > 0.0).then(|| most.1.id.clone())
        };
        match own.or_else(there) {
            Some(id) => self.go_to_paragraph(&id, cx),
            None => self.go_to_page(page, cx),
        }
        self.panel.went(cx);
    }

    pub(super) fn chat_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let note = |text: &str| div().px_3().text_sm().text_color(theme.muted_foreground).child(text.to_owned());
        let Some(chat) = self.chat() else {
            return note("Dịch tài liệu để hỏi về nó. Câu trả lời dựa trên đoạn gốc, bản dịch và bảng thuật ngữ của tài liệu.").into_any_element();
        };
        let chat = chat.read(cx);
        let (status, empty) = (chat.status().clone(), chat.items().is_empty());
        let conversation = match &status {
            Status::Broken(why) => div().id("chat-broken").test_support().flex_1().px_3().text_sm().child(why.clone()).into_any_element(),
            _ if empty => v_flex()
                .flex_1()
                .min_h_0()
                .gap_3()
                .child(note(
                    "Hỏi về nội dung bài. “Đoạn này”: câu trả lời dựa trên đoạn gốc, bản dịch và bảng thuật ngữ; bôi chọn chữ trên trang rồi bấm Hỏi AI \
                     để hỏi về đoạn đó. “Cả sách”: trợ lý tìm trong cả cuốn sách, kể cả chương chưa dịch, và ghi trang cho từng ý.",
                ))
                .when(status == Status::Ready, |tab| {
                    tab.child(v_flex().px_3().gap_1().items_start().children(SUGGESTIONS.map(|question| {
                        Button::new(question).outline().small().label(question).on_click(cx.listener(move |this, _, _, cx| this.ask(question, cx)))
                    })))
                })
                .into_any_element(),
            _ => {
                let reader = cx.weak_entity();
                let row = move |index: usize, _: &mut Window, cx: &mut App| {
                    let row = reader.update(cx, |this, cx| this.chat_row(index, cx)).ok().flatten();
                    row.unwrap_or_else(|| div().into_any_element())
                };
                div()
                    .flex_1()
                    .min_h_0()
                    .child(MessageScroller::new("chat", self.chat_tab.list.clone(), row).with_jump_button_label("Cuộn xuống cuối").size_full())
                    .into_any_element()
            }
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .gap_2()
            .when(!empty && status == Status::Ready, |tab| tab.child(self.clear_row(cx)))
            .child(conversation)
            .child(self.question_form(cx))
            .into_any_element()
    }

    fn clear_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let row = h_flex().px_3().gap_1().justify_end();
        if !self.chat_tab.clearing {
            return row.child(Button::new("chat-clear").ghost().xsmall().label("Xóa lịch sử").on_click(cx.listener(|this, _, _, cx| {
                this.chat_tab.clearing = true;
                cx.notify();
            })));
        }
        let answer = |id: &'static str, clear: bool, cx: &mut Context<Self>| {
            Button::new(id).xsmall().on_click(cx.listener(move |this, _, _, cx| {
                this.chat_tab.clearing = false;
                if let Some(chat) = this.chat().cloned().filter(|_| clear) {
                    chat.update(cx, Chat::clear);
                }
                cx.notify();
            }))
        };
        row.child(div().flex_1().text_xs().child("Xóa toàn bộ lịch sử?"))
            .child(answer("chat-clear-yes", true, cx).danger().label("Xóa"))
            .child(answer("chat-clear-no", false, cx).outline().label("Không"))
    }

    fn question_form(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tab = &self.chat_tab;
        let too_long = self.is_too_long(cx);
        let can_send = self.can_ask(cx) && !too_long && !tab.input.read(cx).value().trim().is_empty();
        let locked = self.chat().is_none_or(|chat| *chat.read(cx).status() != Status::Ready);
        let colors = ReaderColors::of(cx);
        let theme = cx.theme();
        v_flex()
            .flex_none()
            .gap_2()
            .px_3()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .children(tab.passage.as_ref().map(|passage| {
                h_flex()
                    .id("chat-passage")
                    .test_support()
                    .gap_1()
                    .pl_2()
                    .rounded(theme.radius)
                    .bg(colors.highlight(crate::notes::HighlightColor::Yellow))
                    .text_xs()
                    .child(div().flex_1().min_w_0().line_clamp(2).text_ellipsis().child(passage.quote.clone()))
                    .child(Button::new("chat-passage-drop").ghost().xsmall().icon(IconName::Close).tooltip("Bỏ trích dẫn").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.chat_tab.passage = None;
                            this.say_what_to_ask(window, cx);
                        },
                    )))
            }))
            .child(
                ToggleGroup::new("chat-scope")
                    .segmented()
                    .outline()
                    .single()
                    .small()
                    .accessibility_label("Phạm vi câu hỏi")
                    .children(SCOPES.map(|(scope, label)| Toggle::new(label).label(label).checked(scope == tab.scope)))
                    .on_click(cx.listener(|this, checked: &Vec<bool>, window, cx| this.ask_the_book(checked.get(1) == Some(&true), window, cx))),
            )
            .child(Textarea::new(&tab.input).aria_label("Câu hỏi").disabled(locked))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(if too_long { theme.danger } else { theme.muted_foreground })
                            .child(if too_long { format!("Câu hỏi dài tối đa {LONGEST_QUESTION} ký tự.") } else { "Enter gửi · Shift+Enter xuống dòng".into() }),
                    )
                    .child(Button::new("chat-send").primary().small().label("Gửi").disabled(!can_send).on_click(cx.listener(
                        |this, _, window, cx| this.send(window, cx),
                    ))),
            )
    }

    fn chat_row(&self, index: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chat = self.chat()?.clone();
        let chat = chat.read(cx);
        let item = chat.items().get(index)?;
        let entry = item.entry.clone();
        let row = match entry.role {
            ChatRole::User => self.question(index, &entry, chat.quote_of(index).map(str::to_owned), cx).into_any_element(),
            ChatRole::Assistant => {
                let answer = item.answer.as_ref().map(|(answer, _)| answer.clone());
                let citations = Chat::citations(item, cx).to_vec();
                self.reply(index, &entry, answer, citations, cx).into_any_element()
            }
        };
        Some(div().w_full().px_3().pb_3().child(row).into_any_element())
    }

    fn question(&self, index: usize, entry: &ChatEntry, quote: Option<String>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let paragraph = entry.paragraph_id.clone().filter(|id| self.map.get(id).is_some());
        let quote = quote.map(|quote| {
            div()
                .id(("chat-quote", index))
                .test_support()
                .px_2()
                .py_1()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(div().line_clamp(2).text_ellipsis().child(quote))
                .when_some(paragraph, |card, id| {
                    card.role(Role::Button).aria_label("Nhảy tới đoạn này").cursor_pointer().hover(|card| card.bg(theme.accent)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.go_to_paragraph(&id, cx);
                            this.panel.went(cx);
                        },
                    ))
                })
        });
        h_flex().w_full().justify_end().child(
            v_flex()
                .max_w(gpui_kit::relative(0.9))
                .gap_1()
                .px_3()
                .py_2()
                .rounded(theme.radius_lg)
                .bg(theme.muted)
                .text_sm()
                .children(quote)
                .child(entry.content.clone()),
        )
    }

    /// An answer: how the search goes, the text as it comes, and what to do with it once it is there.
    fn reply(
        &self,
        index: usize,
        entry: &ChatEntry,
        answer: Option<Entity<Answer>>,
        citations: Vec<ChatCitation>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let live = answer.as_ref().map(|answer| answer.read(cx));
        let text = live.map_or_else(|| SharedString::from(entry.content.clone()), |answer| answer.text().clone());
        let open = live.is_some_and(Answer::is_open);
        let has_text = !text.trim().is_empty();
        let cites = Cites { answer: entry.id.clone().into(), cites: citations.iter().map(|citation| self.cite(citation)).collect() };
        let reader = cx.weak_entity();
        let shown = has_text.then(|| {
            let targets = citations.clone();
            cited_markdown(SharedString::from(format!("answer-{}", entry.id)), text.clone(), cites, move |n, _, cx| {
                if let Some(citation) = targets.iter().find(|citation| citation.n == n) {
                    let _ = reader.update(cx, |this, cx| this.go_to_citation(citation, cx));
                }
            })
        });
        let mut untranslated: Vec<u32> = citations.iter().filter(|citation| !is_translated(self, citation)).map(|citation| citation.page).collect();
        untranslated.sort_unstable();
        untranslated.dedup();
        let (id, copied) = (entry.id.clone(), self.chat_tab.copied.as_deref() == Some(entry.id.as_str()));
        let state = live.and_then(|answer| answer_state(answer, cx));
        let search = live.and_then(|answer| search_card(answer, cx));
        let indexing = live.and_then(Answer::indexing).map(|indexing| {
            let bar = Progress::new(("chat-index", index)).accessibility_label("Tiến độ lập chỉ mục");
            v_flex()
                .gap_1()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(indexing.label.clone())
                .child(indexing.percent.map_or_else(|| Progress::new(("chat-index", index)).loading(true), |percent| bar.value(percent)))
        });
        let stop = answer.as_ref().zip(live).filter(|_| open).map(|(answer, live)| stop_button(("chat-stop", index), live.stage(), answer.clone()));
        let done = !open && has_text;
        v_flex()
            .id(("chat-answer", index))
            .test_support()
            .w_full()
            .items_start()
            .gap_2()
            .text_sm()
            .children(search)
            .children(indexing)
            .children(shown.map(|shown| div().w_full().child(shown)))
            .children(state)
            .children(stop)
            .when(done, |reply| {
                reply
                    .children(untranslated.into_iter().map(|page| {
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("tr. {page} · chưa dịch"))
                            .child(Button::new(("chat-translate", page as usize)).outline().xsmall().label("Dịch chương này").on_click(cx.listener(
                                move |_, _, _, cx| cx.emit(ReaderEvent::Translate(Want::ChapterOf((page as usize).saturating_sub(1)))),
                            )))
                    }))
                    .child(
                        Button::new(("chat-copy", index))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if copied { IconName::Check } else { IconName::Copy }))
                            .label(if copied { "Đã chép" } else { "Sao chép" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(with_pages(&text, &citations)));
                                this.chat_tab.copied = Some(id.clone());
                                cx.notify();
                            })),
                    )
            })
    }

    fn cite(&self, citation: &ChatCitation) -> Cite {
        let page = citation.page;
        if is_translated(self, citation) {
            return Cite { n: citation.n, label: format!("[tr.{page}]").into(), tooltip: format!("Nhảy tới đoạn ở trang {page}").into() };
        }
        let tooltip = format!("Trang {page} chưa dịch: nhảy tới trang ở bản gốc").into();
        Cite { n: citation.n, label: format!("[tr.{page} chưa dịch]").into(), tooltip }
    }
}

fn search_card(answer: &Answer, cx: &App) -> Option<AnyElement> {
    let theme = cx.theme();
    let card = h_flex()
        .id("chat-search")
        .test_support()
        .gap_2()
        .px_2()
        .py_1()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .text_color(theme.muted_foreground);
    match answer.searching() {
        Searching::No => None,
        // The index is made first, with a line of its own.
        Searching::Running if !answer.is_open() || answer.indexing().is_some() => None,
        Searching::Running => Some(card.child(Spinner::new().xsmall()).child("Đang tìm trong sách…").into_any_element()),
        Searching::Done(search) => {
            let skipped = search.skipped_pages;
            Some(
                card.child(Icon::new(IconName::BookOpen).small())
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(search.text())
                            .when(skipped > 0, |card| card.child(div().text_xs().child(format!("{skipped} trang chưa tìm được (scan chưa dịch)")))),
                    )
                    .into_any_element(),
            )
        }
    }
}
