//! Edits of the translation in the reader: marking and previewing them on the pages, rebuilding, and the button that says what is left to do.

use std::path::Path;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Context, FontWeight, SharedString, Subscription, Task, Window, div, px};

use desktop_core::sidecar_files::RunRecord;
use gpui_kit::Entity;

use super::pane::{EditMark, NewText};
use super::paragraph_map::Paragraph;
use super::{Reader, Side, preview};
use crate::edits::pending::{Change, Summary};
use crate::edits::{Edits, Undo, dialog, rebuild};
use crate::notes::text::clean;
use crate::queue::jobs::{Job, Kind, Options, Order, Phase};
use crate::queue::{Queue, progress, screen};
use crate::shell::log;
use crate::state::AppState;
use crate::toasts::Message;
use crate::translate::estimate::{Basis, Estimate};
use crate::translate::source_lang::Lang;

#[derive(Default)]
pub(super) struct Editing {
    edits: Option<(Entity<Edits>, Subscription)>,
    /// What the panes were given last came from these edits as they are.
    is_shown: bool,
    /// The job whose stop button was pressed once.
    stopping: Option<String>,
}

impl Editing {
    /// The edits, the map or a page changed.
    pub fn show_again(&mut self) {
        self.is_shown = false;
    }
}

/// What the button in the title bar is about; the most pressing one first.
#[derive(Clone, Debug, PartialEq)]
pub enum Standing {
    Working(Box<Job>),
    Waiting(Box<Job>),
    /// How many edits the core refused, and the first paragraph.
    Refused(usize, String),
    Rebuild(usize),
    /// Paragraphs cannot be tied to their translation.
    Unlinked(SharedString),
}

impl Reader {
    pub fn edits(&self) -> Option<&Entity<Edits>> {
        self.editing.edits.as_ref().map(|(edits, _)| edits)
    }

    pub(super) fn open_edits(&mut self, out_dir: &str, cx: &mut Context<Self>) {
        if self.edits().is_some_and(|edits| edits.read(cx).out_dir() == out_dir) {
            return;
        }
        let edits = cx.new(|cx| Edits::open(out_dir, cx));
        let changed = cx.observe(&edits, |this, _, cx| {
            this.editing.show_again();
            this.glossary_tab.show_again();
            cx.notify();
        });
        self.glossary_tab.show_again();
        self.editing.edits = Some((edits, changed));
    }

    /// The jobs of this document: the one that works, and the first that waits.
    fn own_jobs(&self, cx: &App) -> (Option<Job>, Option<Job>) {
        let queue = Queue::global(cx).read(cx);
        let (mut working, mut waiting) = (None, None);
        for job in queue.jobs().pending(self.path()) {
            let place = if job.phase == Phase::Waiting { &mut waiting } else { &mut working };
            place.get_or_insert_with(|| job.clone());
        }
        (working, waiting)
    }

    /// The core works on this document.
    pub(super) fn is_worked_on(&self, cx: &App) -> bool {
        Queue::global(cx).read(cx).jobs().active().is_some_and(|job| job.order.pdf == self.path())
    }

    /// Why nothing can be edited now. The core reads the edits when it starts: a later one would not be in the PDF it makes.
    pub fn edits_locked(&self, cx: &App) -> Option<SharedString> {
        if self.translation().is_none() || self.map.is_empty() {
            return Some("Bản dịch này không có bản đồ đoạn nên không sửa từng đoạn được.".into());
        }
        if self.is_worked_on(cx) {
            return Some("Tài liệu này đang được dịch; chờ xong rồi sửa.".into());
        }
        self.edits()?.read(cx).cannot_edit()
    }

    pub fn standing(&self, cx: &App) -> Option<Standing> {
        let translation = self.translation()?;
        let (working, waiting) = self.own_jobs(cx);
        if let Some(job) = working {
            return Some(Standing::Working(Box::new(job)));
        }
        if let Some(job) = waiting {
            return Some(Standing::Waiting(Box::new(job)));
        }
        let edits = self.edits()?.read(cx);
        let refused = edits.refused();
        if let Some((first, _)) = refused.first() {
            return Some(Standing::Refused(refused.len(), first.id.clone()));
        }
        if edits.waiting() > 0 && !self.document.is_waiting() {
            return Some(Standing::Rebuild(edits.waiting()));
        }
        let unlinked = self.map.is_empty() && !self.document.is_waiting();
        unlinked.then(|| Standing::Unlinked(translation.unlinked.clone().unwrap_or_else(|| "Bản dịch này không có bản đồ đoạn (paragraphs.json).".into())))
    }

    pub fn edit_paragraph(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(paragraph) = self.map.get(id).filter(|_| self.edits_locked(cx).is_none()).cloned() else { return };
        self.close_floating(window, cx);
        self.drop_selection(cx);
        // The dialog reads this reader, which is being changed here.
        let reader = cx.entity();
        window.defer(cx, move |window, cx| dialog::open(reader, paragraph, window, cx));
    }

    /// What stands in a paragraph of the translation, with an edit that is not in the PDF yet.
    pub(super) fn current_text(&self, paragraph: &Paragraph, cx: &App) -> String {
        let edit = self.edits().and_then(|edits| edits.read(cx).previews().get(&paragraph.id));
        edit.map_or_else(|| clean(&paragraph.translation), |edit| preview::plain(edit, &paragraph.raw_translation, &paragraph.translation))
    }

    /// Gives the translation what to draw for the edits.
    pub(super) fn show_edits(&mut self, cx: &mut Context<Self>) {
        if self.editing.is_shown {
            return;
        }
        self.editing.is_shown = true;
        let Some(edits) = self.edits().map(|edits| edits.read(cx)) else { return };
        let (marked, previews) = (edits.marked(), edits.previews());
        let ids = marked.keys().chain(previews.keys().filter(|id| !marked.contains_key(*id)));
        let marks = ids.filter_map(|id| {
            let paragraph = self.map.get(id)?;
            let text = previews.get(id).map(|edit| NewText {
                text: preview::plain(edit, &paragraph.raw_translation, &paragraph.translation).into(),
                now: clean(&paragraph.translation).into(),
                bold: paragraph.heading,
            });
            let boxes = self.shown_boxes(paragraph, Side::Translation, cx);
            Some(EditMark { id: id.clone(), page: paragraph.page, boxes, marked: marked.get(id).copied(), text })
        });
        let marks = marks.collect();
        self.pane(Side::Translation).clone().update(cx, |pane, cx| pane.set_edits(marks, cx));
    }

    // ---------- Rebuilding ----------

    pub fn rebuild_summary(&self, chosen: &[&Change], cx: &App) -> Summary {
        let Some(edits) = self.edits() else { return Summary::default() };
        let state = AppState::global(cx).read(cx);
        let queue = Queue::global(cx).read(cx);
        let history: Vec<&RunRecord> = queue.runs().iter().map(|run| &run.run).collect();
        let model = state.model_in_use();
        let lang = if self.translation().is_some_and(|t| t.from_japanese) { Lang::Ja } else { Lang::En };
        edits.read(cx).summary(chosen, &Basis { history: &history, model: model.as_deref(), review: !state.settings().no_review, lang })
    }

    pub fn open_rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_floating(window, cx);
        let reader = cx.entity();
        window.defer(cx, move |window, cx| rebuild::open(reader, window, cx));
    }

    /// Makes the PDF again with every edit.
    pub fn rebuild_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let changes = self.edits().map(|edits| edits.read(cx).changes()).unwrap_or_default();
        let estimate = self.rebuild_summary(&changes.iter().collect::<Vec<_>>(), cx).estimate;
        self.rebuild(estimate, window, cx);
    }

    pub fn rebuild(&mut self, estimate: Option<Estimate>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(translation) = self.translation() else { return };
        let state = AppState::global(cx).read(cx);
        if let Some(why) = state.blocker() {
            Message::error(why).title("Chưa dựng lại được").scope(self.document.pdf.clone()).show(window, cx);
            return;
        }
        let options = Options { model: state.model_in_use(), review: !state.settings().no_review, ..Options::default() };
        let order = Order {
            pdf: self.document.pdf.clone(),
            out_dir: translation.out_dir.clone(),
            pages: None,
            page_count: None,
            options,
            earlier_models: Vec::new(),
            estimate,
        };
        if let Some(said) = Queue::global(cx).update(cx, |queue, cx| queue.rebuild(order, cx)) {
            Message::new(said).show(window, cx);
        }
    }

    /// Undo for edits, until the core has read them.
    fn offer_undo(&self, message: Message, undo: Undo, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let bring_back = move |_: &mut Window, cx: &mut App| {
            let done = this.update(cx, |this, cx| {
                let edits = this.edits().filter(|_| this.edits_locked(cx).is_none()).cloned();
                edits.is_some_and(|edits| edits.update(cx, |edits, cx| edits.bring_back(&undo, cx)))
            });
            Task::ready(done.unwrap_or(false))
        };
        message.scope(self.document.pdf.clone()).undo(Rc::new(bring_back)).show(window, cx);
    }

    /// Takes edits back. `rebuilds`: the others are applied right after.
    pub fn cancel_edits(&mut self, changes: &[Change], rebuilds: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edits) = self.edits().cloned().filter(|_| !changes.is_empty()) else { return };
        let undo = edits.update(cx, |edits, cx| edits.cancel(changes, cx));
        if undo.is_empty() {
            return;
        }
        let message = if rebuilds {
            Message::new("Hoàn tác được tới khi lõi bắt đầu dựng lại.").title(format!("Đã hủy {} chỗ sửa", changes.len()))
        } else {
            Message::new("Trang giữ nguyên như trong file PDF.").title("Đã hủy mọi chỗ sửa")
        };
        self.offer_undo(message, undo, window, cx);
    }

    /// Drops the edit of a paragraph.
    pub fn drop_edit(&mut self, paragraph: &Paragraph, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edits) = self.edits().cloned() else { return };
        let undo = edits.update(cx, |edits, cx| edits.restore(paragraph, cx));
        if !undo.is_empty() {
            self.offer_undo(Message::new("Đoạn này dùng bản máy dịch.").title("Đã bỏ chỗ sửa"), undo, window, cx);
        }
    }

    /// Goes to a paragraph and opens its card.
    pub fn show_paragraph(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to_paragraph(id, cx);
        self.open_paragraph(id, window, cx);
    }

    // ---------- The button in the title bar ----------

    pub(super) fn standing_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let narrow = self.narrow;
        let label = move |long: String, short: String| if narrow { short } else { long };
        Some(match self.standing(cx)? {
            Standing::Working(job) => self.working_button(&job, cx),
            Standing::Waiting(job) => {
                let text = match job.kind {
                    Kind::Rebuild => "Dựng lại đã xếp hàng",
                    Kind::Append => "Dịch thêm đã xếp hàng",
                    Kind::Translate => "Đã xếp hàng dịch",
                };
                let button = Button::new("standing-button").secondary().small().icon(Icon::new(IconName::Hourglass)).accessibility_label(text);
                let button = if narrow { button } else { button.label(text) };
                let id = job.id.clone();
                popover(button, move |_, cx| {
                    let id = id.clone();
                    v_flex()
                        .gap_3()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(text))
                        .child(div().text_color(cx.theme().muted_foreground).child("Việc này chạy khi file đang dịch xong."))
                        .child(h_flex().justify_end().child(Button::new("unqueue").outline().small().label("Bỏ khỏi hàng đợi").on_click(move |_, _, cx| {
                            Queue::global(cx).update(cx, |queue, cx| queue.remove(&id, cx));
                        })))
                        .into_any_element()
                })
            }
            Standing::Refused(count, first) => Button::new("standing-button")
                .ghost()
                .small()
                .icon(Icon::new(IconName::CircleAlert))
                .text_color(cx.theme().danger)
                .label(label(format!("{count} chỗ sửa bị từ chối"), count.to_string()))
                .accessibility_label(format!("{count} chỗ sửa bị từ chối. Bấm để tới đoạn đầu tiên"))
                .tooltip("Lõi dịch không nhận chỗ sửa này. Bấm để tới đoạn đó.")
                .on_click(cx.listener(move |this, _, window, cx| this.show_paragraph(&first, window, cx)))
                .into_any_element(),
            Standing::Rebuild(count) => Button::new("standing-button")
                .secondary()
                .small()
                .icon(Icon::new(IconName::RefreshCw))
                .label(label(format!("Dựng lại · {count}"), count.to_string()))
                .accessibility_label(format!("Dựng lại, {count} chỗ sửa chưa áp vào PDF"))
                .tooltip("Xem lại các chỗ sửa rồi dựng lại PDF dịch; chỉ đoạn chứa thuật ngữ đã sửa mới gọi AI")
                .on_click(cx.listener(|this, _, window, cx| this.open_rebuild(window, cx)))
                .into_any_element(),
            Standing::Unlinked(why) => {
                let text = "Làm sáng chéo đang tắt";
                let button = Button::new("standing-button").ghost().small().icon(Icon::new(IconName::Unlink)).accessibility_label(text);
                let button = if narrow { button } else { button.label(text) };
                popover(button, move |_, cx| {
                    let more = "Bản dịch vẫn đọc được, đánh dấu và Hỏi AI vẫn dùng được; dịch lại để bật làm sáng chéo và sửa từng đoạn.";
                    v_flex()
                        .gap_2()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(text))
                        .child(div().child(why.clone()))
                        .child(div().text_color(cx.theme().muted_foreground).child(more))
                        .into_any_element()
                })
            }
        })
    }

    /// Stopping takes two presses: the second one within the open popover.
    fn stop(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.editing.stopping.as_deref() == Some(id) {
            self.editing.stopping = None;
            Queue::global(cx).update(cx, |queue, cx| queue.stop(id, cx));
        } else {
            self.editing.stopping = Some(id.into());
        }
        cx.notify();
    }

    fn working_button(&self, job: &Job, cx: &mut Context<Self>) -> AnyElement {
        let verb = match job.kind {
            Kind::Translate => "Đang dịch",
            Kind::Append => "Đang dịch thêm",
            Kind::Rebuild => "Đang dựng lại",
        };
        let percent = progress::percent(job, Instant::now()).map(f64::round);
        let number = percent.map_or_else(|| "…".into(), |percent| format!("{percent}%"));
        let bar = |id: &'static str| {
            let bar = Progress::new(id).accessibility_label(verb);
            percent.map_or(bar.loading(true), |percent| Progress::new(id).accessibility_label(verb).value(percent as f32))
        };
        let button = Button::new("standing-button").secondary().small().accessibility_label(format!("{verb} {number}. Bấm để xem chi tiết")).child(
            h_flex()
                .gap_2()
                .when(!self.narrow, |row| row.child(verb))
                .child(div().w(px(if self.narrow { 40.0 } else { 64.0 })).child(bar("standing-bar")))
                .child(number),
        );
        let (job, line) = (job.clone(), progress::line(job));
        let (reader, armed) = (cx.weak_entity(), self.editing.stopping.as_deref() == Some(job.id.as_str()));
        popover(button, move |_, cx| {
            let quiet = cx.theme().muted_foreground;
            let worked = job.worked(Instant::now()).map(|(all, _)| format!("Đã chạy {}", progress::duration_text(all)));
            let facts: Vec<String> = worked.into_iter().chain((job.cost_usd.is_some()).then(|| format!("Đã tốn {}", screen::cost(&job)))).collect();
            let cancelling = job.phase == Phase::Cancelling;
            let label = if cancelling { "Đang dừng…" } else if armed { "Bấm lần nữa để dừng" } else { "Dừng" };
            let (shown, id, reader) = (job.clone(), job.id.clone(), reader.clone());
            v_flex()
                .gap_3()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(verb))
                .child(line.clone())
                .child(div().text_color(quiet).child(facts.join(" · ")))
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(Button::new("standing-log").outline().small().label("Xem nhật ký").on_click(move |_, window, cx| log::open(&shown, window, cx)))
                        .child(Button::new("standing-stop").danger().small().label(label).disabled(cancelling).on_click(move |_, _, cx| {
                            let _ = reader.update(cx, |reader, cx| reader.stop(&id, cx));
                        })),
                )
                .into_any_element()
        })
    }
}

fn popover(button: Button, content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static) -> AnyElement {
    Popover::new("standing")
        .anchor(Anchor::TopRight)
        .trigger(button)
        .content(move |_, window, cx| div().id("standing-details").test_support().w(px(320.0)).p_1().text_sm().child(content(window, cx)))
        .into_any_element()
}

/// The name proposed for a copy: `paper.vi.mono.pdf` becomes `paper.vi.pdf`.
pub(super) fn copy_name(translated: &Path) -> String {
    let name = translated.file_name().unwrap_or_default().to_string_lossy();
    name.strip_suffix(".mono.pdf").map_or_else(|| name.to_string(), |name| format!("{name}.pdf"))
}
