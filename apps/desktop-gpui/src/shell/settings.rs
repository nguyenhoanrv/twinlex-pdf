//! The Settings dialog. The app's own settings apply as soon as they are changed; the AI only when it is saved, except for what its buttons say
//! and for signing in and out.

use desktop_core::core_locator::CoreSource;
use desktop_core::settings::ThemeSetting;
use gpui_kit::component::button::{Button, ButtonVariants as _, Toggle, ToggleGroup, ToggleVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, FontWeight, PathPromptOptions, SharedString, Subscription, Window, div, px};

use super::shortcuts;
use crate::actions::ShowWelcome;
use crate::models::form::{ModelForm, Offer};
use crate::models::sign_in::account_note;
use crate::state::{AppState, CoreStatus};
use crate::theme::MONO;
use crate::translate::options::switch_row;
use crate::update::{self, Updates};

const THEMES: [(ThemeSetting, &str); 3] = [(ThemeSetting::System, "Hệ thống"), (ThemeSetting::Light, "Sáng"), (ThemeSetting::Dark, "Tối")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Ai,
    App,
}

const TABS: [(Tab, &str); 2] = [(Tab::Ai, "AI dịch"), (Tab::App, "Ứng dụng")];

pub struct SettingsView {
    state: Entity<AppState>,
    tab: Tab,
    form: Entity<ModelForm>,
    /// As it will be saved.
    review: bool,
    _changes: [Subscription; 3],
}

pub fn open(window: &mut Window, cx: &mut App) {
    // Without the core nothing works, so it opens where the core can be found.
    let missing = matches!(AppState::global(cx).read(cx).core(), CoreStatus::Missing(_));
    open_at(if missing { Tab::App } else { Tab::Ai }, window, cx);
}

pub fn open_at(tab: Tab, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| SettingsView::new(tab, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let enter = view.clone();
        dialog
            .title("Cài đặt")
            .w(px(600.0))
            .on_ok(move |_, window, cx| {
                // Enter in a field saves; it closes the dialog once it is done.
                enter.update(cx, |this, cx| if this.tab == Tab::Ai { this.save(window, cx) });
                false
            })
            .child(view.clone())
            .footer(view.update(cx, |this, cx| this.footer(cx)))
    });
}

/// One setting: its name, a line about it, and its control at the end.
fn row(title: &'static str, detail: Option<SharedString>, control: impl IntoElement, cx: &App) -> impl IntoElement {
    h_flex()
        .px_3()
        .py_2p5()
        .gap_3()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(title))
                .children(detail.map(|detail| div().text_xs().text_color(cx.theme().muted_foreground).child(detail))),
        )
        .child(control)
}

impl SettingsView {
    pub fn new(tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let form = cx.new(|cx| ModelForm::new(Offer::All, window, cx));
        let changes = [cx.observe(&state, |_, _, cx| cx.notify()), cx.observe(&form, |_, _, cx| cx.notify()), cx.observe(&Updates::global(cx), |_, _, cx| cx.notify())];
        let review = !state.read(cx).settings().no_review;
        Self { state, tab, form, review, _changes: changes }
    }

    fn review_changed(&self, cx: &App) -> bool {
        self.review == self.state.read(cx).settings().no_review
    }

    /// Something of the AI was edited and not saved.
    fn is_unsaved(&self, cx: &App) -> bool {
        self.review_changed(cx) || self.form.read(cx).is_changed(cx)
    }

    /// Whether Save has to write the AI: what did not change is not written again, and a missing core must not keep the rest from being saved.
    fn writes_model(&self, cx: &App) -> bool {
        let form = self.form.read(cx);
        form.is_unset(cx) || form.is_changed(cx)
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let review = self.review;
        if !self.writes_model(cx) {
            self.state.update(cx, |state, cx| state.change_settings(cx, |s| s.no_review = !review));
            window.close_dialog(cx);
            return;
        }
        let saving = self.form.update(cx, |form, cx| form.save(window, cx));
        cx.spawn_in(window, async move |this, cx| {
            if saving.await.is_none() {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.state.update(cx, |state, cx| state.change_settings(cx, |s| s.no_review = !review));
                window.close_dialog(cx);
            });
        })
        .detach();
    }

    fn footer(&mut self, cx: &mut Context<Self>) -> DialogFooter {
        let unsaved = self.is_unsaved(cx);
        let close = |label: &'static str| Button::new("close-settings").outline().label(label).on_click(|_, window, cx| window.close_dialog(cx));
        if self.tab == Tab::App && !unsaved {
            return DialogFooter::new().child(close("Đóng"));
        }
        let form = self.form.read(cx);
        let blocked = form.is_busy() || self.writes_model(cx) && form.problem(cx).is_some();
        let quiet = cx.theme().muted_foreground;
        // Leaving from here must not drop the edits unnoticed.
        let hint = (self.tab == Tab::App).then(|| div().flex_1().text_xs().text_color(quiet).child("Thay đổi ở mục AI dịch chưa lưu."));
        DialogFooter::new()
            .items_center()
            .children(hint)
            .child(close("Hủy"))
            .child(Button::new("save-settings").primary().label("Lưu cài đặt").disabled(blocked).on_click(cx.listener(|this, _, window, cx| this.save(window, cx))))
    }

    fn ai(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let review = Switch::new("review").checked(self.review).accessibility_label("Soát lại bản dịch").on_change(cx.listener(|this, on: &bool, _, cx| {
            this.review = *on;
            cx.notify();
        }));
        v_flex()
            .gap_4()
            .child(self.form.clone())
            .children(account_note(cx))
            .child(div().pt_4().border_t_1().border_color(cx.theme().border).child(switch_row("Soát lại bản dịch", "Đọc lại để sửa lỗi. Chậm và tốn gần gấp đôi.", review, cx)))
    }

    fn pick_core(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Chọn chương trình twinlex".into()) });
        let state = self.state.clone();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.first().and_then(|path| path.to_str()).map(str::to_string)
            {
                state.update(cx, |state, cx| state.change_settings(cx, |s| s.core_path = Some(path)));
            }
        })
        .detach();
    }

    fn core(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        let state = self.state.read(cx);
        let (tag, about, missing) = match state.core() {
            CoreStatus::Checking => (Tag::secondary().child("Đang tìm…"), None, None),
            CoreStatus::Ready(info) => {
                let source = match info.command.source {
                    CoreSource::Custom => "đường dẫn bạn đặt",
                    CoreSource::Bundled => "có sẵn trong app",
                    CoreSource::Repo => "mã nguồn trong repo (uv run)",
                    CoreSource::Installed => "bản cài trên máy",
                };
                let mut lines = vec![info.command.display.clone(), format!("{source} · {}", info.version)];
                if !info.skipped.is_empty() {
                    lines.push(format!("Đã bỏ qua: {}", info.skipped.join("; ")));
                }
                (Tag::success().child("Sẵn sàng"), Some(lines), None)
            }
            CoreStatus::Missing(why) => (Tag::danger().child("Chưa tìm thấy"), None, Some(why.clone())),
        };
        let custom = state.settings().core_path.clone();
        let checking = matches!(state.core(), CoreStatus::Checking);
        v_flex()
            .px_3()
            .py_2p5()
            .gap_2()
            .child(h_flex().child(div().flex_1().font_weight(FontWeight::MEDIUM).child("Lõi dịch")).child(tag.small()))
            .children(about.map(|lines| v_flex().text_xs().text_color(quiet).children(lines.into_iter().map(|line| div().min_w_0().child(line)))))
            .children(missing.map(|why| {
                v_flex()
                    .gap_1p5()
                    .child("Chưa dịch được. Cài lõi bằng lệnh sau rồi bấm Kiểm tra lại:")
                    .child(
                        h_flex()
                            .gap_1()
                            .child(div().flex_1().min_w_0().px_2().py_1().rounded(cx.theme().radius).bg(cx.theme().muted).font_family(MONO).text_xs().child(super::INSTALL_COMMAND))
                            .child(Clipboard::new("copy-install").value(super::INSTALL_COMMAND).accessibility_label("Sao chép lệnh").tooltip("Sao chép lệnh")),
                    )
                    .child(div().text_xs().text_color(quiet).child(format!("Chi tiết: {why}")))
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(Button::new("pick-core").outline().small().label("Chọn…").on_click(cx.listener(|this, _, _, cx| this.pick_core(cx))))
                    .when(custom.is_some(), |row| {
                        row.child(Button::new("find-core").outline().small().label("Về tự tìm").on_click(
                            cx.listener(|this, _, _, cx| this.state.update(cx, |state, cx| state.change_settings(cx, |s| s.core_path = None))),
                        ))
                    })
                    .child(
                        Button::new("check-core")
                            .outline()
                            .small()
                            .label("Kiểm tra lại")
                            .disabled(checking)
                            .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |state, cx| state.check_core(cx)))),
                    ),
            )
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.state.read(cx).settings();
        let (theme, notify) = (settings.theme, settings.notify);
        let themes = ToggleGroup::new("theme")
            .segmented()
            .outline()
            .single()
            .small()
            .accessibility_label("Giao diện")
            .children(THEMES.map(|(value, label)| Toggle::new(label).label(label).checked(value == theme)))
            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                if let Some(i) = checked.iter().position(|on| *on) {
                    this.state.update(cx, |state, cx| state.change_settings(cx, |s| s.theme = THEMES[i].0));
                }
            }));
        let notify = Switch::new("notify")
            .checked(notify)
            .accessibility_label("Báo khi dịch xong")
            .on_change(cx.listener(|this, on: &bool, _, cx| {
                let on = *on;
                this.state.update(cx, |state, cx| state.change_settings(cx, |s| s.notify = on));
            }));
        let tabs = ToggleGroup::new("settings-tabs")
            .segmented()
            .outline()
            .single()
            .accessibility_label("Mục cài đặt")
            .children(TABS.map(|(tab, label)| Toggle::new(label).label(label).checked(tab == self.tab)))
            .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                if let Some(i) = checked.iter().position(|on| *on) {
                    this.tab = TABS[i].0;
                    cx.notify();
                }
            }));
        // Leaving would drop what is not saved.
        let welcome = Button::new("show-welcome").outline().small().label("Mở hướng dẫn").disabled(self.is_unsaved(cx)).on_click(|_, window, cx| {
            window.close_dialog(cx);
            cx.defer(|cx| cx.dispatch_action(&ShowWelcome));
        });
        let body = v_flex().gap_4().text_sm().child(tabs);
        if self.tab == Tab::Ai {
            return body.child(self.ai(cx));
        }
        body.child(v_flex()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .child(row("Giao diện", None, themes, cx))
            .child(row("Báo khi dịch xong", Some("Hiện thông báo của máy khi bạn đang ở app khác, cả khi bài bị dừng giữa chừng.".into()), notify, cx))
            .child(row(
                "Phím tắt",
                None,
                Button::new("shortcuts").outline().small().label("Xem phím tắt").on_click(|_, window, cx| shortcuts::open(window, cx)),
                cx,
            ))
            .child(row("Hướng dẫn cài đặt", None, welcome, cx))
            .child(update::dialog::settings_row(cx))
            .child(self.core(cx)))
    }
}
