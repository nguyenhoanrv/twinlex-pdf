//! The Settings dialog. The app's own settings apply as soon as they are changed.

use desktop_core::core_locator::CoreSource;
use desktop_core::settings::ThemeSetting;
use gpui_kit::component::button::{Button, Toggle, ToggleGroup, ToggleVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, FontWeight, PathPromptOptions, SharedString, Subscription, Window, div, px};

use super::shortcuts;
use crate::state::{AppState, CoreStatus};
use crate::theme::MONO;

const THEMES: [(ThemeSetting, &str); 3] = [(ThemeSetting::System, "Hệ thống"), (ThemeSetting::Light, "Sáng"), (ThemeSetting::Dark, "Tối")];

pub struct SettingsView {
    state: Entity<AppState>,
    _changes: Subscription,
}

pub fn open(window: &mut Window, cx: &mut App) {
    let view = cx.new(SettingsView::new);
    window.open_dialog(cx, move |dialog, _, _| dialog.title("Cài đặt").w(px(600.0)).child(view.clone()));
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
    pub fn new(cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let changes = cx.observe(&state, |_, _, cx| cx.notify());
        Self { state, _changes: changes }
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
        v_flex()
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
            .child(self.core(cx))
    }
}
