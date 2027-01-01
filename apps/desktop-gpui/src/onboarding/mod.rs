//! The Welcome screen: a real page on one side, what to do on the other, in two steps: choose the AI, then, if wanted, translate the first page
//! of a sample. Shown when no AI was ever set up, and again from the settings.

mod page;

use desktop_core::settings::{self, LEGACY_ENV_NOTICE};
use desktop_core::sidecar_files::RunRecord;
use desktop_core::translate::expected_out_dir;
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, EventEmitter, FontWeight, SharedString, Subscription, Window, div, px};

use crate::models::Load;
use crate::models::accounts::Accounts;
use crate::models::catalog::Catalog;
use crate::models::form::{ModelForm, Offer};
use crate::models::sign_in::{self, account_note, logo};
use crate::page_set::PageSet;
use crate::queue::errors::explain;
use crate::queue::jobs::{Job, Order, Phase};
use crate::queue::{Queue, progress};
use crate::state::{AppState, CoreStatus};
use crate::theme::{MONO, SERIF};
use crate::translate::contents::Contents;
use crate::translate::estimate::{Basis, Estimate, usd_text};
use crate::translate::options::RunOptions;
use crate::translate::plans::plan_of;
use crate::ui::{self, Button};
use page::{ComparedPage, Shown};

/// Up to this width the page stands above the steps.
const NARROW: f32 = 860.0;

/// The page of the sample that is translated.
const TRIAL_PAGES: &str = "1";

/// The subscriptions most people have: one press signs in and goes on.
const BRANDS: [(&str, &str); 2] = [("claude", "Claude"), ("chatgpt", "ChatGPT")];

#[derive(Clone, Debug, PartialEq)]
pub enum WelcomeEvent {
    /// To the library.
    Leave,
    Open { pdf: String },
    PickPdf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Choose,
    Trial,
}

struct Sample {
    pdf: String,
    /// The translated PDF, once there is one.
    translation: Option<String>,
    contents: Entity<Contents>,
    _changes: Subscription,
}

pub struct Welcome {
    state: Entity<AppState>,
    step: Step,
    form: Entity<ModelForm>,
    /// The form is open, for one way of paying.
    way: Option<Offer>,
    /// The subscription that was pressed: once it is signed in and has a model, it is saved and the next step comes.
    using: Option<&'static str>,
    sample: Load<Sample>,
    page: Entity<ComparedPage>,
    stop_armed: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<WelcomeEvent> for Welcome {}

/// No AI was ever set up.
pub fn is_needed(cx: &App) -> bool {
    let state = AppState::global(cx).read(cx);
    state.env_file().is_none() || !state.backend().model_config_path().exists || settings::model_arg(&state.settings().model).is_none()
}

/// The AI is set up: saved, with everything it needs.
fn is_ready(cx: &App) -> bool {
    let state = AppState::global(cx).read(cx);
    state.model_check().is_some() && state.blocker().is_none()
}

impl Welcome {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| ModelForm::new(Offer::All, window, cx));
        let page = cx.new(ComparedPage::new);
        let subscriptions = vec![
            cx.observe_in(&form, window, |this, _, window, cx| this.go_on(window, cx)),
            cx.observe_in(&Accounts::global(cx), window, |this, _, window, cx| this.go_on(window, cx)),
            cx.observe_in(&Catalog::global(cx), window, |this, _, window, cx| this.go_on(window, cx)),
            cx.observe(&AppState::global(cx), |_, _, cx| cx.notify()),
            cx.observe_in(&Queue::global(cx), window, |this, _, window, cx| this.show_page(window, cx)),
        ];
        Self {
            state: AppState::global(cx),
            step: Step::Choose,
            form,
            way: None,
            using: None,
            sample: Load::Idle,
            page,
            stop_armed: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.page.update(cx, |page, cx| page.release(window, cx));
    }

    /// The document of the trial is shown here, so nothing else has to tell about it.
    pub fn shows(&self, pdf: &str) -> bool {
        self.sample.ready().is_some_and(|sample| sample.pdf == pdf)
    }

    // ---------- Choosing the AI ----------

    fn use_brand(&mut self, id: &'static str, label: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.using = Some(id);
        if !Accounts::global(cx).read(cx).signed_in(id) {
            sign_in::open(id, label, window, cx);
        }
        self.go_on(window, cx);
    }

    /// The next thing to do for the subscription that was pressed.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(id) = self.using else { return };
        let accounts = Accounts::global(cx).read(cx);
        if !accounts.signed_in(id) {
            // Neither signed in nor signing in: it was given up.
            if accounts.sign_in().is_none() && accounts.list().ready().is_some() {
                self.using = None;
            }
            return;
        }
        let form = self.form.read(cx);
        if form.is_busy() {
            return;
        }
        if form.provider(cx).is_none_or(|p| p.id != id) {
            self.form.update(cx, |form, cx| form.set_provider(id, window, cx));
            return;
        }
        let has_model = !form.model(cx).is_empty();
        if !has_model && !matches!(Catalog::global(cx).read(cx).models(id), Load::Failed(_)) {
            return;
        }
        self.using = None;
        if !has_model {
            self.way = Some(Offer::Plans);
            return;
        }
        let saving = self.form.update(cx, |form, cx| form.save(window, cx));
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving.await;
            let _ = this.update_in(cx, |this, window, cx| match saved {
                Some(true) => this.show_trial(window, cx),
                // The form says what is wrong.
                _ => {
                    this.way = Some(Offer::Plans);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_way(&mut self, way: Offer, window: &mut Window, cx: &mut Context<Self>) {
        self.using = None;
        self.way = Some(way);
        self.form = cx.new(|cx| ModelForm::new(way, window, cx));
        self._subscriptions[0] = cx.observe_in(&self.form, window, |this, _, window, cx| this.go_on(window, cx));
        cx.notify();
    }

    // ---------- The trial ----------

    fn show_trial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.way, self.step) = (None, Step::Trial);
        self.look_at_sample(window, cx);
        cx.notify();
    }

    fn look_at_sample(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.sample, Load::Loading) {
            return;
        }
        if !matches!(self.sample, Load::Ready(_)) {
            self.sample = Load::Loading;
        }
        let state = self.state.read(cx);
        let backend = state.backend().clone();
        let looking = state.run(async move {
            let pdf = backend.sample_pdf()?;
            let translation = backend.probe_translation(pdf.clone()).await?.map(|probe| probe.mono);
            Ok((pdf, translation))
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = looking.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sample = match found {
                    Ok((pdf, translation)) => {
                        let contents = Contents::read(&pdf, cx);
                        let changes = cx.observe(&contents, |_, _, cx| cx.notify());
                        Load::Ready(Sample { pdf, translation, contents, _changes: changes })
                    }
                    Err(why) => Load::Failed(format!("Không chuẩn bị được bài mẫu: {why}").into()),
                };
                this.show_page(window, cx);
            });
        })
        .detach();
    }

    /// The trial ended.
    pub fn translated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_armed = false;
        self.look_at_sample(window, cx);
    }

    fn job(&self, cx: &App) -> Option<Job> {
        let pdf = &self.sample.ready()?.pdf;
        Queue::global(cx).read(cx).jobs().all().iter().find(|job| job.order.pdf == *pdf).cloned()
    }

    fn show_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let job = self.job(cx).filter(|job| job.phase == Phase::Running);
        let shown = match (&self.sample, self.step) {
            (Load::Ready(sample), Step::Trial) => Shown::Trial { pdf: sample.pdf.clone(), translation: sample.translation.clone() },
            _ => Shown::Sample,
        };
        self.page.update(cx, |page, cx| page.show(shown, job.map(|job| job.percent as f32), window, cx));
        cx.notify();
    }

    fn estimate(&self, cx: &App) -> Option<Estimate> {
        let contents = self.sample.ready()?.contents.read(cx);
        let queue = Queue::global(cx).read(cx);
        let history: Vec<&RunRecord> = queue.runs().iter().map(|run| &run.run).collect();
        let settings = self.state.read(cx).settings();
        let basis = Basis { history: &history, model: Some(&settings.model), review: !settings.no_review, lang: Default::default() };
        basis.estimate(&PageSet::whole(1), &PageSet::default(), |page| contents.chars(page))
    }

    /// What the trial was translated with and what it took, from the run log.
    fn spent(&self, pdf: &str, cx: &App) -> String {
        let queue = Queue::global(cx).read(cx);
        let Some(run) = queue.runs().iter().rev().find(|run| run.pdf == pdf).map(|run| &run.run) else { return String::new() };
        let Some(model) = run.model.as_deref() else { return String::new() };
        let cost = match (plan_of(Some(model)), run.cost_usd) {
            (Some(plan), _) => format!(", dùng gói {}", plan.name),
            (None, Some(usd)) => format!(", chi phí {}", usd_text(usd)),
            (None, None) => String::new(),
        };
        format!("Dịch bằng {model}{cost}. ")
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let (Some(sample), Some(estimate)) = (self.sample.ready(), self.estimate(cx)) else { return };
        let Some(out_dir) = expected_out_dir(&sample.pdf, None) else { return };
        let model = Some(self.state.read(cx).settings().model.clone());
        let order = Order {
            pdf: sample.pdf.clone(),
            out_dir: out_dir.to_string_lossy().into_owned(),
            pages: Some(TRIAL_PAGES.into()),
            page_count: Some(sample.contents.read(cx).pages()),
            options: RunOptions::new(None, true, cx).for_job(model),
            earlier_models: Vec::new(),
            estimate: Some(estimate),
        };
        Queue::global(cx).update(cx, |queue, cx| queue.translate(order, cx));
    }

    /// Stopping takes two presses: what is not finished is lost.
    fn stop(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.stop_armed {
            Queue::global(cx).update(cx, |queue, cx| queue.stop(id, cx));
        }
        self.stop_armed = !self.stop_armed;
        cx.notify();
    }

    // ---------- What shows ----------

    fn brand(&self, id: &'static str, label: &'static str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let signed_in = Accounts::global(cx).read(cx).signed_in(id);
        let text = match (signed_in, self.using == Some(id)) {
            (true, true) => "Đang chuẩn bị…",
            (true, false) => "Đã đăng nhập",
            _ => "Đăng nhập, dùng gói đang trả hằng tháng",
        };
        let known = Catalog::global(cx).read(cx).providers().ready().is_some();
        let picture = logo(id, cx.theme().is_dark(), 24.0).map(|logo| logo.into_any_element());
        wide_button(id, picture, label, text, cx)
            .min_h(px(68.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(cx.theme().input)
            .disabled(!known || self.using.is_some())
            .on_click(cx.listener(move |this, _, window, cx| this.use_brand(id, label, window, cx)))
    }

    fn choose(&self, cx: &mut Context<Self>) -> AnyElement {
        let ready = is_ready(cx);
        let next = |button: Button| button.on_click(cx.listener(|this, _, window, cx| this.show_trial(window, cx)));
        if let Some(way) = self.way {
            let (title, about) = match way {
                Offer::Plans => ("Dùng gói khác", "Chọn dịch vụ bạn đang trả tiền hằng tháng."),
                _ => (
                    "Dùng API key",
                    "API key là mã bí mật để ứng dụng gọi AI bằng tài khoản của bạn. Dịch bao nhiêu trả bấy nhiêu. AI chạy trên máy của bạn cũng chọn ở đây.",
                ),
            };
            let saved = !self.form.read(cx).is_changed(cx);
            let save = cx.listener(|this, _, window, cx| {
                let saving = this.form.update(cx, |form, cx| form.save(window, cx));
                cx.spawn_in(window, async move |this, cx| {
                    if saving.await == Some(true) {
                        let _ = this.update_in(cx, |this, window, cx| this.show_trial(window, cx));
                    }
                })
                .detach();
            });
            let form = self.form.read(cx);
            let blocked = form.is_busy() || form.problem(cx).is_some();
            let go = Button::new("welcome-next").primary().label("Tiếp tục");
            // One button saves and goes on; nothing is written again when nothing changed.
            let go = if ready && saved { next(go) } else { go.disabled(blocked).on_click(save) };
            return v_flex()
                .gap_5()
                .child(heading(title))
                .child(lead(format!("{about} Thông tin đăng nhập nằm trên máy này và chỉ được gửi tới dịch vụ bạn chọn."), cx))
                .child(self.form.clone())
                .children(account_note(cx))
                .child(h_flex().gap_2().child(go).child(Button::new("welcome-back").outline().label("Quay lại").on_click(cx.listener(|this, _, _, cx| {
                    this.way = None;
                    cx.notify();
                }))))
                .into_any_element();
        }
        let failed = match Catalog::global(cx).read(cx).providers() {
            Load::Failed(why) => {
                let text = match self.state.read(cx).core() {
                    CoreStatus::Missing(_) => format!("Không tìm thấy lõi dịch twinlex. {why} Cài lõi hoặc chọn lõi trong Cài đặt, rồi bấm Thử lại."),
                    _ => format!("Không tải được danh sách nhà cung cấp AI: {why}. Kiểm tra lõi dịch và mạng rồi bấm Thử lại."),
                };
                let retry = Button::new("retry-catalog").outline().label("Thử lại").on_click(|_, _, cx| Catalog::global(cx).update(cx, |catalog, cx| catalog.retry(cx)));
                let settings = Button::new("welcome-settings").outline().label("Mở Cài đặt").on_click(|_, window, cx| crate::shell::open_settings(window, cx));
                Some(v_flex().gap_2().child(Alert::error("why", text)).child(h_flex().gap_2().child(retry).child(settings)))
            }
            _ => None,
        };
        let state = self.state.read(cx);
        let legacy = settings::is_legacy_env_file(state.settings().env_file.as_deref(), &state.backend().model_config_path().path);
        let model = state.settings().model.clone();
        let brands: Vec<_> = BRANDS.into_iter().map(|(id, label)| self.brand(id, label, cx).into_any_element()).collect();
        let more = [
            ("welcome-plans", "Gói khác", "Kimi, GLM, Qwen, SuperGrok…", Offer::Plans),
            ("welcome-keys", "API key hoặc AI trên máy", "OpenRouter, Gemini, Ollama…", Offer::Keys),
        ]
        .map(|(id, title, text, way)| wide_button(id, None, title, text, cx).min_h(px(54.0)).on_click(cx.listener(move |this, _, window, cx| this.open_way(way, window, cx))));
        let keep = ready.then(|| {
            h_flex()
                .flex_wrap()
                .gap_1()
                .child("Đang dùng")
                .child(div().font_family(MONO).text_sm().child(model))
                .child(Button::new("keep-model").link().label("Giữ nguyên").on_click(cx.listener(|this, _, window, cx| this.show_trial(window, cx))))
        });
        v_flex()
            .gap_5()
            .child(heading("Đọc PDF nước ngoài bằng tiếng Việt"))
            .child(lead("Hình, công thức và cách trình bày vẫn ở chỗ cũ. Để bắt đầu, chọn AI sẽ dịch cho bạn.", cx))
            .when(legacy, |step| step.child(Alert::info("legacy", LEGACY_ENV_NOTICE)))
            .children(failed)
            .child(v_flex().gap_3().children(brands))
            .child(v_flex().gap_1().children(more))
            .children(keep)
            .children(account_note(cx))
            .into_any_element()
    }

    fn trial(&self, cx: &mut Context<Self>) -> AnyElement {
        let step = v_flex().gap_5();
        let job = self.job(cx);
        let translated = self.sample.ready().is_some_and(|sample| sample.translation.is_some());
        if translated {
            let pdf = self.sample.ready().map(|sample| sample.pdf.clone()).unwrap_or_default();
            return step
                .child(heading("Trang đầu đã sang tiếng Việt"))
                .child(lead(format!("{}Giờ bạn mở PDF của mình được rồi.", self.spent(&pdf, cx)), cx))
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(Button::new("open-own").primary().label("Mở PDF của bạn").on_click(cx.listener(|_, _, _, cx| cx.emit(WelcomeEvent::PickPdf))))
                        .child(Button::new("read-sample").outline().label("Đọc bài mẫu").on_click(cx.listener(move |_, _, _, cx| cx.emit(WelcomeEvent::Open { pdf: pdf.clone() })))),
                )
                .into_any_element();
        }
        let step = step.child(heading("Dịch thử một trang"));
        if let Some(job) = job.as_ref().filter(|job| !job.phase.is_finished()) {
            let bar = Progress::new("trial-progress").accessibility_label("Tiến độ dịch thử");
            let bar = if job.phase == Phase::Running { bar.value(job.percent as f32) } else { bar.loading(true) };
            let line = if job.phase == Phase::Waiting { "Đang chờ tới lượt trong hàng đợi".into() } else { progress::line(job) };
            let id = job.id.clone();
            return step
                .child(lead("Bản dịch sẽ hiện ngay trên trang bên cạnh khi xong.", cx))
                .child(v_flex().id("trial-runs").test_support().gap_2().child(div().text_sm().child(line)).child(bar))
                .child(h_flex().child(
                    Button::new("stop-trial")
                        .outline()
                        .label(if self.stop_armed { "Bấm lần nữa để dừng" } else { "Dừng dịch" })
                        .disabled(job.phase == Phase::Cancelling)
                        .on_click(cx.listener(move |this, _, _, cx| this.stop(&id, cx))),
                ))
                .into_any_element();
        }
        let ended = job.as_ref().map(|job| {
            let why = explain(job);
            let title: SharedString = if job.failure().is_some() { why.title.into() } else { "Đã dừng dịch thử".into() };
            let alert = if job.failure().is_some() { Alert::error("why", why.hint) } else { Alert::info("why", "Bấm Dịch lại khi bạn sẵn sàng.") };
            div().id("trial-ended").test_support().child(alert.title(title))
        });
        let broken = match &self.sample {
            Load::Failed(why) => Some(Alert::error("sample", why.clone())),
            _ => None,
        };
        let quiet = cx.theme().muted_foreground;
        let estimate = self.estimate(cx);
        let model = self.state.read(cx).settings().model.clone();
        let row = |name: &'static str, value: String| h_flex().gap_3().text_sm().child(div().w(px(110.0)).text_color(quiet).child(name)).child(value);
        let numbers = v_flex()
            .gap_1()
            .child(row("Model", model))
            .child(row("Chi phí trang 1", estimate.as_ref().map_or("…".into(), Estimate::price)))
            .child(row("Thời gian", estimate.as_ref().map_or("…".into(), Estimate::time)));
        step.child(lead("Xem chất lượng trên trang đầu của bài mẫu trước khi dịch PDF của bạn.", cx))
            .children(ended)
            .children(broken)
            .child(numbers)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("start-trial")
                            .primary()
                            .icon(Icon::new(IconName::Languages))
                            .label(if job.is_some() { "Dịch lại" } else { "Dịch thử" })
                            .disabled(estimate.is_none() || !is_ready(cx))
                            .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                    )
                    .child(Button::new("other-ai").outline().label("Đổi AI").on_click(cx.listener(|this, _, window, cx| {
                        this.step = Step::Choose;
                        this.show_page(window, cx);
                    }))),
            )
            .into_any_element()
    }
}

/// A choice over the whole width: a name and a line about it.
fn wide_button(id: &'static str, picture: Option<AnyElement>, title: &'static str, text: &'static str, cx: &App) -> Button {
    let words = v_flex()
        .flex_1()
        .items_start()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(div().text_size(px(13.0)).font_weight(FontWeight::NORMAL).text_color(cx.theme().muted_foreground).child(text));
    let row = h_flex().w_full().gap_3().children(picture).child(words).child(Icon::new(IconName::ChevronRight).text_color(cx.theme().muted_foreground));
    Button::new(id).w_full().h_auto().py_2().px_4().ghost().text_color(cx.theme().foreground).accessibility_label(title).child(row)
}

fn heading(text: &'static str) -> impl IntoElement {
    div().font_family(SERIF).text_size(px(38.0)).line_height(px(44.0)).font_weight(FontWeight::SEMIBOLD).child(text)
}

fn lead(text: impl Into<SharedString>, cx: &App) -> gpui_kit::Div {
    div().text_base().text_color(cx.theme().muted_foreground).child(text.into())
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = f32::from(window.viewport_size().width) <= NARROW;
        let step = match self.step {
            Step::Choose => self.choose(cx),
            Step::Trial => self.trial(cx),
        };
        let theme = cx.theme();
        let (n, tried) = match self.step {
            Step::Choose => (1, false),
            Step::Trial => (2, self.sample.ready().is_some_and(|sample| sample.translation.is_some())),
        };
        let leave = match (self.step, tried) {
            (_, true) => "Vào Thư viện",
            (Step::Trial, _) => "Bỏ qua, vào Thư viện",
            _ => "Để sau, vào Thư viện",
        };
        let head = h_flex()
            .h(px(60.0))
            .flex_none()
            .gap_2()
            .child(ui::logo(cx))
            .child(div().font_family(SERIF).font_weight(FontWeight::SEMIBOLD).child(crate::APP_NAME))
            .child(div().flex_1())
            .child(div().text_color(theme.muted_foreground).child(format!("Bước {n}/2")));
        let steps = v_flex()
            .id("welcome")
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(theme.popover)
            .px(px(if narrow { 24.0 } else { 40.0 }))
            .overflow_y_scroll()
            .child(head)
            .child(div().flex_1().flex().items_center().justify_center().py_6().child(div().w_full().max_w(px(460.0)).child(step)))
            .child(
                h_flex().flex_none().justify_center().pb_5().child(
                    h_flex().w_full().max_w(px(460.0)).child(Button::new("leave-welcome").ghost().label(leave).on_click(cx.listener(|_, _, _, cx| cx.emit(WelcomeEvent::Leave)))),
                ),
            );
        let page = div()
            .flex()
            .flex_none()
            .justify_center()
            .overflow_hidden()
            .bg(crate::library::hero::ground(cx))
            .map(|half| if narrow { half.h(px(240.0)).pt_3() } else { half.w(gpui_kit::relative(0.52)).h_full().items_center() })
            .child(self.page.clone());
        div().size_full().flex().when(narrow, |both| both.flex_col()).child(page).child(steps)
    }
}

/// What to say when the Welcome screen is left.
pub fn farewell(cx: &App) -> Option<&'static str> {
    is_ready(cx).then_some("Đã sẵn sàng. Kéo thả PDF vào cửa sổ hoặc bấm Mở PDF để bắt đầu dịch.")
}
