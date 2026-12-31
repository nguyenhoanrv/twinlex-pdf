//! Signing in to an account: the dialog of a running sign-in, and an account with its button.

use std::sync::{Arc, LazyLock};

use desktop_core::accounts::FailureCode;
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::link::Link;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, FontWeight, Image, ImageFormat, SharedString, Subscription, Window, div, img, px};

use super::Load;
use super::accounts::{Accounts, SignIn};
use crate::theme::MONO;

static CLAUDE: LazyLock<Arc<Image>> = LazyLock::new(|| svg(include_bytes!("../../assets/logos/claude-logo.svg")));
static CHATGPT_BLACK: LazyLock<Arc<Image>> = LazyLock::new(|| svg(include_bytes!("../../assets/logos/chatgpt-logo-black.svg")));
static CHATGPT_WHITE: LazyLock<Arc<Image>> = LazyLock::new(|| svg(include_bytes!("../../assets/logos/chatgpt-logo-white.svg")));

fn svg(bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))
}

/// The logo of an account, for a dark or a light ground.
pub fn logo(id: &str, on_dark: bool, size: f32) -> Option<impl IntoElement + use<>> {
    let image = match id {
        "claude" => &CLAUDE,
        "chatgpt" if on_dark => &CHATGPT_WHITE,
        "chatgpt" => &CHATGPT_BLACK,
        _ => return None,
    };
    Some(img(LazyLock::force(image).clone()).size(px(size)).flex_none())
}

struct SignInView {
    accounts: Entity<Accounts>,
    address: Entity<InputState>,
    address_open: bool,
    /// The address was sent, or why not.
    sent: Option<Result<(), SharedString>>,
    _changes: Subscription,
}

/// Signs in to an account, in a dialog that leaves by itself when it is done.
pub fn open(id: &str, label: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    let label = label.into();
    let accounts = Accounts::global(cx);
    accounts.update(cx, |accounts, cx| accounts.start_sign_in(id, label.clone(), cx));
    let dialog = std::rc::Rc::new(std::cell::Cell::new(None));
    let view = cx.new(|cx| {
        let own = dialog.clone();
        let changes = cx.observe_in(&accounts, window, move |_: &mut SignInView, accounts, window, cx| {
            if accounts.read(cx).sign_in().is_none()
                && let Some(id) = own.take()
            {
                window.close_dialog_by_id(id, cx);
            }
            cx.notify();
        });
        SignInView { accounts, address: cx.new(|cx| InputState::new(window, cx)), address_open: false, sent: None, _changes: changes }
    });
    let id = window.open_dialog(cx, move |dialog, _, cx| {
        let failed = view.read(cx).shown(cx).is_some_and(|shown| shown.failure.is_some());
        let close = Button::new("close-sign-in").outline().label(if failed { "Đóng" } else { "Hủy" }).on_click(|_, window, cx| {
            Accounts::global(cx).update(cx, |accounts, cx| accounts.close_sign_in(cx));
            window.close_dialog(cx);
        });
        let again = failed.then(|| {
            Button::new("sign-in-again").primary().label("Thử lại").on_click(|_, _, cx| {
                Accounts::global(cx).update(cx, |accounts, cx| {
                    if let Some(shown) = accounts.sign_in().cloned() {
                        accounts.start_sign_in(&shown.id, shown.label, cx);
                    }
                });
            })
        });
        dialog
            .title(format!("Đăng nhập {label}"))
            .w(px(460.0))
            .overlay_closable(false)
            .on_close(|_, _, cx| Accounts::global(cx).update(cx, |accounts, cx| accounts.close_sign_in(cx)))
            .child(view.clone())
            .footer(DialogFooter::new().child(close).children(again))
    });
    dialog.set(Some(id));
}

fn failure_title(code: FailureCode) -> &'static str {
    match code {
        FailureCode::PortBusy => "Cổng đăng nhập đang bận",
        FailureCode::Timeout => "Hết giờ đăng nhập",
        FailureCode::Closed => "Không mở đăng nhập này",
        FailureCode::UnknownAccount => "Không có tài khoản này",
        FailureCode::Cancelled => "Đã hủy đăng nhập",
        FailureCode::Failed => "Đăng nhập không thành công",
    }
}

fn copy(id: &'static str, label: &'static str, text: &SharedString) -> impl IntoElement + use<> {
    h_flex().gap_1().text_sm().child(label).child(Clipboard::new(id).value(text.clone()).accessibility_label(label).tooltip(label))
}

impl SignInView {
    fn shown<'a>(&self, cx: &'a App) -> Option<&'a SignIn> {
        self.accounts.read(cx).sign_in()
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let address = self.address.read(cx).value();
        if !address.trim().is_empty() {
            self.sent = Some(self.accounts.read(cx).paste(address.trim(), cx).map_err(SharedString::from));
            cx.notify();
        }
    }

    /// The way out when the browser ends on a page that cannot reach the app.
    fn paste(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let quiet = cx.theme().muted_foreground;
        let (sent, error) = match &self.sent {
            Some(Ok(())) => (true, None),
            Some(Err(why)) => (false, Some(why.clone())),
            None => (false, None),
        };
        let help = match error {
            Some(why) => div().text_color(cx.theme().danger).child(why),
            None if sent => div().text_color(quiet).child("Đã gửi, đang hoàn tất đăng nhập…"),
            None => div().text_color(quiet).child("Sau khi đồng ý, sao chép cả dòng địa chỉ (hoặc mã) mà trình duyệt đang hiện rồi dán vào đây."),
        };
        let form = v_flex()
            .pt_2()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&self.address).disabled(sent).aria_label("Địa chỉ của trang cuối cùng"))
                    .child(Button::new("send-address").outline().label("Gửi").disabled(sent).on_click(cx.listener(|this, _, _, cx| this.send(cx)))),
            )
            .child(help.text_xs());
        Collapsible::new()
            .open(self.address_open)
            .child(Button::new("paste-address").ghost().xsmall().label("Trình duyệt không quay lại được?").on_click(cx.listener(|this, _, _, cx| {
                this.address_open = !this.address_open;
                cx.notify();
            })))
            .content(form)
    }
}

impl Render for SignInView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = v_flex().gap_4();
        let Some(shown) = self.shown(cx).cloned() else { return body };
        if let Some(failure) = &shown.failure {
            let mut why = failure.message.chars();
            let why: String = why.next().into_iter().flat_map(char::to_uppercase).chain(why).collect();
            return body.child(div().id("sign-in-failed").test_support().child(Alert::error("why", why).title(failure_title(failure.code))));
        }
        let about = match (&shown.device, &shown.url) {
            (Some(_), _) => "Mở trang của nhà cung cấp và nhập mã này. Ứng dụng tự nhận biết khi bạn đồng ý xong.",
            (None, Some(_)) => "Trang đăng nhập mở trong trình duyệt. Đồng ý ở đó rồi quay lại đây; ứng dụng tự nhận biết khi xong.",
            (None, None) => "Đang chuẩn bị trang đăng nhập…",
        };
        let theme = cx.theme();
        let (quiet, muted, radius, border) = (theme.muted_foreground, theme.muted, theme.radius, theme.border);
        let waits = if shown.url.is_some() || shown.device.is_some() { "Đang chờ bạn đồng ý trong trình duyệt…" } else { "Đang bắt đầu…" };
        let visit = |id: &'static str, label: &'static str, url: SharedString| Button::new(id).small().label(label).on_click(move |_, _, cx| cx.open_url(&url));
        body.child(div().text_color(quiet).child(about))
            .children(shown.device.map(|device| {
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .id("device-code")
                            .test_support()
                            .py_3()
                            .text_center()
                            .rounded(radius)
                            .border_1()
                            .border_color(border)
                            .bg(muted)
                            .font_family(MONO)
                            .text_2xl()
                            .child(device.code.clone()),
                    )
                    .children(device.minutes.map(|minutes| div().text_xs().text_color(quiet).child(format!("Mã có hạn trong {minutes} phút."))))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_3()
                            .child(visit("open-device-page", "Mở trang nhập mã", device.url.clone()).primary())
                            .child(copy("copy-code", "Sao chép mã", &device.code))
                            .child(copy("copy-device-url", "Sao chép địa chỉ", &device.url)),
                    )
            }))
            .children(shown.url.map(|url| {
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .child(visit("open-again", "Mở lại trình duyệt", url.clone()).outline())
                    .child(copy("copy-url", "Sao chép địa chỉ", &url))
            }))
            .child(
                h_flex().gap_2().text_xs().text_color(quiet).child(Spinner::new().xsmall()).child(shown.progress.unwrap_or_else(|| waits.into())),
            )
            .when(shown.paste_allowed, |body| body.child(self.paste(cx)))
    }
}

/// One account with its state and the button that changes it.
pub fn account_row(id: &str, cx: &App) -> AnyElement {
    let accounts = Accounts::global(cx).read(cx);
    let theme = cx.theme();
    let frame = h_flex().flex_wrap().gap_x_3().gap_y_2().px_3().py_2p5().rounded(theme.radius).border_1().border_color(theme.border);
    let account = match accounts.list() {
        Load::Failed(why) => {
            let retry = Button::new("retry-accounts").outline().small().label("Thử lại").on_click(|_, _, cx| Accounts::global(cx).update(cx, Accounts::show));
            let text = div().flex_1().min_w(px(200.0)).text_color(theme.danger).child(format!("Không tải được danh sách tài khoản: {why}"));
            return frame.id("accounts-failed").test_support().child(text).child(retry).into_any_element();
        }
        Load::Ready(_) => accounts.get(id),
        _ => return Skeleton::new().w_full().h(px(40.0)).into_any_element(),
    };
    let Some(account) = account.cloned() else { return div().into_any_element() };
    let busy = accounts.signing_out().is_some();
    let tag = match (account.signed_in, account.expired) {
        (true, _) => Some(Tag::secondary().child("Đã đăng nhập")),
        (_, true) => Some(Tag::danger().child("Đã hết phiên")),
        _ => None,
    };
    let button = if account.signed_in {
        let leaving = accounts.signing_out() == Some(&account.id);
        let id = account.id.clone();
        Button::new("sign-out")
            .outline()
            .label("Đăng xuất")
            .loading(leaving)
            .on_click(move |_, _, cx| Accounts::global(cx).update(cx, |accounts, cx| accounts.sign_out(&id, cx)))
    } else {
        let button = match account.id.as_str() {
            // The words, the colours and the logo are the ones OpenAI approves; Claude's looks the same, as the two plans most people have.
            "chatgpt" => branded(Button::new("sign-in"), &account.id, "Continue with ChatGPT", cx),
            "claude" => branded(Button::new("sign-in"), &account.id, "Continue with Claude", cx),
            _ => Button::new("sign-in").outline().label(if account.expired { "Đăng nhập lại" } else { "Đăng nhập" }),
        };
        let (id, label) = (account.id.clone(), account.label.clone());
        button.on_click(move |_, window, cx| open(&id, label.clone(), window, cx))
    };
    frame
        .child(
            v_flex()
                .flex_1()
                .min_w(px(160.0))
                .child(div().font_weight(FontWeight::MEDIUM).child(account.label.clone()))
                .when(account.billing == "api", |name| {
                    name.child(div().text_xs().text_color(theme.muted_foreground).child("Đăng nhập tạo một key lâu dài, trả tiền theo mức dùng, không phải gói."))
                }),
        )
        .children(tag.map(|tag| tag.small()))
        .child(button.small().disabled(busy))
        .into_any_element()
}

/// Black, and white on a dark screen.
fn branded(button: Button, id: &str, label: &'static str, cx: &App) -> Button {
    let dark = cx.theme().is_dark();
    let (ground, text) = if dark { (gpui_kit::white(), gpui_kit::black()) } else { (gpui_kit::black(), gpui_kit::white()) };
    let look = ButtonCustomVariant::new(cx).color(ground).foreground(text).hover(ground.opacity(0.85)).active(ground.opacity(0.75));
    button.custom(look).accessibility_label(label).child(h_flex().gap_1p5().children(logo(id, !dark, 16.0)).child(label))
}

/// What came of the last sign-out, with the way to take back the access itself.
pub fn account_note(cx: &App) -> Option<AnyElement> {
    let note = Accounts::global(cx).read(cx).note()?.clone();
    let color = if note.error { cx.theme().danger } else { cx.theme().muted_foreground };
    let link = note.link.map(|(words, url)| Link::new("account-link").href(url).child(words));
    Some(v_flex().id("account-note").test_support().text_xs().text_color(color).child(note.text).children(link).into_any_element())
}
