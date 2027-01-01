use desktop_core::settings::{SettingsFile, ThemeSetting};
use gpui_kit::{AppContext as _, Keystroke, TestAppContext};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _};
use gpui_kit::test::TestQueryExt as _;

use super::Ui;
use crate::actions::{SHORTCUTS, platform_keys};
use crate::shell::{Screen, View};

const KEY: &str = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };

impl Ui<'_> {
    fn dialog_open(&mut self) -> bool {
        self.window(|window, cx| window.has_active_dialog(cx))
    }

    fn main_key(&mut self, key: &str) {
        self.press(&format!("{KEY}-{key}"));
    }
}

#[gpui_kit::test]
fn the_sidebar_leads_to_every_screen(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    for (label, view) in [("Sổ tay", View::Notebook), ("Hàng đợi", View::Queue), ("Thống kê", View::Stats), ("Thư viện", View::Library)] {
        ui.click(label);
        let screen = ui.shell.read_with(ui.cx, |shell, _| shell.screen());
        assert_eq!(screen, Screen::View(view));
    }
}

/// A screen reader finds every button by name, also where only its icon shows.
#[gpui_kit::test]
fn buttons_keep_their_names_at_every_width(cx: &mut TestAppContext) {
    for width in [1400.0, 900.0, 600.0] {
        let mut ui = Ui::sized(cx, width);
        for label in ["Mở PDF", "Thư viện", "Sổ tay", "Hàng đợi", "Thống kê", "Cài đặt"] {
            let inside = ui.window(|window, _| {
                let found = window.find_all_by_label(label)[0].bounds();
                f32::from(found.right()) <= width && f32::from(found.bottom()) <= 900.0
            });
            assert!(inside, "{label} ở cửa sổ rộng {width}");
        }
        let window = ui.window;
        let _ = cx.update_window(window, |_, window, _| window.remove_window());
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn settings_and_shortcuts_open_from_the_keyboard_one_at_a_time(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.main_key(",");
    ui.click("Ứng dụng");
    assert!(ui.shows("notify"));
    ui.main_key("/");
    ui.press("escape");
    assert!(!ui.dialog_open(), "phím tắt không mở chồng lên hộp thoại");
    for key in ["?", &format!("{KEY}-/")] {
        ui.press(key);
        assert!(ui.dialog_open(), "{key}");
        ui.press("escape");
        assert!(!ui.dialog_open(), "Esc đóng hộp thoại");
    }
}

#[gpui_kit::test]
fn app_settings_apply_and_are_written_at_once(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.main_key(",");
    ui.click("Ứng dụng");
    ui.click("Tối");
    assert!(ui.window(|_, cx| cx.theme().is_dark()));
    ui.click("notify");
    let saved = SettingsFile::load(ui.home.path());
    assert_eq!((saved.get().theme, saved.get().notify), (ThemeSetting::Dark, false));
    ui.click("Sáng");
    assert!(!ui.window(|_, cx| cx.theme().is_dark()));
}

#[gpui_kit::test]
fn a_setting_that_cannot_be_written_still_applies_and_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    std::fs::create_dir(ui.home.path().join("settings.json")).unwrap();
    ui.state(|state, cx| state.change_settings(cx, |s| s.theme = ThemeSetting::Dark));
    ui.frame();
    assert!(ui.window(|_, cx| cx.theme().is_dark()));
    assert_eq!(ui.window(|window, cx| window.notifications(cx).len()), 1);
}

#[test]
fn combinations_are_written_as_the_system_writes_them() {
    assert_eq!(platform_keys(&["⇧", "⌘", "G"], true), ["⇧", "⌘", "G"]);
    assert_eq!(platform_keys(&["⇧", "⌘", "G"], false), ["Ctrl", "Shift", "G"]);
    assert_eq!(platform_keys(&["⇧", "Space"], false), ["Shift", "Space"]);
}

/// Every combination in the list the user sees is bound to something, except those of the reading cards.
#[gpui_kit::test]
fn the_list_of_keys_only_has_keys_the_app_handles(cx: &mut TestAppContext) {
    let ui = Ui::new(cx);
    for (group, rows) in &SHORTCUTS[..2] {
        for (label, combinations) in *rows {
            for keys in *combinations {
                let stroke: Vec<String> = keys
                    .iter()
                    .map(|key| match *key {
                        "⌘" => KEY.into(),
                        "⇧" => "shift".into(),
                        "→" => "right".into(),
                        "←" => "left".into(),
                        "Esc" => "escape".into(),
                        "−" => "-".into(),
                        key => key.to_lowercase(),
                    })
                    .collect();
                let stroke: &'static str = stroke.join("-").leak();
                let stroke = Keystroke::parse(stroke).unwrap();
                let bound = ui.cx.update(|cx| cx.key_bindings().borrow().bindings().any(|b| b.keystrokes().len() == 1 && b.keystrokes()[0].inner() == &stroke));
                assert!(bound, "{group}: {label} ({keys:?})");
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_w_closes_the_window(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.window(|window, cx| {
        window.activate_window();
        gpui_kit::test::TestWindowExt::press(window, "cmd-w", cx);
    });
    ui.cx.run_until_parked();
    assert!(ui.cx.windows().is_empty());
}
