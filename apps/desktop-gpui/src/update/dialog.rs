//! What is seen of an update: the dialog, the button that leads to it, the line in the settings and the messages.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::link::Link;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, FontWeight, SharedString, Subscription, TestSupportExt as _, Window, div, px};

use super::package::Release;
use super::words::{self, RELEASES, megabytes, parts, percent, plain};
use super::{News, Stage, Step, Updates};
use crate::safe_markdown::safe_markdown;
use crate::toasts::{self, Message};

/// The messages about updates: a newer one takes the place of the one before.
const SCOPE: &str = "app-update";

struct UpdateView {
    updates: Entity<Updates>,
    /// All of the notes, and not only the short part.
    full: bool,
    /// The error as it came.
    details: bool,
    _changes: Subscription,
}

fn updates(cx: &App) -> &Updates {
    cx.global::<super::GlobalUpdates>().0.read(cx)
}

fn change(cx: &mut App, f: impl FnOnce(&mut Updates, &mut Context<Updates>)) {
    Updates::global(cx).update(cx, f);
}

/// Opens the dialog and looks for a new version.
pub fn check(window: &mut Window, cx: &mut App) {
    open(window, cx);
    change(cx, |updates, cx| updates.look(false, cx));
}

pub fn open(window: &mut Window, cx: &mut App) {
    if updates(cx).watched {
        return;
    }
    toasts::close_scope(SCOPE, window, cx);
    let updates = Updates::global(cx);
    updates.update(cx, |updates, _| updates.watched = true);
    let view = cx.new(|cx| UpdateView { _changes: cx.observe(&updates, |_, _, cx| cx.notify()), updates, full: false, details: false });
    window.open_dialog(cx, move |dialog, _, cx| {
        // It is about to go away with the app.
        let locked = matches!(self::updates(cx).stage, Stage::Installing(_));
        dialog
            .title(title(&self::updates(cx).stage))
            .w(px(480.0))
            .close_button(!locked)
            .keyboard(!locked)
            .overlay_closable(!locked)
            .on_close(|_, _, cx| left(cx))
            // Enter does not press anything here.
            .on_ok(|_, _, _| false)
            .child(view.clone())
            .when_some(footer(cx), |dialog, footer| dialog.footer(footer))
    });
}

fn left(cx: &mut App) {
    change(cx, |updates, _| updates.watched = false);
}

fn title(stage: &Stage) -> SharedString {
    match stage {
        Stage::Idle | Stage::Looking => "Đang kiểm tra cập nhật…".into(),
        Stage::UpToDate => "Đã là bản mới nhất".into(),
        Stage::Unsupported(_) => "Không tự cập nhật được".into(),
        Stage::Available(release) => format!("Có bản mới {}", release.version).into(),
        Stage::Downloading { release, .. } => format!("Đang tải bản {}", release.version).into(),
        Stage::Ready(release) => format!("Bản {} đã sẵn sàng", release.version).into(),
        Stage::Installing(release) => format!("Đang cài bản {}", release.version).into(),
        Stage::Failed { step, .. } => failed(*step).into(),
    }
}

fn failed(step: Step) -> &'static str {
    if step == Step::Look { "Không kiểm tra được cập nhật" } else { "Không cập nhật được" }
}

fn footer(cx: &App) -> Option<DialogFooter> {
    let updates = updates(cx);
    let close = |label: &'static str| {
        Button::new("close-update").outline().label(label).on_click(|_, window, cx| {
            left(cx);
            window.close_dialog(cx);
        })
    };
    let footer = DialogFooter::new();
    Some(match &updates.stage {
        Stage::Idle | Stage::Looking | Stage::UpToDate | Stage::Unsupported(_) => footer.child(close("Đóng")),
        Stage::Available(_) => footer
            .child(close("Để sau"))
            .child(Button::new("download-update").primary().label("Tải bản mới").on_click(|_, _, cx| change(cx, Updates::download))),
        Stage::Downloading { .. } => footer.child(close("Đóng, tải tiếp ở nền")),
        Stage::Ready(_) => footer.child(close("Để sau")).child(
            Button::new("install-update")
                .primary()
                .label("Khởi động lại để cập nhật")
                .disabled(updates.is_busy(cx))
                .on_click(|_, _, cx| change(cx, Updates::restart)),
        ),
        Stage::Installing(_) => return None,
        Stage::Failed { step, .. } => {
            let blocked = *step == Step::Install && updates.is_busy(cx);
            let again = Button::new("retry-update").primary().label("Thử lại").disabled(blocked);
            footer.child(close("Đóng")).child(again.on_click(|_, _, cx| change(cx, Updates::retry)))
        }
    })
}

fn by_hand() -> Link {
    Link::new("releases").href(RELEASES).child("Tải thủ công ở trang Releases")
}

/// In the order of the day, in the time zone of the machine.
fn day(date: &str) -> Option<String> {
    let date = chrono::DateTime::parse_from_rfc3339(date).ok()?;
    Some(date.with_timezone(&chrono::Local).format("%d/%m/%Y").to_string())
}

const BUSY: &str = "App đang dịch. Dịch xong app sẽ nhắc bạn khởi động lại.";

/// What a new version brings. With `toggle` only the short part is there until it is asked for the rest.
fn notes(text: &str, full: bool, toggle: Option<Button>, cx: &App) -> impl IntoElement + use<> {
    let (short, more) = parts(text);
    let shown = if let (true, Some(more)) = (full, more) { format!("{short}\n\n{more}") } else { short.to_owned() };
    let theme = cx.theme();
    v_flex()
        .gap_2()
        .child(
            div()
                .id("release-notes")
                .test_support()
                .max_h(px(260.0))
                .overflow_y_scroll()
                .p_3()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted.opacity(0.4))
                .child(safe_markdown("release-notes-text", shown)),
        )
        .children(toggle.filter(|_| more.is_some()).map(|toggle| h_flex().child(toggle.ghost().xsmall().label(if full { "Thu gọn" } else { "Xem đầy đủ" }))))
}

impl UpdateView {
    fn notes(&self, release: &Release, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let text = release.notes.as_ref()?;
        let toggle = Button::new("more-notes").on_click(cx.listener(|this, _, _, cx| {
            this.full = !this.full;
            cx.notify();
        }));
        Some(notes(text, self.full, Some(toggle), cx))
    }
}

impl Render for UpdateView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let updates = self.updates.read(cx);
        let (stage, password, busy, current) = (updates.stage.clone(), updates.needs_password(), updates.is_busy(cx), updates.current.to_string());
        let quiet = cx.theme().muted_foreground;
        let body = v_flex().id("update").test_support().gap_3().text_sm();
        let line = |text: String| div().text_color(quiet).child(text);
        match stage {
            Stage::Idle | Stage::Looking => body.child(h_flex().gap_2().child(Spinner::new().small()).child(line("Đang hỏi máy chủ cập nhật…".into()))),
            Stage::UpToDate => body.child(line(format!("Bạn đang dùng bản {current}."))),
            Stage::Unsupported(why) => body.child(line(why.into())).child(by_hand()),
            Stage::Available(release) => {
                let mut about = format!("Bạn đang dùng {current}.");
                if let Some(day) = release.date.as_deref().and_then(day) {
                    about += &format!(" Phát hành {day}.");
                }
                if let Some(size) = release.size {
                    about += &format!(" Cần tải {}.", megabytes(size));
                }
                body.child(line(about)).children(self.notes(&release, cx))
            }
            Stage::Downloading { done, total, .. } => {
                let bar = Progress::new("update-progress").accessibility_label("Tiến độ tải bản mới");
                let (bar, text) = match percent(done, total) {
                    Some(percent) => (bar.value(percent as f32), format!("{percent}% · {} / {}", megabytes(done), megabytes(total.unwrap_or_default()))),
                    None => (bar.loading(true), megabytes(done)),
                };
                body.child(line("Bạn cứ đóng hộp thoại và dùng app bình thường. Tải xong app sẽ báo.".into())).child(bar).child(div().text_xs().text_color(quiet).child(text))
            }
            Stage::Ready(release) => {
                let about = match (busy, password) {
                    (true, _) => BUSY,
                    (_, true) => "Máy sẽ hỏi mật khẩu quản trị để cài. Cài xong app đóng rồi mở lại đúng tài liệu bạn đang đọc.",
                    _ => "App sẽ đóng, cài bản mới rồi mở lại đúng tài liệu bạn đang đọc.",
                };
                body.child(line(about.into())).children(self.notes(&release, cx))
            }
            Stage::Installing(_) => {
                let about = if password {
                    "Hãy nhập mật khẩu quản trị vào hộp máy đang hỏi. Cài xong app tự mở lại."
                } else {
                    "App sẽ tự mở lại, có thể mất vài phút."
                };
                body.child(h_flex().gap_2().child(Spinner::new().small()).child(line(about.into())))
            }
            Stage::Failed { step, why, .. } => {
                let toggle = Button::new("update-error-details").ghost().xsmall().label("Chi tiết lỗi").on_click(cx.listener(|this, _, _, cx| {
                    this.details = !this.details;
                    cx.notify();
                }));
                body.child(div().id("update-failed").test_support().child(Alert::error("why", plain(&why))))
                    .when(step == Step::Install && busy, |body| body.child(line(BUSY.into())))
                    .child(by_hand())
                    .child(
                        Collapsible::new()
                            .open(self.details)
                            .child(h_flex().child(toggle))
                            .content(div().pt_1().text_xs().text_color(quiet).child(why)),
                    )
            }
        }
    }
}

fn whats_new(version: &str, text: &str, window: &mut Window, cx: &mut App) {
    let (title, text) = (format!("Có gì mới trong bản {version}"), SharedString::from(text.to_owned()));
    let full = cx.new(|_| false);
    window.open_dialog(cx, move |dialog, _, cx| {
        let flip = full.clone();
        let toggle = Button::new("more-notes").on_click(move |_, window, cx| {
            flip.update(cx, |full, _| *full = !*full);
            window.refresh();
        });
        dialog
            .title(title.clone())
            .w(px(480.0))
            .child(div().text_sm().child(notes(&text, *full.read(cx), Some(toggle), cx)))
            .footer(DialogFooter::new().child(Button::new("close-news").outline().label("Đóng").on_click(|_, window, cx| window.close_dialog(cx))))
    });
}

/// Tells what happened while the dialog was closed.
pub fn tell(news: &News, window: &mut Window, cx: &mut App) {
    let message = match news {
        News::Show => return open(window, cx),
        News::Available(version) => Message::new(format!("Có bản mới {version}")).action("Xem", open),
        News::Ready(version) => Message::new("Khởi động lại app để dùng bản mới.")
            .title(format!("Đã tải xong bản {version}"))
            .stays()
            .action("Khởi động lại", |_, cx| change(cx, Updates::restart)),
        News::Failed(why) => Message::error(*why).title("Tải bản cập nhật không thành công").action("Xem", open),
        News::Updated { version, notes, .. } => {
            let message = Message::new(format!("Đã cập nhật lên {version}"));
            match notes.clone() {
                Some(notes) => {
                    let version = version.clone();
                    message.action("Có gì mới", move |window, cx| whats_new(&version, &notes, window, cx))
                }
                None => message,
            }
        }
        News::Incomplete { version, .. } => {
            Message::error("App vẫn là bản cũ, dữ liệu không đổi.").title(format!("Chưa cập nhật được lên {version}")).action("Thử lại", check)
        }
    };
    toasts::close_scope(SCOPE, window, cx);
    message.scope(SCOPE).show(window, cx);
}

/// Leads to the dialog while there is something about a new version; in a narrow place without its words.
pub fn button(words: bool, cx: &App) -> Option<Button> {
    let (label, icon): (SharedString, _) = match &updates(cx).stage {
        Stage::Available(_) => ("Có bản mới".into(), IconName::Download),
        Stage::Downloading { done, total, .. } => {
            let percent = percent(*done, *total);
            (percent.map_or_else(|| "Đang tải…".into(), |percent| format!("Đang tải {percent}%").into()), IconName::Download)
        }
        Stage::Ready(_) | Stage::Installing(_) => ("Khởi động lại để cập nhật".into(), IconName::RefreshCw),
        Stage::Failed { step: Step::Download | Step::Install, .. } => ("Cập nhật lỗi".into(), IconName::TriangleAlert),
        _ => return None,
    };
    let button = Button::new("app-update").outline().icon(Icon::new(icon)).accessibility_label(label.clone()).on_click(|_, window, cx| open(window, cx));
    Some(if words { button.label(label) } else { button.tooltip(label) })
}

/// The version and its button, in the settings.
pub fn settings_row(cx: &App) -> impl IntoElement + use<> {
    let updates = updates(cx);
    let result: Option<String> = match &updates.stage {
        Stage::Idle | Stage::Looking => None,
        Stage::UpToDate => Some("Đã là bản mới nhất.".into()),
        Stage::Unsupported(why) => Some((*why).into()),
        Stage::Available(release) => Some(format!("Có bản mới {}.", release.version)),
        Stage::Downloading { release, done, total } => {
            let percent = percent(*done, *total).map(|percent| format!(": {percent}%")).unwrap_or_default();
            Some(format!("Đang tải bản {}{percent}", release.version))
        }
        Stage::Ready(release) | Stage::Installing(release) => Some(format!("Bản {} đã tải xong, chờ khởi động lại.", release.version)),
        Stage::Failed { step, why, .. } => Some(format!("{}. {}", failed(*step), words::plain(why))),
    };
    let looking = updates.stage == Stage::Looking;
    let theme = cx.theme();
    h_flex()
        .id("version-row")
        .test_support()
        .px_3()
        .py_2p5()
        .gap_3()
        .border_b_1()
        .border_color(theme.border)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(format!("Phiên bản {}", updates.current)))
                .children(result.map(|result| div().text_xs().text_color(theme.muted_foreground).child(result))),
        )
        .child(if button(true, cx).is_some() {
            Button::new("show-update").outline().small().label("Xem").on_click(|_, window, cx| open(window, cx))
        } else {
            Button::new("check-update")
                .outline()
                .small()
                .label(if looking { "Đang kiểm tra…" } else { "Kiểm tra cập nhật" })
                .loading(looking)
                .on_click(|_, _, cx| change(cx, |updates, cx| updates.look(false, cx)))
        })
}
