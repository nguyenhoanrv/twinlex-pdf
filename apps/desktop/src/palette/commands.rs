//! What the palette can run.

use desktop_core::settings::ThemeSetting;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Context, Window};

use crate::actions::{AskAi, FindInDocument, FocusMode, OpenPdf, SaveTranslation, ShowShortcuts};
use crate::shell::{SettingsTab, Shell, View, open_settings_at};
use crate::state::AppState;
use crate::translate::Want;

pub type Run = fn(&mut Shell, &mut Window, &mut Context<Shell>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Go,
    Command,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Self::Go => "Đi tới",
            Self::Command => "Lệnh",
        }
    }
}

#[derive(Clone)]
pub struct Command {
    pub group: Group,
    pub title: &'static str,
    pub icon: IconName,
    pub run: Run,
}

/// How this system calls the window with the files.
pub const REVEAL: &str = if cfg!(target_os = "macos") { "Hiện bản dịch trong Finder" } else { "Hiện bản dịch trong thư mục" };

fn set_theme(theme: ThemeSetting, cx: &mut App) {
    AppState::global(cx).update(cx, |state, cx| state.change_settings(cx, |s| s.theme = theme));
}

/// `reading`: a document is open, and whether it has a translation.
pub fn all(reading: Option<bool>, cx: &App) -> Vec<Command> {
    let go = |title, icon, run| Command { group: Group::Go, title, icon, run };
    let command = |title, icon, run| Command { group: Group::Command, title, icon, run };
    let mut all = vec![
        go("Thư viện", IconName::BookOpen, |shell, window, cx| shell.show(View::Library, window, cx)),
        go("Sổ tay", IconName::PenLine, |shell, window, cx| shell.show(View::Notebook, window, cx)),
        go("Hàng đợi", IconName::Layers, |shell, window, cx| shell.show(View::Queue, window, cx)),
        go("Thống kê", IconName::ChartColumn, |shell, window, cx| shell.show(View::Stats, window, cx)),
    ];
    if reading.is_some() {
        all.extend([
            command("Dịch bài này", IconName::Languages, |shell, window, cx| shell.open_translate(Want::Rest, window, cx)),
            command("Tìm trong bài", IconName::Search, |shell, window, cx| shell.to_reader(&FindInDocument, window, cx)),
            command("Chế độ tập trung", IconName::Maximize, |shell, window, cx| shell.to_reader(&FocusMode, window, cx)),
        ]);
    }
    if reading == Some(true) {
        all.extend([
            command("Hỏi AI về bài này", IconName::MessageCircle, |shell, window, cx| shell.to_reader(&AskAi, window, cx)),
            command("Lưu bản dịch", IconName::Save, |shell, window, cx| shell.to_reader(&SaveTranslation, window, cx)),
            command(REVEAL, IconName::FolderOpen, |shell, _, cx| {
                if let Some(translation) = shell.reader().and_then(|reader| reader.read(cx).translation()) {
                    cx.reveal_path(&translation.pdf);
                }
            }),
        ]);
    }
    all.extend([
        command("Mở PDF", IconName::Plus, |_, window, cx| window.dispatch_action(Box::new(OpenPdf), cx)),
        command("Đổi model dịch", IconName::Sparkles, |_, window, cx| open_settings_at(SettingsTab::Ai, window, cx)),
        command("Cài đặt ứng dụng", IconName::Settings, |_, window, cx| open_settings_at(SettingsTab::App, window, cx)),
        if cx.theme().is_dark() {
            command("Chuyển sang giao diện sáng", IconName::Sun, |_, _, cx| set_theme(ThemeSetting::Light, cx))
        } else {
            command("Chuyển sang giao diện tối", IconName::Moon, |_, _, cx| set_theme(ThemeSetting::Dark, cx))
        },
        command("Xem phím tắt", IconName::Keyboard, |_, window, cx| window.dispatch_action(Box::new(ShowShortcuts), cx)),
    ]);
    all
}
