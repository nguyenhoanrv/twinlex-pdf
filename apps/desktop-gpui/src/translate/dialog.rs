//! The dialog that translates the open document: the only way to start something that costs money. One way to choose pages, chapters and a
//! field; the dialog tells the pages translated for the first time from those translated again. Nothing chosen means every page that is not
//! translated yet, never one that is.

use std::collections::BTreeSet;

use desktop_core::sidecar_files::RunRecord;
use desktop_core::translate::expected_out_dir;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _, Toggle, ToggleGroup, ToggleVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::form::{field, v_form};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, FontWeight, Role, SharedString, Subscription, Window, div, px};

use super::contents::Contents;
use super::estimate::{Basis, Estimate};
use super::model_choice::ModelChoice;
use super::options::{Detected, RunOptions, switch_row};
use super::source_lang::Lang;
use super::{Want, page_input};
use crate::page_pictures::{PagePictures, Shot, page_frame};
use crate::page_set::PageSet;
use crate::queue::Queue;
use crate::queue::jobs::{Again, Options, Order};
use crate::reader::opening::Translation;
use crate::reader::outline::{Chapter, chapter_of};
use crate::state::AppState;
use crate::toasts::Message;

const COVER_WIDTH: f32 = 44.0;

/// The document to translate.
pub struct Target {
    pub pdf: String,
    pub name: String,
    pub translation: Option<Translation>,
    pub want: Want,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    /// Every page that is not translated yet.
    Rest,
    /// The chapters and pages chosen here.
    Pick,
}

pub struct TranslateDialog {
    target: Target,
    contents: Entity<Contents>,
    choice: Entity<ModelChoice>,
    options: Entity<RunOptions>,
    pictures: Entity<PagePictures>,
    scope: Scope,
    /// Ids of chapters.
    chosen: BTreeSet<String>,
    unfolded: BTreeSet<String>,
    input: Entity<InputState>,
    /// The field was left with something wrong in it.
    show_error: bool,
    new_sentences: bool,
    more: bool,
    /// The chapters are there and the wanted page was looked for in them.
    settled: bool,
    _subscriptions: Vec<Subscription>,
}

/// The pages of the choice, by what happens to them.
#[derive(Debug, Default)]
struct Plan {
    translated: PageSet,
    queued: PageSet,
    /// Neither translated nor in the queue.
    rest: PageSet,
    picking: bool,
    chosen_any: bool,
    fresh: PageSet,
    redo: PageSet,
    pages: PageSet,
    input_error: Option<String>,
}

impl Plan {
    fn done(&self) -> PageSet {
        self.translated.union(&self.queued)
    }
}

pub fn open(target: Target, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| TranslateDialog::new(target, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let choice = view.read(cx).choice.clone();
        if let Some(form) = choice.read(cx).form().cloned() {
            let footer = choice.update(cx, |choice, cx| choice.form_footer(cx));
            let about = div().text_color(cx.theme().muted_foreground).child("Đổi ở đây cũng là đổi trong Cài đặt.");
            return dialog.title("Chọn AI để dịch").w(px(600.0)).on_ok(|_, _, _| false).child(v_flex().gap_4().child(about).child(form)).when_some(footer, |d, f| d.footer(f));
        }
        let start = view.clone();
        dialog
            .title("Dịch sang tiếng Việt")
            .w(px(600.0))
            .on_ok(move |_, window, cx| start.update(cx, |this, cx| this.start(window, cx)))
            .child(view.clone())
            .footer(view.update(cx, |this, cx| this.footer(cx)))
    });
}

/// "5–8, 31"
fn pretty(set: &PageSet, pages: usize) -> String {
    set.to_spec(pages).unwrap_or_else(|| format!("1-{pages}")).replace('-', "–").replace(',', ", ")
}

fn pages_of(chapter: &Chapter) -> PageSet {
    [(chapter.start, chapter.end)].into_iter().collect()
}

/// Every chapter, also those inside others.
fn all_chapters(chapters: &[Chapter]) -> Vec<&Chapter> {
    chapters.iter().flat_map(|c| std::iter::once(c).chain(all_chapters(&c.children))).collect()
}

/// The numbers of an estimate, at the start of the footer.
pub(super) fn estimate_words(estimate: Option<&Estimate>, counting: bool, cx: &App) -> AnyElement {
    let words = v_flex().id("estimate").test_support().flex_1().min_w(px(180.0));
    let quiet = cx.theme().muted_foreground;
    let note = |text: String| div().text_xs().text_color(quiet).child(text);
    match estimate {
        Some(e) => words
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{}, {}", e.time(), e.price())))
            .children(e.note().map(|text| note(format!("Con số này là {text}."))))
            .into_any_element(),
        None if counting => words.child(note("Đang đếm chữ để ước tính…".into())).into_any_element(),
        None => words.into_any_element(),
    }
}

/// Why nothing can start, with the way to the settings.
pub(super) fn blocker(cx: &App) -> Option<AnyElement> {
    let why = AppState::global(cx).read(cx).blocker()?;
    let settings = Button::new("blocker-settings").outline().small().label("Mở Cài đặt").on_click(|_, window, cx| crate::shell::open_settings(window, cx));
    Some(v_flex().id("blocker").test_support().items_start().gap_2().child(Alert::error("why", why)).child(settings).into_any_element())
}

impl TranslateDialog {
    fn new(target: Target, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let whole_only = target.translation.as_ref().is_some_and(|t| t.whole_only);
        let locked = target.translation.as_ref().filter(|t| !t.whole_only).map(|t| if t.from_japanese { Lang::Ja } else { Lang::En });
        let contents = Contents::read(&target.pdf, cx);
        let choice = cx.new(|cx| ModelChoice::new(window, cx));
        let options = cx.new(|cx| RunOptions::new(locked, target.translation.is_none() || whole_only, cx));
        let pictures = cx.new(|_| PagePictures::new(1));
        let page = match target.want {
            Want::Rest => None,
            Want::ChapterOf(page) | Want::Page(page) => Some(page + 1),
        };
        let input = cx.new(|cx| {
            let input = InputState::new(window, cx).placeholder("Ví dụ 1-3, 7");
            page.map(|page| page.to_string()).into_iter().fold(input, InputState::default_value)
        });
        let subscriptions = vec![
            cx.observe_in(&contents, window, |this, _, window, cx| this.settle(window, cx)),
            cx.observe(&choice, |_, _, cx| cx.notify()),
            cx.observe(&options, |_, _, cx| cx.notify()),
            cx.observe(&pictures, |_, _, cx| cx.notify()),
            cx.observe(&Queue::global(cx), |_, _, cx| cx.notify()),
            cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
            cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                match event {
                    InputEvent::Blur => this.show_error = true,
                    InputEvent::Change => {}
                    _ => return,
                }
                cx.notify();
            }),
        ];
        Self {
            scope: if page.is_some() { Scope::Pick } else { Scope::Rest },
            settled: !matches!(target.want, Want::ChapterOf(_)),
            target,
            contents,
            choice,
            options,
            pictures,
            chosen: BTreeSet::new(),
            unfolded: BTreeSet::new(),
            input,
            show_error: false,
            new_sentences: false,
            more: false,
            _subscriptions: subscriptions,
        }
    }

    /// Puts the chapter of the wanted page in place of its number, once the chapters are there. Of a chapter that is translated in part only
    /// the rest: pages are never translated again unasked.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Want::ChapterOf(page) = self.target.want else { return };
        let contents = self.contents.read(cx);
        if self.settled || contents.pages() == 0 {
            return;
        }
        self.settled = true;
        let pages = contents.pages();
        let Some(chapter) = chapter_of(contents.chapters(), page).cloned() else { return };
        if self.input.read(cx).value() != (page + 1).to_string() {
            return;
        }
        let own = pages_of(&chapter);
        let left = own.minus(&self.plan(cx).done());
        let text = if !left.is_empty() && left != own {
            left.to_spec(pages).unwrap_or_default()
        } else {
            self.chosen.insert(chapter.id);
            String::new()
        };
        self.input.update(cx, |input, cx| input.set_value(text, window, cx));
    }

    fn whole_only(&self) -> bool {
        self.target.translation.as_ref().is_some_and(|t| t.whole_only)
    }

    /// There is a translation that pages can be added to.
    fn can_add(&self) -> bool {
        self.target.translation.is_some() && !self.whole_only()
    }

    fn plan(&self, cx: &App) -> Plan {
        let contents = self.contents.read(cx);
        let pages = contents.pages();
        if pages == 0 {
            return Plan::default();
        }
        let spec = self.target.translation.as_ref().map(|t| t.pages.as_deref().unwrap_or_default());
        let translated = spec.and_then(|spec| PageSet::parse(spec, pages)).unwrap_or_default();
        let queued = Queue::global(cx).read(cx).pages_of(&self.target.pdf, pages);
        if self.whole_only() {
            return Plan { pages: translated.clone(), translated, queued, ..Default::default() };
        }
        let done = translated.union(&queued);
        let rest = PageSet::whole(pages).minus(&done);
        let picking = self.scope == Scope::Pick || rest.is_empty();
        if !picking {
            return Plan { translated, queued, picking, chosen_any: true, fresh: rest.clone(), redo: PageSet::default(), pages: rest.clone(), rest, input_error: None };
        }
        let (typed, input_error) = match page_input::read(&self.input.read(cx).value(), pages) {
            Ok(typed) => (typed, None),
            Err(why) => (PageSet::default(), Some(why)),
        };
        let chosen = all_chapters(contents.chapters()).into_iter().filter(|c| self.chosen.contains(&c.id)).fold(typed, |set, c| set.union(&pages_of(c)));
        let fresh = chosen.minus(&done);
        let redo = if self.can_add() { chosen.intersect(&translated).minus(&queued) } else { PageSet::default() };
        Plan { pages: fresh.union(&redo), chosen_any: !chosen.is_empty(), translated, queued, rest, picking, fresh, redo, input_error }
    }

    fn model(&self, cx: &App) -> Option<String> {
        let state = AppState::global(cx).read(cx);
        let chosen = Some(state.settings().model.trim()).filter(|model| !model.is_empty()).map(str::to_owned);
        chosen.or_else(|| state.model_check().map(|check| check.model.clone()))
    }

    fn estimate(&self, plan: &Plan, cx: &App) -> Option<Estimate> {
        if plan.pages.is_empty() || plan.input_error.is_some() {
            return None;
        }
        let queue = Queue::global(cx).read(cx);
        let history: Vec<&RunRecord> = queue.runs().iter().map(|run| &run.run).collect();
        let (contents, options, model) = (self.contents.read(cx), self.options.read(cx), self.model(cx));
        let basis = Basis { history: &history, model: model.as_deref(), review: options.review, lang: options.lang_or(contents.lang()) };
        // Laid out again from memory.
        let free = if self.new_sentences { PageSet::default() } else { plan.redo.clone() };
        basis.estimate(&plan.pages, &free, |page| contents.chars(page))
    }

    fn is_ready(&self, plan: &Plan, cx: &App) -> bool {
        !plan.pages.is_empty() && plan.input_error.is_none() && AppState::global(cx).read(cx).blocker().is_none()
    }

    /// Puts the translation into the queue. Gives false when something is missing.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let plan = self.plan(cx);
        if plan.input_error.is_some() {
            self.show_error = true;
            self.input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return false;
        }
        if !self.is_ready(&plan, cx) {
            return false;
        }
        let count = self.contents.read(cx).pages();
        let estimate = self.estimate(&plan, cx);
        let options = self.options.read(cx).for_job(self.model(cx));
        let translation = self.target.translation.as_ref();
        let pdf = self.target.pdf.clone();
        let queue = Queue::global(cx);
        let pending = queue.read(cx).jobs().pending(&pdf).next().map(|job| job.order.out_dir.clone());
        let there = translation.map(|t| t.out_dir.clone()).or(pending);
        // A first translation, also one of some pages only, is not an addition.
        let first = there.is_none() || self.whole_only();
        let again = (!plan.redo.is_empty()).then_some(if self.new_sentences { Again::Fresh } else { Again::Reuse });
        let out_dir = there.or_else(|| expected_out_dir(&pdf, None).map(|dir| dir.to_string_lossy().into_owned())).unwrap_or_default();
        let whole = PageSet::whole(count);
        let pages = match first {
            true => plan.pages.to_spec(count),
            // The core wants to be told the pages it adds.
            false => Some(if plan.pages == whole { format!("1-{count}") } else { plan.pages.to_spec(count).unwrap_or_default() }),
        };
        let order = Order { pdf, out_dir, pages, page_count: Some(count), options: Options { again, ..options }, earlier_models: Vec::new(), estimate };
        let said = queue.update(cx, |queue, cx| if first { queue.translate(order, cx) } else { queue.add_pages(order, cx) });
        Message::new(said).show(window, cx);
        true
    }

    fn footer(&mut self, cx: &mut Context<Self>) -> DialogFooter {
        let plan = self.plan(cx);
        let estimate = self.estimate(&plan, cx);
        let known = self.contents.read(cx).pages() > 0;
        let n = plan.pages.len();
        let valid = plan.input_error.is_none();
        let label: SharedString = match n {
            0 if known && plan.picking => "Chưa chọn trang".into(),
            n if n > 0 && valid => format!("Dịch {n} trang").into(),
            _ => "Bắt đầu dịch".into(),
        };
        let counting = n > 0 && valid && estimate.is_none();
        let start = cx.listener(|this, _, window, cx| {
            if this.start(window, cx) {
                window.close_dialog(cx);
            }
        });
        DialogFooter::new()
            .items_center()
            .child(estimate_words(estimate.as_ref(), counting, cx))
            .child(Button::new("cancel-translate").outline().label("Hủy").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("start-translate").primary().label(label).disabled(valid && !self.is_ready(&plan, cx)).on_click(start))
    }

    // ---------- What shows ----------

    fn chapter_row(&self, chapter: &Chapter, depth: usize, plan: &Plan, rows: &mut Vec<AnyElement>, cx: &mut Context<Self>) {
        let pages = chapter.start..=chapter.end;
        let own = pages_of(chapter);
        let done = plan.done();
        let (tag, waits) = if plan.translated.has_all(pages.clone()) {
            (Some("Đã dịch"), false)
        } else if done.has_all(pages) {
            (Some("Trong hàng đợi"), true)
        } else if own.intersect(&done).is_empty() {
            (None, false)
        } else {
            (Some("Dịch một phần"), false)
        };
        let range = if chapter.start == chapter.end { format!("tr. {}", chapter.start + 1) } else { format!("tr. {}–{}", chapter.start + 1, chapter.end + 1) };
        let id = chapter.id.clone();
        let check = Checkbox::new(SharedString::from(format!("chapter-{id}")))
            .checked(waits || self.chosen.contains(&id))
            .disabled(waits)
            .accessibility_label(format!("{}, {range}", chapter.title))
            .on_change(cx.listener({
                let id = id.clone();
                move |this, on: &bool, _, cx| {
                    if *on { this.chosen.insert(id.clone()) } else { this.chosen.remove(&id) };
                    cx.notify();
                }
            }));
        let open = self.unfolded.contains(&id);
        let fold = (!chapter.children.is_empty()).then(|| {
            Button::new(SharedString::from(format!("fold-{id}")))
                .ghost()
                .xsmall()
                .icon(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }))
                .label(format!("{} mục con", chapter.children.len()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.unfolded.remove(&id) {
                        this.unfolded.insert(id.clone());
                    }
                    cx.notify();
                }))
        });
        let row = h_flex()
            .pl(px(depth as f32 * 20.0))
            .py_0p5()
            .gap_2()
            .child(check)
            .child(div().min_w_0().truncate().child(chapter.title.clone()))
            .child(div().flex_none().text_xs().text_color(cx.theme().muted_foreground).child(range))
            .children(fold)
            .child(div().flex_1())
            .children(tag.map(|tag| Tag::secondary().small().child(tag)));
        rows.push(row.into_any_element());
        if open {
            for child in &chapter.children {
                self.chapter_row(child, depth + 1, plan, rows, cx);
            }
        }
    }

    fn choose_pages(&self, plan: &Plan, pages: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let quiet = cx.theme().muted_foreground;
        let whole = plan.rest.len() == pages;
        let scopes = [
            (Scope::Rest, format!("{}, {} trang", if whole { "Cả tài liệu" } else { "Phần chưa dịch" }, plan.rest.len())),
            (Scope::Pick, "Chọn trang".to_owned()),
        ];
        let scope = (!plan.rest.is_empty()).then(|| {
            ToggleGroup::new("translate-scope")
                .segmented()
                .outline()
                .single()
                .accessibility_label("Chọn trang cần dịch")
                .children(scopes.map(|(scope, label)| Toggle::new(if scope == Scope::Rest { "scope-rest" } else { "scope-pick" }).label(label).checked(scope == self.scope)))
                .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                    this.scope = if checked.first() == Some(&true) { Scope::Rest } else { Scope::Pick };
                    cx.notify();
                }))
        });
        let mut rows = Vec::new();
        let chapters = self.contents.read(cx).chapters().to_vec();
        if plan.picking {
            for chapter in &chapters {
                self.chapter_row(chapter, 0, plan, &mut rows, cx);
            }
        }
        let chapters = (!rows.is_empty()).then(|| {
            v_flex()
                .id("chapters")
                .test_support()
                .role(Role::List)
                .aria_label("Chương của tài liệu")
                .max_h(px(220.0))
                .overflow_y_scroll()
                .p_2()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .children(rows)
        });
        let with_chapters = chapters.is_some();
        let page_field = plan.picking.then(|| {
            let help = [with_chapters.then_some("Cộng thêm vào các chương đã chọn."), self.can_add().then_some("Gõ được cả trang đã dịch.")];
            let error = plan.input_error.clone().filter(|_| self.show_error);
            v_form().child(
                field()
                    .label(if with_chapters { "Hoặc gõ số trang" } else { "Số trang" })
                    .description(help.into_iter().flatten().collect::<Vec<_>>().join(" "))
                    .when_some(error, |field, error| field.error(error))
                    .child(Input::new(&self.input).id("translate-pages").aria_label("Số trang")),
            )
        });
        let every = (plan.picking && self.can_add() && !plan.translated.is_empty()).then(|| {
            let spec = plan.translated.to_spec(pages).unwrap_or_else(|| format!("1-{pages}"));
            h_flex().child(Button::new("all-translated").link().small().label("Chọn mọi trang đã dịch").on_click(cx.listener(move |this, _, window, cx| {
                (this.scope, this.show_error) = (Scope::Pick, false);
                this.chosen.clear();
                this.input.update(cx, |input, cx| input.set_value(spec.clone(), window, cx));
                cx.notify();
            })))
        });
        let rest = (!plan.picking && !plan.done().is_empty()).then(|| div().text_color(quiet).child(format!("Trang {}", pretty(&plan.rest, pages))));
        let all_done = plan.translated.len() == pages;
        let nothing = (plan.pages.is_empty() && plan.input_error.is_none() && (plan.chosen_any || all_done)).then(|| {
            let text = if all_done && !plan.chosen_any { "Mọi trang đã dịch. Chọn trang để dịch lại." } else { "Các trang đã chọn đang chờ dịch." };
            div().id("nothing-to-translate").test_support().text_color(quiet).child(text)
        });
        v_flex()
            .gap_3()
            .child(div().font_weight(FontWeight::MEDIUM).child("Trang cần dịch"))
            .children(scope)
            .children(chapters)
            .children(page_field)
            .children(every)
            .children(rest)
            .children(self.summary(plan, pages, cx))
            .children(nothing)
    }

    /// What happens to the chosen pages, when some of them have a translation.
    fn summary(&self, plan: &Plan, pages: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !plan.picking || !self.can_add() || plan.pages.is_empty() || plan.input_error.is_some() {
            return None;
        }
        let quiet = cx.theme().muted_foreground;
        let line = |what: &str, set: &PageSet| {
            (!set.is_empty()).then(|| h_flex().gap_1().flex_wrap().child(format!("{what} {} trang:", set.len())).child(div().text_color(quiet).child(pretty(set, pages))))
        };
        let redo = !plan.redo.is_empty();
        let warning = redo.then(|| {
            div().text_xs().text_color(quiet).child(
                "Trang dịch lại thay bản cũ. Chỗ bạn sửa (đoạn và thuật ngữ) vẫn được áp; ghi chú và đánh dấu trên các trang này có thể cần xem lại.",
            )
        });
        let new_sentences = redo.then(|| {
            let switch = Switch::new("new-sentences").checked(self.new_sentences).accessibility_label("Dịch lại bằng câu mới").on_change(cx.listener(|this, on: &bool, _, cx| {
                this.new_sentences = *on;
                cx.notify();
            }));
            let about = "Gửi lại các đoạn của trang dịch lại cho model. Tắt thì dàn lại trang bằng câu đã lưu, gần như không tốn tiền.";
            switch_row("Dịch lại bằng câu mới", about, switch, cx)
        });
        let summary = v_flex()
            .id("translate-summary")
            .test_support()
            .gap_1()
            .p_3()
            .rounded(cx.theme().radius)
            .bg(cx.theme().muted)
            .children(line("Dịch mới", &plan.fresh))
            .children(line("Dịch lại", &plan.redo))
            .children(warning);
        Some(v_flex().gap_3().child(summary).children(new_sentences).into_any_element())
    }

    fn more(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let contents = self.contents.read(cx);
        let detected = Detected::One { guess: contents.lang(), has_text: contents.has_text() };
        let summary = self.options.read(cx).summary();
        let toggle = Button::new("more-options")
            .ghost()
            .w_full()
            .h_auto()
            .py_1p5()
            .accessibility_label("Tùy chọn khác")
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(
                        v_flex()
                            .items_start()
                            .child(div().font_weight(FontWeight::MEDIUM).child("Tùy chọn khác"))
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).child(summary)),
                    )
                    .child(Icon::new(if self.more { IconName::ChevronUp } else { IconName::ChevronDown }).small()),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.more = !this.more;
                cx.notify();
            }));
        let fields = self.options.update(cx, |options, cx| options.fields(detected, cx));
        Collapsible::new().open(self.more).pt_3().border_t_1().border_color(cx.theme().border).child(toggle).content(div().px_2().pt_3().child(fields))
    }
}

impl Render for TranslateDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let pages = self.contents.read(cx).pages();
        let count: SharedString = match (self.contents.read(cx).failure(), pages) {
            (Some(why), _) => format!("Không đọc được tài liệu: {why}").into(),
            (None, 0) => "Đang đọc tài liệu…".into(),
            (None, pages) => format!("{pages} trang").into(),
        };
        let cover = page_frame(&self.pictures, Shot::page(self.target.pdf.clone(), 0, COVER_WIDTH), window, cx);
        let head = h_flex().gap_3().child(cover).child(
            v_flex().min_w_0().child(div().font_weight(FontWeight::MEDIUM).line_clamp(2).child(self.target.name.clone())).child(div().text_sm().text_color(quiet).child(count)),
        );
        let old = self.whole_only().then(|| {
            div().id("whole-only").test_support().text_color(quiet).child(
                "Bản dịch này chưa có bản đồ đoạn nên không dịch thêm hay dịch lại từng trang được. Dịch lại cả phần đã dịch để có bản đồ đoạn, rồi chọn trang như bình thường.",
            )
        });
        let plan = self.plan(cx);
        let choose = (pages > 0 && !self.whole_only()).then(|| self.choose_pages(&plan, pages, cx));
        let own = |job: &crate::queue::jobs::Job| job.order.pdf == self.target.pdf;
        let busy = Queue::global(cx).read(cx).jobs().active().is_some_and(|job| !own(job));
        v_flex()
            .id("translate-dialog")
            .test_support()
            .gap_4()
            .text_sm()
            .child(head)
            .children(old)
            .children(choose)
            .child(self.choice.clone())
            .children(blocker(cx))
            .child(self.more(cx))
            .when(busy, |body| body.child(div().text_xs().text_color(quiet).child("Đang dịch bài khác. Bài này sẽ tự chạy khi tới lượt.")))
    }
}
