//! The Queue screen: jobs that stopped, the one that works, and the ones that wait.

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use desktop_core::recents::RecentView;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, h_virtual_list, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, EventEmitter, FontWeight, Role, SharedString, Subscription, Task, TestSupportExt as _, Window, div, px, size};

use super::Queue;
use super::errors::{Explanation, Fix, explain, other_model};
use super::jobs::{Job, Kind, Phase};
use super::progress::{self, STEPS, StepState};
use crate::actions::OpenSettings;
use crate::page_pictures::{PagePictures, Shot, page_frame};
use crate::page_set::PageSet;
use crate::shell::{library_title, log, page_header};
use crate::state::AppState;
use crate::theme::SERIF;
use crate::toasts::Message;
use crate::translate::estimate::usd_text;
use crate::translate::plans::plan_of;

/// The first press on Stop only asks for a second one within this time.
const STOP_ARMED_FOR: Duration = Duration::from_secs(3);
/// The first page of the working job beside its progress only in a window at least this wide.
const WITH_PAGE: f32 = 1000.0;
/// Width of the pictures, in px.
const PAGE: f32 = 360.0;
const FILM: f32 = 64.0;
const COVER: f32 = 44.0;

#[derive(Clone, Debug, PartialEq)]
pub enum QueueScreenEvent {
    Open { pdf: String },
    /// To the documents that have no translation yet.
    Library,
}

pub struct QueueScreen {
    queue: Entity<Queue>,
    /// Titles and page counts of the library.
    library: HashMap<String, (SharedString, Option<usize>)>,
    pictures: Entity<PagePictures>,
    /// The job whose Stop was pressed once.
    armed: Option<(String, Task<()>)>,
    clock: Option<Task<()>>,
    _loading: Task<()>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<QueueScreenEvent> for QueueScreen {}

pub fn file_name(path: &str) -> SharedString {
    Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned().into()
}

/// What a job cost so far or in the end.
pub fn cost(job: &Job) -> String {
    match (plan_of(job.order.options.model.as_deref()), job.cost_usd) {
        (Some(plan), _) => format!("theo gói {}", plan.name),
        (None, Some(usd)) => usd_text(usd),
        (None, None) => "chưa biết giá".into(),
    }
}

/// Every model that worked on a job that went on with another one.
fn models_used(job: &Job) -> Option<String> {
    let order = &job.order;
    (!order.earlier_models.is_empty()).then(|| order.earlier_models.iter().chain(&order.options.model).cloned().collect::<Vec<_>>().join(", "))
}

/// The ways on for a job that stopped: see what is left of the plan, go on, go on with the model chosen in the settings since. Nothing changes
/// the model by itself.
pub fn ways_on(job: &Job, why: &Explanation, cx: &App) -> Vec<Button> {
    let state = AppState::global(cx);
    let usage = plan_of(job.order.options.model.as_deref()).and_then(|plan| plan.usage_url).filter(|_| why.fix == Fix::Limit);
    let other = other_model(job, &state.read(cx).settings().model).map(str::to_owned);
    let retry = |button: Button, model: Option<String>| {
        let id = job.id.clone();
        button.small().on_click(move |_, _, cx| Queue::global(cx).update(cx, |queue, cx| queue.retry(&id, model.as_deref(), cx)))
    };
    let again = Button::new("retry").icon(Icon::new(IconName::RefreshCw)).label(if why.resume { "Dịch tiếp" } else { "Thử lại" });
    let again = if usage.is_some() || other.is_some() { again.outline() } else { again.primary() };
    let settings = match why.fix {
        Fix::Retry => None,
        Fix::Limit => Some("Đổi model…"),
        _ => Some("Mở Cài đặt"),
    };
    let log = job.failure().is_some_and(|failure| !failure.tail.is_empty() || failure.log_path.is_some()).then(|| {
        let job = job.clone();
        Button::new("job-log").ghost().small().label("Xem nhật ký").on_click(move |_, window, cx| log::open(&job, window, cx))
    });
    let usage_button = usage.map(|url| Button::new("plan-usage").primary().small().label("Quản lý mức dùng").on_click(move |_, _, cx| cx.open_url(url)));
    let other = other.map(|model| {
        let button = Button::new("retry-other").label(format!("Dịch tiếp bằng {model}"));
        retry(if usage.is_some() { button.outline() } else { button.primary() }, Some(model))
    });
    let settings = settings.map(|label| Button::new("job-settings").outline().small().label(label).on_click(|_, _, cx| cx.dispatch_action(&OpenSettings)));
    [usage_button, Some(retry(again, None)), other, settings, log].into_iter().flatten().collect()
}

impl QueueScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let queue = Queue::global(cx);
        let pictures = cx.new(|_| PagePictures::new(80));
        let subscriptions = [cx.observe(&queue, |_, _, cx| cx.notify()), cx.observe(&pictures, |_, _, cx| cx.notify())];
        let state = AppState::global(cx).read(cx);
        let backend = state.backend().clone();
        let loading = state.run(async move { backend.list_recents().await });
        let loading = cx.spawn(async move |this, cx| {
            let entries = loading.await.unwrap_or_default();
            let _ = this.update(cx, |this: &mut Self, cx| {
                let known = |view: RecentView| (view.entry.pdf.clone(), (library_title(&view.entry).into(), view.entry.total_pages.map(|n| n as usize)));
                this.library = entries.into_iter().map(known).collect();
                cx.notify();
            });
        });
        Self { queue, library: HashMap::new(), pictures, armed: None, clock: None, _loading: loading, _subscriptions: subscriptions }
    }

    pub fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pictures.update(cx, |pictures, cx| pictures.clear(window, cx));
    }

    fn title(&self, pdf: &str) -> SharedString {
        self.library.get(pdf).map_or_else(|| file_name(pdf), |(title, _)| title.clone())
    }

    /// Times move while a job works.
    fn tick(&mut self, works: bool, cx: &mut Context<Self>) {
        if !works {
            self.clock = None;
        } else if self.clock.is_none() {
            self.clock = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            }));
        }
    }

    fn stop(&mut self, id: String, cx: &mut Context<Self>) {
        if self.armed.take().is_some_and(|(armed, _)| armed == id) {
            self.queue.update(cx, |queue, cx| queue.stop(&id, cx));
        } else {
            let disarm = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STOP_ARMED_FOR).await;
                let _ = this.update(cx, |this, cx| {
                    this.armed = None;
                    cx.notify();
                });
            });
            self.armed = Some((id, disarm));
        }
        cx.notify();
    }

    fn remove(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(removed) = self.queue.update(cx, |queue, cx| queue.remove(id, cx)) else { return };
        let title = self.title(&removed.1.order.pdf);
        let text = if removed.1.phase == Phase::Waiting { format!("Đã bỏ “{title}” khỏi hàng đợi.") } else { format!("Đã bỏ thẻ lỗi của “{title}”.") };
        let queue = self.queue.clone();
        let undo = move |_: &mut Window, cx: &mut App| Task::ready(queue.update(cx, |queue, cx| queue.restore(removed.clone(), cx)));
        Message::new(text).undo(Rc::new(undo)).show(window, cx);
    }

    fn stopped(&self, job: &Job, cx: &mut Context<Self>) -> AnyElement {
        let why = explain(job);
        let title = self.title(&job.order.pdf);
        let at = match job.stage {
            None => "Dừng trước khi lõi chạy".into(),
            Some(stage) => match STEPS.iter().position(|(step, _)| *step == stage) {
                Some(step) => format!("Dừng ở bước {}/3", step + 1),
                None => "Dừng khi đang tải phần cần cho lần dịch đầu".into(),
            },
        };
        let pages = progress::pages_done(job).map(|(done, all)| format!("đã dịch {done}/{all} trang"));
        let about = [Some(at), pages, Some(cost(job))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let failed = matches!(job.phase, Phase::Failed(_));
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let (border, tint) = if failed { (theme.danger, theme.danger.opacity(0.08)) } else { (theme.border, theme.muted) };
        let id = job.id.clone();
        v_flex()
            .id(SharedString::from(format!("stopped-{id}")))
            .test_support()
            .role(Role::ListItem)
            .gap_3()
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_family(SERIF).text_xl().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                            .child(div().text_sm().text_color(quiet).child(about))
                            .children(models_used(job).map(|models| div().text_xs().text_color(quiet).child(format!("Model đã dùng: {models}")))),
                    )
                    .child(
                        Button::new(SharedString::from(format!("dismiss-{id}")))
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::X))
                            .accessibility_label(format!("Bỏ thẻ lỗi của {title}"))
                            .on_click(cx.listener(move |this, _, window, cx| this.remove(&id, window, cx))),
                    ),
            )
            .child(
                v_flex()
                    .p_4()
                    .gap_2()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(border)
                    .bg(tint)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{}.", why.title)))
                    .child(why.hint.clone())
                    .children(job.failure().map(|failure| div().text_sm().text_color(quiet).child(format!("Lõi báo: {}", failure.message))))
                    .child(h_flex().flex_wrap().gap_2().pt_1().children(ways_on(job, &why, cx))),
            )
            .into_any_element()
    }

    fn steps(&self, job: &Job, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let states = progress::step_states(job);
        v_flex().gap_2p5().children(STEPS.into_iter().zip(states).filter(|_| job.kind != Kind::Rebuild).map(|((_, label), state)| {
            let (icon, color) = match state {
                StepState::Done => (IconName::Check, theme.success),
                StepState::Active => (IconName::CircleDot, theme.primary),
                StepState::Skipped => (IconName::SkipForward, theme.muted_foreground),
                StepState::Todo => (IconName::Circle, theme.muted_foreground),
            };
            let note = match state {
                StepState::Skipped => " · bỏ qua".into(),
                StepState::Active => format!(" · {}%", job.percent.round()),
                _ => String::new(),
            };
            h_flex()
                .gap_2p5()
                .text_color(theme.muted_foreground)
                .when(state == StepState::Active, |row| row.text_color(theme.foreground).font_weight(FontWeight::SEMIBOLD))
                .child(Icon::new(icon).size(px(18.0)).text_color(color))
                .child(format!("{label}{note}"))
        }))
    }

    fn numbers(&self, job: &Job, cx: &App) -> impl IntoElement + use<> {
        let quiet = cx.theme().muted_foreground;
        let ran = job.worked(Instant::now()).map_or("—".into(), |(all, _)| progress::duration_text(all));
        let left = match progress::seconds_left(job) {
            Some(seconds) => progress::duration_text(Duration::from_secs_f64(seconds)),
            None if progress::is_finishing(job) => "sắp xong".into(),
            None => "chưa đủ số liệu".into(),
        };
        let expected = job.order.estimate.as_ref().and_then(|estimate| estimate.usd).map(|usd| format!(" trên khoảng {}", usd_text(usd)));
        let model = job.order.options.model.clone().unwrap_or_else(|| "mặc định".into());
        let rows = [
            Some(("Đã chạy", ran)),
            Some(("Còn khoảng", left)),
            Some(("Chi phí", format!("{}{}", cost(job), expected.unwrap_or_default()))),
            Some(("Model", model)),
            models_used(job).map(|models| ("Model đã dùng", models)),
        ];
        v_flex().gap_1p5().children(rows.into_iter().flatten().map(|(label, value)| {
            h_flex()
                .items_start()
                .justify_between()
                .gap_4()
                .child(div().flex_none().text_color(quiet).child(label))
                .child(div().min_w_0().text_right().font_weight(FontWeight::MEDIUM).child(value))
        }))
    }

    /// Every page of the document in a row: the translated ones in full, the others pale.
    fn film(&self, job: &Job, pages: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let set = PageSet::parse(job.order.pages.as_deref().unwrap_or(""), pages).unwrap_or_else(|| PageSet::whole(pages));
        let done = if job.kind == Kind::Rebuild { set.len() } else { progress::pages_done(job).map_or(0, |(done, _)| done) };
        // The core does not say which pages it is at: they are done in order.
        let done: Vec<usize> = set.iter().take(done).collect();
        let pdf = job.order.pdf.clone();
        let sizes = Rc::new(vec![size(px(FILM + 8.0), px(FILM / 0.707 + 24.0)); pages]);
        let film = h_virtual_list(cx.entity(), "job-pages", sizes, move |this, range, window, cx| {
            let quiet = cx.theme().muted_foreground;
            range
                .map(|page| {
                    let pale = if !set.has(page) { 0.45 } else if done.binary_search(&page).is_ok() { 1.0 } else { 0.4 };
                    let picture = page_frame(&this.pictures, Shot::page(pdf.clone(), page, FILM), window, cx);
                    v_flex().w(px(FILM + 8.0)).items_center().gap_1().child(picture.opacity(pale)).child(div().text_xs().text_color(quiet).child(format!("{}", page + 1)))
                })
                .collect()
        });
        div().w_full().h(px(FILM / 0.707 + 32.0)).child(film)
    }

    fn working(&mut self, job: &Job, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let title = self.title(&job.order.pdf);
        let kind = match job.kind {
            Kind::Translate => "",
            Kind::Rebuild => "Dựng lại · ",
            Kind::Append => "Dịch thêm · ",
        };
        let armed = self.armed.as_ref().is_some_and(|(id, _)| *id == job.id);
        let percent = progress::percent(job, Instant::now());
        let counted = (job.kind != Kind::Rebuild && job.stage == Some(STEPS[2].0) && !progress::is_finishing(job)).then(|| progress::pages_done(job)).flatten();
        let line = format!("{}{}", progress::line(job), counted.map_or(String::new(), |(done, all)| format!(" · khoảng {done}/{all} trang")));
        let pages = self.library.get(&job.order.pdf).and_then(|(_, pages)| *pages).or(job.order.page_count).or_else(|| progress::page_count(job)).unwrap_or(0);
        let (stop, pdf, shown) = (job.id.clone(), job.order.pdf.clone(), job.clone());
        let buttons = h_flex()
            .flex_none()
            .gap_2()
            .child(
                Button::new("stop-job")
                    .danger()
                    .label(if armed { "Bấm lần nữa để dừng" } else { "Dừng dịch" })
                    .disabled(job.phase == Phase::Cancelling)
                    .on_click(cx.listener(move |this, _, _, cx| this.stop(stop.clone(), cx))),
            )
            .child(Button::new("read-source").primary().label("Đọc bản gốc").on_click(cx.listener(move |_, _, _, cx| cx.emit(QueueScreenEvent::Open { pdf: pdf.clone() }))));
        let page = (window.viewport_size().width.as_f32() >= WITH_PAGE).then(|| {
            let picture = page_frame(&self.pictures, Shot::page(job.order.pdf.clone(), 0, PAGE), window, cx);
            div().flex_1().min_w_0().flex().justify_center().p_6().rounded(cx.theme().radius_lg).bg(cx.theme().muted).child(picture)
        });
        let quiet = cx.theme().muted_foreground;
        let number = h_flex()
            .items_baseline()
            .font_family(SERIF)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(56.0))
            .line_height(px(60.0))
            .child(percent.map_or("…".into(), |percent| format!("{}", percent.round())))
            .when(percent.is_some(), |row| row.child(div().text_2xl().text_color(quiet).child("%")));
        let bar = Progress::new("job-progress").accessibility_label(format!("Tiến độ {title}"));
        let status = v_flex()
            .w(px(320.0))
            .when(page.is_none(), |column| column.w_full())
            .flex_none()
            .gap_6()
            .child(
                v_flex()
                    .gap_2()
                    .child(number)
                    .child(div().id("job-line").test_support().role(Role::Status).child(line))
                    .child(percent.map_or_else(|| Progress::new("job-progress").loading(true), |percent| bar.value(percent as f32))),
            )
            .child(self.steps(job, cx))
            .child(self.numbers(job, cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_1()
                    .text_sm()
                    .text_color(quiet)
                    .child("Bản dịch hiện ra khi chạy xong cả lượt.")
                    .child(Button::new("job-log").link().small().label("Xem nhật ký").on_click(move |_, window, cx| log::open(&shown, window, cx))),
            );
        v_flex()
            .id("working-job")
            .test_support()
            .gap_6()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_4()
                    .child(div().flex_1().min_w(px(280.0)).font_family(SERIF).text_size(px(32.0)).line_height(px(38.0)).font_weight(FontWeight::SEMIBOLD).child(format!("{kind}{title}")))
                    .child(buttons),
            )
            .child(h_flex().gap_10().items_center().children(page).child(status))
            .when(pages > 0, |section| section.child(self.film(job, pages, cx)))
            .into_any_element()
    }

    fn waiting(&mut self, jobs: &[Job], window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<AnyElement> = jobs
            .iter()
            .enumerate()
            .map(|(i, job)| {
                let title = self.title(&job.order.pdf);
                let what = match job.kind {
                    Kind::Translate => None,
                    Kind::Rebuild => Some("Dựng lại".to_owned()),
                    Kind::Append => Some("Dịch thêm".to_owned()),
                };
                let pages = progress::page_count(job).map(|n| format!("{n} trang"));
                let about = [Some(format!("Thứ {} trong hàng đợi", i + 1)), what, pages, job.order.options.model.clone()];
                let picture = page_frame(&self.pictures, Shot::page(job.order.pdf.clone(), 0, COVER), window, cx);
                let id = job.id.clone();
                h_flex()
                    .id(SharedString::from(format!("waiting-{id}")))
                    .test_support()
                    .role(Role::ListItem)
                    .gap_4()
                    .py_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(picture)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().font_family(SERIF).font_weight(FontWeight::SEMIBOLD).child(title.clone()))
                            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(about.into_iter().flatten().collect::<Vec<_>>().join(" · "))),
                    )
                    .child(
                        Button::new(SharedString::from(format!("unqueue-{id}")))
                            .ghost()
                            .icon(Icon::new(IconName::X))
                            .accessibility_label(format!("Bỏ {title} khỏi hàng đợi"))
                            .on_click(cx.listener(move |this, _, window, cx| this.remove(&id, window, cx))),
                    )
                    .into_any_element()
            })
            .collect();
        v_flex().gap_3().child(div().font_family(SERIF).text_xl().font_weight(FontWeight::SEMIBOLD).child("Đang chờ")).children(rows).into_any_element()
    }
}

impl Render for QueueScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let jobs = self.queue.read(cx).jobs().clone();
        let working = jobs.active().cloned();
        self.tick(working.is_some(), cx);
        let stopped: Vec<_> = jobs.all().iter().filter(|job| matches!(job.phase, Phase::Failed(_) | Phase::Cancelled)).map(|job| self.stopped(job, cx)).collect();
        let waiting: Vec<Job> = jobs.waiting().cloned().collect();
        let empty = stopped.is_empty() && working.is_none() && waiting.is_empty();
        let header = working.is_none().then(|| page_header("Hàng đợi"));
        let working = working.map(|job| self.working(&job, window, cx));
        let waiting = (!waiting.is_empty()).then(|| self.waiting(&waiting, window, cx));
        let nothing = empty.then(|| {
            v_flex()
                .id("queue-empty")
                .test_support()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Không có bài nào đang dịch"))
                .child(
                    div()
                        .max_w(px(420.0))
                        .text_center()
                        .text_color(cx.theme().muted_foreground)
                        .child("Chọn bài trong Thư viện rồi bấm Dịch. Bạn đọc được bản gốc trong lúc chờ."),
                )
                .child(Button::new("queue-pick").primary().label("Chọn bài chưa dịch").on_click(cx.listener(|_, _, _, cx| cx.emit(QueueScreenEvent::Library))))
        });
        v_flex().id("queue").size_full().overflow_y_scroll().children(header).child(
            v_flex()
                .flex_1()
                .w_full()
                .max_w(px(1200.0))
                .mx_auto()
                .px(px(40.0))
                .when(window.viewport_size().width.as_f32() < 760.0, |column| column.px_4())
                .py_8()
                .gap_10()
                .children(stopped)
                .children(working)
                .children(waiting)
                .children(nothing),
        )
    }
}
