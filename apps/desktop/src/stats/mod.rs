//! The Statistics screen: what translating cost, by month, by pass and by document, and how the models compare.

pub mod runs;

use std::sync::Arc;

use desktop_core::sidecar_files::DocRun;
use gpui_kit::assets::IconName;
use gpui_kit::component::chart::BarChart;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::table::{Table, TableBody, TableCell, TableHead, TableHeader, TableRow};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, EventEmitter, FontWeight, Hsla, Role, SharedString, Subscription, TestSupportExt as _, Window, div, px, relative};

use crate::library::Library;
use crate::library::model::file_name;
use crate::library::screen::empty;
use crate::models::catalog::short_model;
use crate::queue::Queue;
use crate::shell::{library_title, page_header, page_margin};
use crate::theme::{MONO, SERIF};
use crate::ui::{self, Button};
use runs::{Month, ModelRow, PASSES, Pass, Range, View, by_document, by_model, percent, small_money, usd, without_runs};

const RANGES: [(Range, &str); 3] = [(Range::Months(3), "3 tháng"), (Range::Months(6), "6 tháng"), (Range::All, "Tất cả")];
const BY_PLAN: &str = "theo gói";
/// A narrower window puts the bar of a document under its name.
const WIDE: f32 = 760.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatsEvent {
    PickPdf,
}

pub struct StatsScreen {
    range: Range,
    /// The numbers behind the chart are shown.
    table: bool,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<StatsEvent> for StatsScreen {}

/// One colour for each pass, the same wherever passes are drawn.
pub fn pass_colors(cx: &App) -> [Hsla; 3] {
    [cx.theme().chart_4, cx.theme().chart_2, cx.theme().chart_1]
}

fn number(text: impl Into<SharedString>) -> gpui_kit::Div {
    div().flex_none().font_family(MONO).child(text.into())
}

fn quiet(text: impl Into<SharedString>, cx: &App) -> gpui_kit::Div {
    div().text_sm().text_color(cx.theme().muted_foreground).child(text.into())
}

fn section(title: &'static str, hint: String, cx: &App) -> gpui_kit::Div {
    let title = div().font_family(SERIF).text_2xl().font_weight(FontWeight::SEMIBOLD).child(title);
    v_flex().gap_4().child(v_flex().gap_1().child(title).child(quiet(hint, cx)))
}

fn metric(id: &'static str, label: &'static str, value: String, unit: Option<String>, window: &Window, cx: &App) -> impl IntoElement {
    let size = (f32::from(window.viewport_size().width) * 0.044).clamp(34.0, 60.0);
    let name = format!("{label}: {value} {}", unit.as_deref().unwrap_or_default());
    v_flex()
        .id(id)
        .test_support()
        .role(Role::Status)
        .aria_label(name.trim_end().to_owned())
        .gap_1()
        .child(quiet(label, cx))
        .child(
            h_flex()
                .items_baseline()
                .gap_1p5()
                .child(div().font_family(SERIF).text_size(px(size)).line_height(px(size * 1.25)).font_weight(FontWeight::SEMIBOLD).child(value))
                .children(unit.map(|unit| quiet(unit, cx).font_family(SERIF).text_size(px(size * 0.38)).line_height(px(size * 0.7)))),
        )
}

impl StatsScreen {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let queue = Queue::global(cx);
        queue.update(cx, |queue, cx| queue.read_runs(cx));
        let subscriptions = [cx.observe(&queue, |_, _, cx| cx.notify()), cx.observe(&Library::global(cx), |_, _, cx| cx.notify())];
        Self { range: Range::Months(6), table: false, _subscriptions: subscriptions }
    }

    fn total(&self, view: &View, missing: usize, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let total = &view.total;
        let (cost, unit) = if total.is_plan_only() { (BY_PLAN.into(), None) } else { (runs::money(total.usd), Some("USD".into())) };
        let (page, page_unit) = match total.usd_per_page() {
            Some(usd) => (small_money(usd), Some("USD".into())),
            None => (if total.by_plan > 0 { BY_PLAN } else { "—" }.into(), None),
        };
        let top = view.months.iter().filter(|(_, sum)| sum.usd > 0.0).max_by(|(_, a), (_, b)| a.usd.total_cmp(&b.usd));
        let top = top.map(|(month, sum)| {
            let month = if month.year() == view.now.year() { format!("Tháng {}", month.number()) } else { month.long() };
            format!("tốn nhiều nhất: {month} ({})", usd(sum.usd))
        });
        let about = [
            Some(view.span()),
            (total.failed > 0).then(|| format!("gồm {} lần lỗi hoặc bị hủy", total.failed)),
            (total.unpriced > 0).then(|| format!("{} lần không biết giá", total.unpriced)),
            (total.by_plan > 0).then(|| format!("{} lần dùng gói, không tính tiền", total.by_plan)),
            top,
        ];
        let missing = (missing > 0).then(|| quiet(format!("{missing} bài không đủ số liệu (dịch trước khi app ghi sổ lần chạy, hoặc sổ không đọc được)."), cx));
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_x(px(72.0))
                    .gap_y_4()
                    .child(metric("total-cost", "Tổng chi phí", cost, unit, window, cx))
                    .child(metric("total-pages", "Số trang đã dịch", total.pages.to_string(), Some(format!("trang, {} bài", total.documents)), window, cx))
                    .child(metric("page-cost", "Trung bình mỗi trang", page, page_unit, window, cx)),
            )
            .child(quiet(about.into_iter().flatten().collect::<Vec<_>>().join(" · "), cx))
            .children(missing.map(|text| text.id("missing-runs").test_support()))
    }

    fn months(&self, view: &View, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let only = view.only.map(|months| format!(" Mới có {months} tháng dữ liệu, ít hơn khoảng đã chọn.")).unwrap_or_default();
        let hint = format!("{}{only} Rê chuột vào biểu đồ để xem số trang.", view.hint());
        let most = view.months.iter().map(|(_, sum)| sum.usd).fold(0.0, f64::max);
        let now = view.now;
        let bar = cx.theme().chart_1;
        let chart = BarChart::new(view.months.iter().map(|(month, sum)| (*month, sum.usd, sum.pages)).collect::<Vec<_>>())
            .id("cost-by-month")
            .accessibility_label(format!("Chi phí dịch theo tháng, {}", view.span()))
            .appear_key(format!("{:?}", self.range))
            .band(move |(month, ..)| month.short(now))
            .value(|(_, usd, _)| *usd)
            .fill(move |_, _, _, _| bar)
            .corner_radii(gpui_kit::Corners { top_left: px(4.0), top_right: px(4.0), ..Default::default() })
            .value_axis(true)
            .value_tick_format(|usd| if usd == 0.0 { "0".into() } else { runs::money(usd) })
            .label(move |(month, usd, _)| if *month == now || (*usd > 0.0 && *usd == most) { runs::money(*usd) } else { String::new() })
            .name("Chi phí")
            .tooltip_title(|(month, _, pages)| format!("{} · {pages} trang", month.long()).into())
            .tooltip_value(|(_, cost, _), _| usd(*cost).into());
        let head = ["Tháng", "Chi phí", "Số trang", "Số bài", "Mỗi trang"];
        let cell = |i: usize, text: String| TableCell::new().when(i > 0, |cell| cell.text_right().font_family(MONO)).child(text);
        let rows = view.months.iter().map(|(month, sum)| {
            let cost = if sum.usd == 0.0 && sum.by_plan > 0 { BY_PLAN.into() } else { usd(sum.usd) };
            let page = sum.usd_per_page().map_or("—".into(), |usd| format!("{} USD", small_money(usd)));
            let cells = [month.long(), cost, sum.pages.to_string(), sum.documents.to_string(), page];
            TableRow::new().children(cells.into_iter().enumerate().map(|(i, text)| cell(i, text)))
        });
        let table = Table::new()
            .child(TableHeader::new().child(TableRow::new().children(head.into_iter().enumerate().map(|(i, text)| TableHead::new().when(i > 0, |head| head.text_right()).child(text)))))
            .child(TableBody::new().children(rows));
        let icon = if self.table { IconName::ChevronUp } else { IconName::ChevronDown };
        let toggle = Button::new("month-table").ghost().small().label("Xem bảng số").icon(Icon::new(icon)).on_click(cx.listener(|this, _, _, cx| {
            this.table = !this.table;
            cx.notify();
        }));
        section("Chi phí theo tháng", hint, cx)
            .child(div().h(px(240.0)).w_full().child(chart))
            .child(Collapsible::new().open(self.table).child(h_flex().child(toggle)).content(table))
    }

    fn by_pass(&self, view: &View, cx: &App) -> impl IntoElement + use<> {
        let colors = pass_colors(cx);
        let total: f64 = view.passes.iter().map(|pass| pass.usd).sum();
        let hint = format!("{} · tổng {}", view.span(), usd(total));
        let bar = if total > 0.0 {
            let parts = view.passes.iter().zip(colors).filter(|(pass, _)| pass.usd > 0.0).map(|(pass, color)| div().h_full().w(relative((pass.usd / total) as f32)).bg(color));
            h_flex().w_full().h(px(32.0)).gap(px(1.0)).rounded(px(4.0)).overflow_hidden().children(parts).into_any_element()
        } else if view.passes.iter().any(|pass| pass.by_plan > 0) {
            quiet("Các lần trong khoảng này dùng gói, không tính tiền.", cx).into_any_element()
        } else {
            quiet("Chưa có chi phí nào trong khoảng này.", cx).into_any_element()
        };
        let rows = PASSES.iter().zip(&view.passes).zip(colors).map(|(((id, label), pass), color)| {
            let cost = if pass.usd == 0.0 && pass.by_plan > 0 { BY_PLAN.into() } else { usd(pass.usd) };
            let share = if total > 0.0 { percent(pass.usd / total) } else { "—".into() };
            h_flex()
                .id(*id)
                .test_support()
                .role(Role::ListItem)
                .aria_label(format!("{label}: {cost}, {share}"))
                .gap_3()
                .text_sm()
                .child(div().size(px(10.0)).rounded(px(3.0)).bg(color))
                .child(div().flex_1().child(*label))
                .child(number(cost))
                .child(number(share).w(px(56.0)).text_right().text_color(cx.theme().muted_foreground))
        });
        let unpriced: usize = view.passes.iter().map(|pass| pass.unpriced).sum();
        let review = view.passes[2].usd;
        section("Tiền đi vào đâu", hint, cx)
            .child(bar)
            .child(v_flex().gap_2().children(rows))
            .children((unpriced > 0).then(|| quiet(format!("{unpriced} lượt không biết giá nên chưa được cộng vào."), cx)))
            .children((review > 0.0).then(|| {
                let text = format!(
                    "Lượt soát chiếm {} chi phí. Tắt lượt soát sẽ tiết kiệm khoảng {} trong khoảng này, nhưng các lỗi thuật ngữ và câu tối nghĩa sẽ không được sửa.",
                    percent(review / total),
                    usd(review)
                );
                quiet(text, cx)
            }))
    }

    fn models(&self, rows: &[ModelRow], cx: &App) -> impl IntoElement + use<> {
        type Metric = (&'static str, fn(&ModelRow) -> Option<f64>, fn(f64) -> String);
        let metrics: [Metric; 3] = [
            ("Chi phí mỗi trang", |row| row.sum.usd_per_page(), |usd| format!("{} USD", small_money(usd))),
            ("Thời gian mỗi trang", |row| row.seconds_per_page, |seconds| format!("{} giây", seconds.round())),
            ("Đoạn phải sửa khi soát", |row| row.sum.changed_share(), percent),
        ];
        let theme = cx.theme();
        let colors = [theme.chart_1, theme.chart_2, theme.chart_3, theme.chart_4, theme.chart_5];
        let blocks = metrics.into_iter().enumerate().map(|(m, (title, value, text))| {
            let values: Vec<f64> = rows.iter().filter_map(value).collect();
            let most = values.iter().copied().fold(0.0, f64::max);
            let least = (values.len() > 1).then(|| values.iter().copied().fold(f64::INFINITY, f64::min));
            let rows = rows.iter().enumerate().map(|(i, row)| {
                let own = value(row);
                let shown = match own {
                    Some(own) => number(text(own)),
                    None => quiet(if m == 0 && row.sum.by_plan > 0 { BY_PLAN } else { "chưa có số" }, cx).flex_none(),
                };
                let share = own.filter(|_| most > 0.0).map_or(0.0, |own| own / most);
                let name = row.model.as_deref().map_or("Không rõ model", short_model);
                let full = row.model.clone().unwrap_or_else(|| "Không rõ model".into());
                v_flex()
                    .id(("model-row", m * rows.len() + i))
                    .test_support()
                    .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                    .gap_1()
                    .child(div().truncate().text_sm().font_weight(FontWeight::MEDIUM).child(name.to_owned()))
                    .child(quiet(format!("{} bài · {} trang", row.sum.documents, row.sum.pages), cx).text_xs())
                    .child(
                        h_flex()
                            .gap_3()
                            .text_sm()
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(8.0))
                                    .rounded_full()
                                    .bg(theme.muted)
                                    .child(div().h_full().rounded_full().w(relative(share as f32)).bg(colors[i % colors.len()])),
                            )
                            .child(shown)
                            .children((own.is_some() && own == least).then(|| ui::badge(Tag::secondary()).child("thấp nhất"))),
                    )
            });
            v_flex().flex_1().min_w(px(256.0)).gap_3().child(quiet(title, cx).font_weight(FontWeight::MEDIUM)).children(rows)
        });
        section("So sánh model", "Tính trên mọi lần dịch. Thấp hơn là tốt hơn ở cả ba chỉ số.".into(), cx)
            .child(h_flex().flex_wrap().items_start().gap_x(px(48.0)).gap_y_6().children(blocks))
            .child(quiet("Tỉ lệ đoạn phải sửa thấp nghĩa là bản dịch nháp tốt hơn. Thời gian tính từ lúc bắt đầu tới lúc xong của các lần dịch thành công.", cx))
    }

    fn documents(&self, runs: &[DocRun], wide: bool, cx: &App) -> impl IntoElement + use<> {
        let rows = by_document(runs);
        let most = rows.iter().map(|row| row.sum.usd).fold(0.0, f64::max);
        let colors = pass_colors(cx);
        let library = Library::global(cx).read(cx);
        let price = |usd: f64| format!("{} USD", small_money(usd));
        let rows = rows.iter().enumerate().map(|(i, row)| {
            let title = library.get(&row.pdf).map_or_else(|| file_name(&row.pdf), |view| library_title(&view.entry));
            let cost = match &row.sum {
                sum if sum.usd == 0.0 && sum.by_plan > 0 => BY_PLAN.into(),
                sum if sum.usd == 0.0 && sum.unpriced > 0 => "không biết giá".into(),
                sum => price(sum.usd),
            };
            let detail = |pass: &Pass, label: &str| format!("{label}: {}", price(pass.usd));
            let details: Vec<String> = PASSES.iter().zip(&row.passes).map(|((_, label), pass)| detail(pass, label)).collect();
            let details: SharedString = details.join(" · ").into();
            let parts = row.passes.iter().zip(colors).filter(|(pass, _)| pass.usd > 0.0 && most > 0.0).map(|(pass, color)| div().h_full().rounded(px(2.0)).w(relative((pass.usd / most) as f32)).bg(color));
            let bar = h_flex()
                .id(("cost-bar", i))
                .role(Role::Image)
                .aria_label(details.clone())
                .tooltip(move |window, cx| Tooltip::new(details.clone()).build(window, cx))
                .h(px(12.0))
                .gap(px(1.0))
                .children(parts);
            let name = div().line_clamp(2).child(title.clone());
            let line = h_flex().gap_4();
            let line = if wide {
                line.child(name.w(px(288.0))).child(bar.flex_1()).child(number(cost.clone()).min_w(px(96.0)).text_right()).into_any_element()
            } else {
                v_flex().gap_1().child(line.justify_between().child(name.flex_1().min_w_0()).child(number(cost.clone()))).child(bar.w_full()).into_any_element()
            };
            div().id(("document-cost", i)).test_support().role(Role::ListItem).aria_label(format!("{title}: {cost}")).text_sm().child(line)
        });
        section("Từng bài trong thư viện", "Toàn bộ lịch sử dịch.".into(), cx).child(v_flex().id("document-costs").role(Role::List).aria_label("Chi phí từng bài").gap_3().children(rows))
    }
}

impl Render for StatsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = window.viewport_size().width.as_f32() > WIDE;
        let queue = Queue::global(cx);
        let stats = queue.read(cx);
        let (runs, is_read, skipped): (Arc<Vec<DocRun>>, _, _) = (stats.runs().clone(), stats.has_read_runs(), stats.unread_logs());
        let page = v_flex().id("stats").size_full().overflow_y_scroll();
        let content = v_flex().w_full().max_w(px(1200.0)).mx_auto().px(page_margin(window)).pt_5().pb(px(48.0)).gap(px(40.0));
        if !is_read {
            let blocks = (0..3).map(|_| Skeleton::new().h(px(96.0)).flex_1());
            return page.child(page_header("Thống kê", window)).child(content.child(h_flex().gap_6().children(blocks)));
        }
        if runs.is_empty() {
            let why = "Số liệu chi phí, số trang và so sánh model hiện ở đây sau lần dịch đầu tiên.";
            let open = Button::new("stats-open").primary().icon(Icon::new(IconName::Plus)).label("Mở PDF").on_click(cx.listener(|_, _, _, cx| cx.emit(StatsEvent::PickPdf)));
            return page.child(page_header("Thống kê", window)).child(empty("stats-empty", "Chưa có lần dịch nào", why.into(), open, cx));
        }
        let view = View::new(&runs, self.range, Month::of(chrono::Local::now().date_naive()));
        let missing = without_runs(&runs, Library::global(cx).read(cx).entries()) + skipped;
        let picker = ui::segmented("stats-range", cx)
            .accessibility_label("Khoảng thời gian")
            .children(RANGES.map(|(range, label)| ui::segment(label, None, range == self.range, cx)))
            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                if let Some(i) = checked.iter().position(|on| *on) {
                    this.range = RANGES[i].0;
                    cx.notify();
                }
            }));
        page.child(page_header("Thống kê", window).child(h_flex().child(picker))).child(
            content
                .child(self.total(&view, missing, window, cx))
                .child(self.months(&view, cx))
                .child(self.by_pass(&view, cx))
                .child(self.models(&by_model(&runs), cx))
                .child(self.documents(&runs, wide, cx)),
        )
    }
}
