//! What stands in place of the translation while there is none: how to get one, how far it is, or why it stopped.

use desktop_core::contracts::progress_event::Stage;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, SharedString, TestSupportExt as _, div, px};

use super::{Reader, ReaderEvent};
use crate::queue::Queue;
use crate::queue::errors::explain;
use crate::queue::jobs::{Job, Kind, Phase};
use crate::queue::progress::{self, STEPS, StepState};
use crate::queue::screen::ways_on;
use crate::translate::Want;

/// Compact progress: the bar of the step that runs, and all three steps.
fn steps(job: &Job, cx: &Context<Reader>) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let quiet = theme.muted_foreground;
    let states = progress::step_states(job);
    let bar = Progress::new("translation-progress").accessibility_label("Tiến độ dịch");
    let bar = if states.contains(&StepState::Active) { bar.value(job.percent as f32) } else { bar.loading(true) };
    let line = (job.stage == Some(Stage::Prepare)).then(|| div().text_xs().font_weight(FontWeight::MEDIUM).child(progress::line(job)));
    let rows = STEPS.into_iter().zip(states).enumerate().map(|(i, ((_, label), state))| {
        let how: SharedString = match state {
            StepState::Done => "xong".into(),
            StepState::Active => format!("{}%", job.percent.round()).into(),
            StepState::Skipped => "bỏ qua".into(),
            StepState::Todo => "chưa tới".into(),
        };
        h_flex()
            .justify_between()
            .gap_2()
            .text_xs()
            .text_color(if state == StepState::Active { theme.foreground } else { quiet })
            .when(state == StepState::Active, |row| row.font_weight(FontWeight::MEDIUM))
            .child(format!("Bước {}/3: {label}", i + 1))
            .child(how)
    });
    v_flex().w_full().gap_2().child(bar).children(line).child(v_flex().gap_1().children(rows))
}

impl Reader {
    pub(super) fn no_translation(&self, cx: &mut Context<Self>) -> AnyElement {
        let queue = Queue::global(cx);
        let jobs = queue.read(cx).jobs().clone();
        let pdf = self.path();
        let job = jobs.all().iter().rfind(|job| job.order.pdf == pdf && job.kind != Kind::Rebuild);
        let theme = cx.theme();
        let icon = |icon: IconName| Icon::new(icon).size(px(24.0)).text_color(theme.muted_foreground).into_any_element();
        let (id, picture, title, text, more): (&'static str, _, SharedString, SharedString, Option<AnyElement>) = match job.map(|job| (job, &job.phase)) {
            Some((job, phase)) if phase.is_active() => (
                "translation-runs",
                Spinner::new().into_any_element(),
                "Đang dịch tài liệu này".into(),
                "Bạn đọc được bản gốc trong lúc chờ. Bản dịch tự hiện ở đây khi xong.".into(),
                Some(steps(job, cx).into_any_element()),
            ),
            Some((job, Phase::Waiting)) => {
                let place = jobs.waiting().position(|other| other.id == job.id).unwrap_or(0) + 1;
                let text = "Một tài liệu khác đang dịch. Tài liệu này tự chạy khi tới lượt.";
                ("translation-waits", icon(IconName::Hourglass), format!("Thứ {place} trong hàng đợi").into(), text.into(), None)
            }
            Some((job, Phase::Failed(failure))) => {
                let why = explain(job);
                let more = v_flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_xs().text_center().text_color(theme.muted_foreground).child(failure.message.clone()))
                    .child(h_flex().flex_wrap().justify_center().gap_2().children(ways_on(job, &why, cx)));
                let picture = Icon::new(IconName::CircleAlert).size(px(24.0)).text_color(theme.danger).into_any_element();
                ("translation-failed", picture, format!("Dịch bị dừng giữa chừng: {}", why.title).into(), why.hint.into(), Some(more.into_any_element()))
            }
            _ => {
                let button = Button::new("translate-document")
                    .primary()
                    .icon(Icon::new(IconName::Languages))
                    .label("Dịch…")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ReaderEvent::Translate(Want::Rest))));
                let text = "Dịch để đọc bản gốc và bản dịch cạnh nhau. Bạn sẽ thấy ước tính thời gian và chi phí trước khi chạy.";
                ("no-translation", icon(IconName::FileText), "Chưa có bản dịch".into(), text.into(), Some(button.into_any_element()))
            }
        };
        let card = v_flex()
            .id(id)
            .test_support()
            .w(px(380.0))
            .max_w_full()
            .items_center()
            .gap_2()
            .p_6()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_lg()
            .child(picture)
            .child(div().text_center().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_center().text_color(theme.muted_foreground).child(text))
            .children(more.map(|more| div().w_full().pt_2().flex().justify_center().child(more)));
        div().size_full().flex().items_center().justify_center().p_6().child(card).into_any_element()
    }
}
