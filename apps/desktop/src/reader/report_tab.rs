//! The panel about the translation: what to look at again, what it cost, and what each pass did.

use std::sync::Arc;
use std::time::Duration;

use desktop_core::contracts::runs::RunRecordBilling;
use desktop_core::sidecar_files::{DocRun, ReviewEntry, ReviewStatus, RunKind, RunRecord, RunStatus};
use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Div, FontWeight, Role, SharedString, div, px, relative};
use serde_json::Value;

use super::paragraph_map::ParagraphMap;
use super::report::{Report, Reviewed, reviewed, time_text};
use super::{Reader, ReaderEvent, review_dialog};
use crate::page_set::PageSet;
use crate::queue::Queue;
use crate::queue::jobs::Phase;
use crate::queue::progress::duration_text;
use crate::stats::pass_colors;
use crate::stats::runs::{PASSES, count, percent};
use crate::theme::SERIF;
use crate::translate::Want;
use crate::translate::estimate::{usd_text, wall_seconds};
use crate::translate::plans::plan_of;
use crate::ui::{self, Button};

/// Things to look at that show before the rest is asked for.
const FIRST_CHECKS: usize = 20;

/// The report, and what it was made from.
struct Made {
    result: Arc<Value>,
    runs: Arc<Vec<DocRun>>,
    map: Arc<ParagraphMap>,
    review: Arc<Vec<ReviewEntry>>,
    report: Report,
    /// Changes of the review that were not taken.
    rejected: Vec<Reviewed>,
}

#[derive(Default)]
pub(super) struct ReportTab {
    /// What the review did, in the runs the translation is made of.
    pub review: Arc<Vec<ReviewEntry>>,
    made: Option<Made>,
    all_checks: bool,
    details: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum About {
    /// The core did not take an edit.
    Edit,
    /// A change of the review was not taken.
    Review,
    /// Pages that are pictures were not read.
    UnreadPages,
}

/// Something the reader should look at.
struct Check {
    paragraph: Option<String>,
    page: Option<usize>,
    about: About,
    why: SharedString,
}

/// The pages `result.json` says were not read.
fn unread_pages(result: &Value) -> Option<Check> {
    let numbers = result["unread_pages"].as_array().into_iter().flatten().filter_map(Value::as_u64);
    let pages: Vec<usize> = numbers.filter_map(|number| (number as usize).checked_sub(1)).collect();
    let first = *pages.first()?;
    let named = pages.into_iter().map(|page| (page, page)).collect::<PageSet>().to_spec(usize::MAX)?.replace(',', ", ");
    Some(Check {
        paragraph: None,
        page: Some(first),
        about: About::UnreadPages,
        why: format!("Trang {named} là ảnh và chưa được đọc chữ, nên vẫn là nội dung gốc.").into(),
    })
}

fn card(id: &'static str, title: &'static str, aside: Option<String>, cx: &App) -> impl ParentElement + IntoElement + use<> {
    let theme = cx.theme();
    let head = h_flex().justify_between().gap_2().text_sm().child(div().font_weight(FontWeight::SEMIBOLD).child(title));
    let head = head.children(aside.map(|aside| div().flex_none().text_xs().text_color(theme.muted_foreground).child(aside)));
    v_flex().id(id).test_support().flex_none().gap_2().p_3().rounded(theme.radius).bg(theme.popover).text_sm().child(head)
}

fn quiet(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_xs().text_color(cx.theme().muted_foreground).child(text.into())
}

fn duration(seconds: f64) -> String {
    duration_text(Duration::from_secs_f64(seconds.max(0.0)))
}

/// A number with what it counts under it.
fn figure(label: &'static str, value: String, cx: &App) -> Div {
    v_flex().flex_1().min_w_0().child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(value)).child(quiet(label, cx))
}

impl Reader {
    fn make_report(&mut self, cx: &App) {
        let Some(translation) = &self.document.translation else { return };
        let runs = Queue::global(cx).read(cx).runs().clone();
        let review = &self.report_tab.review;
        let is_same = |made: &Made| {
            Arc::ptr_eq(&made.result, &translation.result)
                && Arc::ptr_eq(&made.runs, &runs)
                && Arc::ptr_eq(&made.map, &self.map)
                && Arc::ptr_eq(&made.review, review)
        };
        if !self.report_tab.made.as_ref().is_some_and(is_same) {
            self.report_tab.made = Some(Made {
                report: Report::new(&translation.out_dir, &translation.result, &runs),
                rejected: reviewed(&self.map, review, ReviewStatus::Rejected),
                result: translation.result.clone(),
                map: self.map.clone(),
                review: review.clone(),
                runs,
            });
        }
    }

    fn checks(&self, rejected: &[Reviewed], unread: Option<Check>, cx: &App) -> Vec<Check> {
        let mut checks = Vec::new();
        if let Some(edits) = self.edits().map(|edits| edits.read(cx)) {
            let refused = edits.refused().into_iter().map(|(p, why)| (Some(p), why));
            checks.extend(refused.chain(edits.refused_elsewhere().map(|why| (None, why.clone()))).map(|(paragraph, why)| Check {
                paragraph: paragraph.map(|p| p.id.clone()),
                page: paragraph.map(|p| p.page),
                about: About::Edit,
                why: why.into(),
            }));
        }
        checks.extend(rejected.iter().map(|row| Check {
            paragraph: row.paragraph.as_ref().map(|p| p.id.clone()),
            page: row.paragraph.as_ref().map(|p| p.page),
            about: About::Review,
            why: row.reason.as_ref().map_or_else(|| "Giữ bản nháp của lượt dịch.".into(), |why| format!("Giữ bản nháp: {why}").into()),
        }));
        checks.extend(unread);
        checks.sort_by_key(|check| check.page.unwrap_or(usize::MAX));
        checks
    }

    pub(super) fn report_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.make_report(cx);
        let Some(made) = &self.report_tab.made else { return self.no_report(cx) };
        let report = &made.report;
        let cards = [
            Some(self.checks_card(&self.checks(&made.rejected, unread_pages(&made.result), cx), cx)),
            Some(cost_card(report, cx)),
            Some(passes_card(report, cx)),
            (!report.review_off).then(|| self.review_card(report, made.rejected.len(), cx)),
            report.sources.map(|sources| sources_card(sources, report.runs.len() > 1, cx)),
            self.details_card(report, cx),
        ];
        v_flex().id("report").test_support().flex_1().min_h_0().overflow_y_scroll().px_3().gap_2().children(cards.into_iter().flatten()).into_any_element()
    }

    fn no_report(&self, cx: &mut Context<Self>) -> AnyElement {
        let queue = Queue::global(cx).read(cx);
        let job = queue.jobs().all().iter().rfind(|job| job.order.pdf == self.path());
        let (text, button) = match job.map(|job| (job, &job.phase)) {
            Some((_, phase)) if phase.is_active() => ("Tài liệu đang được dịch. Số liệu hiện ở đây khi dịch xong.", None),
            Some((_, Phase::Waiting)) => ("Tài liệu đang chờ dịch trong hàng đợi.", None),
            Some((job, Phase::Failed(_) | Phase::Cancelled)) => {
                let id = job.id.clone();
                let again = Button::new("report-retry").icon(Icon::new(IconName::RotateCcw)).label("Thử lại");
                let again = again.on_click(move |_, _, cx| Queue::global(cx).update(cx, |queue, cx| queue.retry(&id, None, cx)));
                ("Lần dịch trước bị dừng giữa chừng nên chưa có đủ số liệu.", Some(again))
            }
            _ => {
                let start = Button::new("report-translate").icon(Icon::new(IconName::Languages)).label("Dịch…");
                let start = start.on_click(cx.listener(|_, _, _, cx| cx.emit(ReaderEvent::Translate(Want::Rest))));
                ("Dịch tài liệu để xem chỗ cần kiểm tra, các chỗ lượt soát đã sửa và chi phí.", Some(start))
            }
        };
        let text = div().text_sm().text_color(cx.theme().muted_foreground).child(text);
        v_flex().px_3().gap_3().items_start().child(text).children(button.map(|button| button.primary().small())).into_any_element()
    }

    fn checks_card(&self, checks: &[Check], cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if checks.is_empty() {
            return h_flex()
                .id("nothing-to-check")
                .test_support()
                .flex_none()
                .gap_2()
                .p_3()
                .rounded(theme.radius)
                .bg(theme.success.opacity(0.1))
                .text_sm()
                .child(Icon::new(IconName::CircleCheck).small().text_color(theme.success))
                .child("Không có gì cần kiểm tra.")
                .into_any_element();
        }
        let shown = if self.report_tab.all_checks { checks.len() } else { FIRST_CHECKS };
        let rows = checks.iter().take(shown).enumerate().map(|(i, check)| {
            let (title, icon, color) = match check.about {
                About::Edit => ("Chỗ sửa tay bị lõi từ chối", IconName::CircleAlert, theme.danger),
                About::Review => ("Lượt soát bị chốt chặn từ chối", IconName::TriangleAlert, theme.warning),
                About::UnreadPages => ("Có trang ảnh chưa được dịch", IconName::TriangleAlert, theme.warning),
            };
            let place: SharedString = check.page.map_or_else(|| "—".into(), |page| format!("Tr. {}", page + 1).into());
            let (paragraph, page, about) = (check.paragraph.clone(), check.page, check.about);
            h_flex()
                .id(("check", i))
                .test_support()
                .role(Role::Button)
                .aria_label(format!("{title}, {place}: {}", check.why))
                .items_start()
                .gap_2()
                .mx_neg_1p5()
                .p_1p5()
                .rounded(theme.radius)
                .child(Icon::new(icon).small().text_color(color).mt_0p5())
                .child(v_flex().flex_1().min_w_0().child(title).child(quiet(check.why.clone(), cx)))
                .child(quiet(place, cx).flex_none().font_weight(FontWeight::SEMIBOLD))
                .when_some(page.filter(|_| about == About::UnreadPages), |row, page| {
                    row.cursor_pointer().hover(|row| row.bg(theme.sidebar_accent)).on_click(cx.listener(move |this, _, _, cx| {
                        this.panel.went(cx);
                        this.go_to_page(page, cx);
                    }))
                })
                .when_some(paragraph, |row, id| {
                    row.cursor_pointer().hover(|row| row.bg(theme.sidebar_accent)).on_click(cx.listener(move |this, _, window, cx| {
                        this.panel.went(cx);
                        // An edit has its reason and its buttons on the card.
                        if about == About::Edit { this.show_paragraph(&id, window, cx) } else { this.go_to_paragraph(&id, cx) }
                    }))
                })
        });
        let rows: Vec<_> = rows.collect();
        let more = (checks.len() > shown).then(|| {
            Button::new("all-checks").ghost().xsmall().label(format!("Xem cả {} mục", checks.len())).on_click(cx.listener(|this, _, _, cx| {
                this.report_tab.all_checks = true;
                cx.notify();
            }))
        });
        let head = h_flex().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).child("Cần kiểm tra")).child(ui::badge(Tag::warning().outline()).child(checks.len().to_string()));
        v_flex()
            .id("checks")
            .test_support()
            .flex_none()
            .gap_1()
            .p_3()
            .rounded(theme.radius)
            .bg(theme.popover)
            .text_sm()
            .child(head)
            .children(rows)
            .children(more.map(|more| h_flex().child(more)))
            .into_any_element()
    }

    /// How much the review had to change.
    fn review_card(&self, report: &Report, rejected: usize, cx: &mut Context<Self>) -> AnyElement {
        let share = report.reviewed.map(|(reviewed, changed)| if reviewed > 0 { changed as f64 / reviewed as f64 } else { 0.0 });
        let theme = cx.theme();
        let content = match report.reviewed {
            None => quiet("Bản dịch này không ghi số đoạn lượt soát đã soát.", cx),
            Some((reviewed, changed)) => v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .items_baseline()
                        .gap_1p5()
                        .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(count(changed)))
                        .child(div().text_color(theme.muted_foreground).child(format!("trên {} đoạn đã soát", count(reviewed)))),
                )
                .child(
                    div()
                        .h(px(8.0))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(theme.muted)
                        .child(div().h_full().rounded_full().w(relative(share.unwrap_or(0.0) as f32)).bg(pass_colors(cx)[2])),
                )
                .when(rejected > 0, |body| body.child(quiet(format!("{} đoạn bị chốt chặn từ chối, giữ bản nháp.", count(rejected as u64)), cx))),
        };
        let look = Button::new("open-review").outline().small().label("Xem các chỗ sửa").on_click(cx.listener(|this, _, window, cx| {
            let (reader, map, review) = (cx.entity(), this.map.clone(), this.report_tab.review.clone());
            window.defer(cx, move |window, cx| review_dialog::open(reader, &map, &review, window, cx));
        }));
        card("review-card", "Lượt soát đã sửa", share.map(percent), cx).child(content).child(h_flex().child(look)).into_any_element()
    }

    /// The time of each step, and every run.
    fn details_card(&self, report: &Report, cx: &mut Context<Self>) -> Option<AnyElement> {
        let several = report.runs.len() > 1;
        if report.steps.is_empty() && !several {
            return None;
        }
        let open = self.report_tab.details;
        let toggle = Button::new("report-details")
            .ghost()
            .small()
            .icon(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }))
            .label(if several { "Từng bước và từng lần chạy" } else { "Thời gian từng bước" })
            .on_click(cx.listener(|this, _, _, cx| {
                this.report_tab.details ^= true;
                cx.notify();
            }));
        let steps = report.steps.iter().map(|(label, seconds)| {
            h_flex().justify_between().gap_3().child(div().text_color(cx.theme().muted_foreground).child(*label)).child(duration(*seconds))
        });
        let runs = report.runs.iter().filter(|_| several).map(|run| run_row(run, cx));
        let theme = cx.theme();
        let content = v_flex().id("report-steps").test_support().px_2().pt_2().gap_3().text_sm().child(v_flex().gap_1().children(steps)).children(runs);
        let card = Collapsible::new().open(open).flex_none().p_1().rounded(theme.radius).bg(theme.popover).child(h_flex().child(toggle));
        Some(card.content(content).into_any_element())
    }
}

fn run_row(run: &RunRecord, cx: &App) -> Div {
    let kind = match run.kind {
        RunKind::Translate => "Dịch",
        RunKind::Append => "Dịch thêm",
        RunKind::Rebuild => "Dựng lại",
    };
    let pages = if run.pages.is_empty() { String::new() } else { format!(" trang {}", run.pages) };
    let ended = match run.status {
        RunStatus::Ok => None,
        RunStatus::Error => Some(" · bị lỗi"),
        RunStatus::Cancelled => Some(" · đã hủy"),
    };
    let price = match run.cost_usd {
        Some(usd) => usd_text(usd),
        None if run.billing == Some(RunRecordBilling::Plan) => "theo gói".into(),
        None => "chưa rõ giá".into(),
    };
    v_flex()
        .child(
            h_flex()
                .justify_between()
                .gap_3()
                .child(h_flex().min_w_0().child(format!("{kind}{pages}")).children(ended.map(|ended| div().text_color(cx.theme().warning).child(ended))))
                .child(div().flex_none().child(price)),
        )
        .child(h_flex().justify_between().gap_3().child(quiet(time_text(&run.finished_at), cx)).children(wall_seconds(run).map(|s| quiet(duration(s), cx))))
}

/// What the translation cost, how long it took, with which models, and when.
fn cost_card(report: &Report, cx: &App) -> AnyElement {
    let usd = report.usd();
    let on_plan = report.sum.is_plan_only();
    let plan = plan_of(report.model.as_deref()).map_or_else(|| "Theo gói".into(), |plan| format!("Theo gói {}", plan.name));
    let price = if on_plan { plan } else { usd.map_or_else(|| "Chưa rõ giá".into(), usd_text) };
    let notes = [
        on_plan.then(|| "Đã gồm trong gói, không tính tiền riêng.".into()),
        usd.map(|_| "Ước tính theo giá nhà cung cấp báo.".into()),
        (usd.is_none() && !on_plan).then(|| "Nhà cung cấp không báo giá.".into()),
        (usd.is_some() && report.sum.unpriced > 0).then(|| format!("{} lần chạy không biết giá, chưa cộng vào.", report.sum.unpriced)),
        (!on_plan && report.sum.by_plan > 0).then(|| format!("{} lần chạy dùng gói, không tính tiền.", report.sum.by_plan)),
    ];
    let notes: Vec<String> = notes.into_iter().flatten().collect();
    let tokens: u64 = report.passes.iter().map(|pass| pass.tokens()).sum();
    let runs = report.runs.len();
    let line = |icon: IconName, text: String| h_flex().items_start().gap_2().child(Icon::new(icon).xsmall().mt_0p5()).child(div().flex_1().min_w_0().child(text));
    let theme = cx.theme();
    card("cost-card", "Chi phí", (runs > 1).then(|| format!("{runs} lần chạy")), cx)
        .child(div().font_family(SERIF).text_2xl().font_weight(FontWeight::SEMIBOLD).child(price))
        .child(quiet(notes.join(" "), cx))
        .child(
            h_flex()
                .pt_2()
                .gap_3()
                .border_t_1()
                .border_color(theme.border)
                .child(figure("Thời gian chạy", report.seconds.map_or_else(|| "—".into(), duration), cx))
                .child(figure("Số token", if tokens > 0 { count(tokens) } else { "—".into() }, cx)),
        )
        .child(
            v_flex()
                .pt_2()
                .gap_1()
                .border_t_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .when(!report.models.is_empty(), |lines| lines.child(line(IconName::Cpu, report.models.join(", "))))
                .child(line(IconName::Calendar, time_text(&report.finished_at))),
        )
        .into_any_element()
}

/// The three passes: one bar for how they compare, then a line for each.
fn passes_card(report: &Report, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (shares, colors) = (report.shares(), pass_colors(cx));
    let ran = shares.iter().any(|share| *share > 0.0);
    let parts = shares.into_iter().zip(colors).filter(|(share, _)| *share > 0.0).map(|(share, color)| div().h_full().min_w(px(4.0)).w(relative(share as f32)).bg(color));
    let rows = PASSES.iter().zip(&report.passes).zip(colors).map(|(((id, label), pass), color)| {
        let ran = pass.calls > 0;
        let amount = match ran {
            false if *id == "review" && report.review_off => "đã tắt".into(),
            false => "bỏ qua".into(),
            true if report.by_money => usd_text(pass.usd),
            true => format!("{} token", count(pass.tokens())),
        };
        let mut facts = vec![format!("{} vào", count(pass.prompt_tokens)), format!("{} ra", count(pass.completion_tokens)), format!("{} lần gọi", count(pass.calls))];
        if !report.by_money && pass.usd > 0.0 {
            facts.push(usd_text(pass.usd));
        }
        h_flex()
            .items_start()
            .gap_2()
            .when(!ran, |row| row.text_color(theme.muted_foreground))
            .child(div().flex_none().mt_1().size(px(10.0)).rounded(px(3.0)).map(|dot| if ran { dot.bg(color) } else { dot.border_1().border_color(theme.border) }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(h_flex().justify_between().gap_2().child(*label).child(div().flex_none().child(amount)))
                    .when(ran, |row| row.child(quiet(facts.join(" · "), cx))),
            )
    });
    card("passes-card", "Các lượt dịch", ran.then(|| if report.by_money { "chia theo tiền" } else { "chia theo token" }.into()), cx)
        .when(ran, |card| card.child(h_flex().h(px(8.0)).gap(px(1.0)).rounded_full().overflow_hidden().children(parts)))
        .children(rows)
        .into_any_element()
}

/// Where the paragraphs of the last run came from.
fn sources_card(sources: [u64; 3], several: bool, cx: &App) -> AnyElement {
    let figures = ["AI dịch mới", "Dùng lại", "Sửa tay"].into_iter().zip(sources).map(|(label, n)| figure(label, count(n), cx));
    card("sources-card", "Nguồn đoạn dịch", several.then(|| "lần gần nhất".into()), cx).child(h_flex().gap_2().children(figures)).into_any_element()
}
