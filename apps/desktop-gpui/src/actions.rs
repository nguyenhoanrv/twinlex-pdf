//! Every command with a key, the menus of macOS, and the list of keys shown to the user.

use gpui_kit::base::input::Copy;
use gpui_kit::{App, KeyBinding, Menu, MenuItem, OsAction, SharedString, actions};

actions!(
    app,
    [
        About, AskAi, CheckForUpdates, Explain, FindInDocument, FindNext, FindPrevious, FocusMode, MarkSelection, NextPage, OpenPdf, OpenSettings, Palette, PreviousPage, Quit,
        SaveNote, SaveTranslation, ShowBoth, ShowShortcuts, ShowSource, ShowTranslation, ShowWelcome, ToggleSidebar, ToggleSync, WriteNote, ZoomFit, ZoomIn, ZoomOut, Dismiss
    ]
);

/// The whole window; a dialog on top of it is outside.
pub const APP: &str = "App";
/// The reader. Keys without Cmd must stay letters in a text field, and arrows belong to the divider and to menus while those have the focus.
const READING: Option<&str> = Some("Reader && !Input && !Divider && !PopupMenu");

/// Cmd on macOS, Ctrl elsewhere.
#[cfg(target_os = "macos")]
macro_rules! main_key {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! main_key {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}

pub fn init(cx: &mut App) {
    const APP: Option<&str> = Some(self::APP);
    const READER: Option<&str> = Some("Reader");
    cx.bind_keys([
        KeyBinding::new(main_key!("o"), OpenPdf, APP),
        KeyBinding::new(main_key!("k"), Palette, APP),
        KeyBinding::new(main_key!(","), OpenSettings, APP),
        KeyBinding::new(main_key!("/"), ShowShortcuts, APP),
        KeyBinding::new("shift-/", ShowShortcuts, Some("App && !Input")),
        KeyBinding::new("?", ShowShortcuts, Some("App && !Input")),
        KeyBinding::new(main_key!("s"), SaveTranslation, READER),
        KeyBinding::new(main_key!("f"), FindInDocument, READER),
        KeyBinding::new(main_key!("g"), FindNext, READER),
        KeyBinding::new(main_key!("shift-g"), FindPrevious, READER),
        KeyBinding::new(main_key!("\\"), ToggleSidebar, READER),
        KeyBinding::new(main_key!("="), ZoomIn, READER),
        KeyBinding::new(main_key!("+"), ZoomIn, READER),
        KeyBinding::new(main_key!("-"), ZoomOut, READER),
        KeyBinding::new(main_key!("0"), ZoomFit, READER),
        KeyBinding::new(main_key!("shift-0"), ShowBoth, READING),
        KeyBinding::new(main_key!("shift-1"), ShowSource, READING),
        KeyBinding::new(main_key!("shift-2"), ShowTranslation, READING),
        KeyBinding::new(main_key!("shift-l"), ToggleSync, READER),
        KeyBinding::new(main_key!("c"), Copy, READING),
        KeyBinding::new("h", MarkSelection, READING),
        KeyBinding::new("n", WriteNote, READING),
        KeyBinding::new("e", Explain, READING),
        KeyBinding::new(main_key!("enter"), SaveNote, Some("Card")),
        KeyBinding::new("f", FocusMode, READING),
        KeyBinding::new("right", NextPage, READING),
        KeyBinding::new("pagedown", NextPage, READING),
        KeyBinding::new("space", NextPage, READING),
        KeyBinding::new("left", PreviousPage, READING),
        KeyBinding::new("pageup", PreviousPage, READING),
        KeyBinding::new("shift-space", PreviousPage, READING),
        KeyBinding::new("escape", Dismiss, READER),
        KeyBinding::new(main_key!("q"), Quit, None),
    ]);
    if cfg!(target_os = "macos") {
        cx.set_menus(menus());
    }
}

fn menus() -> Vec<Menu> {
    use gpui_kit::base::input::{Cut, Paste, Redo, SelectAll, Undo};
    vec![
        Menu::new(crate::APP_NAME).items([
            MenuItem::action("Về Twinlex PDF", About),
            MenuItem::separator(),
            MenuItem::action("Cài đặt…", OpenSettings),
            MenuItem::action("Kiểm tra bản cập nhật…", CheckForUpdates),
            MenuItem::separator(),
            MenuItem::action("Thoát Twinlex PDF", Quit),
        ]),
        Menu::new("Tệp").items([MenuItem::action("Mở PDF…", OpenPdf), MenuItem::action("Lưu bản dịch…", SaveTranslation)]),
        Menu::new("Sửa").items([
            MenuItem::os_action("Hoàn tác", Undo, OsAction::Undo),
            MenuItem::os_action("Làm lại", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cắt", Cut, OsAction::Cut),
            MenuItem::os_action("Sao chép", Copy, OsAction::Copy),
            MenuItem::os_action("Dán", Paste, OsAction::Paste),
            MenuItem::os_action("Chọn tất cả", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Tìm trong tài liệu", FindInDocument),
        ]),
        Menu::new("Xem").items([
            MenuItem::action("Phóng to", ZoomIn),
            MenuItem::action("Thu nhỏ", ZoomOut),
            MenuItem::action("Vừa khung", ZoomFit),
            MenuItem::separator(),
            MenuItem::action("Hai khung", ShowBoth),
            MenuItem::action("Chỉ bản gốc", ShowSource),
            MenuItem::action("Chỉ bản dịch", ShowTranslation),
            MenuItem::action("Chế độ tập trung", FocusMode),
        ]),
        Menu::new("Trợ giúp").items([MenuItem::action("Phím tắt", ShowShortcuts)]),
    ]
}

/// The keys of a combination as this system writes them, one by one. Combinations are given with the symbols of macOS; elsewhere `⌘` is Ctrl,
/// `⇧` is Shift, and Ctrl comes first.
pub fn platform_keys(keys: &[&'static str], mac: bool) -> Vec<&'static str> {
    if mac {
        return keys.to_vec();
    }
    let mut keys: Vec<_> = keys
        .iter()
        .map(|key| match *key {
            "⌘" => "Ctrl",
            "⇧" => "Shift",
            key => key,
        })
        .collect();
    keys.sort_by_key(|key| match *key {
        "Ctrl" => 0,
        "Shift" => 1,
        _ => 2,
    });
    keys
}

/// `label` with its combination, for a tooltip: "Cài đặt (⌘,)" on macOS, "Cài đặt (Ctrl+,)" elsewhere.
pub fn hint(label: &str, keys: &[&'static str]) -> SharedString {
    let mac = cfg!(target_os = "macos");
    format!("{label} ({})", platform_keys(keys, mac).join(if mac { "" } else { "+" })).into()
}

/// One line of the list of keys: what it does, and the combinations that do it.
pub type Shortcut = (&'static str, &'static [&'static [&'static str]]);

/// Only keys the app handles.
pub const SHORTCUTS: [(&str, &[Shortcut]); 3] = [
    (
        "Chung",
        &[("Mở PDF", &[&["⌘", "O"]]), ("Tìm nhanh", &[&["⌘", "K"]]), ("Cài đặt", &[&["⌘", ","]]), ("Bảng phím tắt", &[&["⌘", "/"], &["?"]])],
    ),
    (
        "Khi đọc",
        &[
            ("Trang sau", &[&["→"], &["Space"], &["PageDown"]]),
            ("Trang trước", &[&["←"], &["⇧", "Space"], &["PageUp"]]),
            ("Lưu bản dịch", &[&["⌘", "S"]]),
            ("Chế độ tập trung", &[&["F"]]),
            ("Thoát tập trung, đóng thanh nổi, về hai khung", &[&["Esc"]]),
            ("Chỉ xem bản gốc (bấm lại để về hai khung)", &[&["⇧", "⌘", "1"]]),
            ("Chỉ xem bản dịch (bấm lại để về hai khung)", &[&["⇧", "⌘", "2"]]),
            ("Về hai khung", &[&["⇧", "⌘", "0"]]),
            ("Bật hoặc tắt cuộn đồng bộ", &[&["⇧", "⌘", "L"]]),
            ("Ẩn hoặc hiện thanh bên", &[&["⌘", "\\"]]),
            ("Tìm trong tài liệu", &[&["⌘", "F"]]),
            ("Kết quả tìm sau, trước", &[&["⌘", "G"], &["⇧", "⌘", "G"]]),
            ("Phóng to, thu nhỏ, vừa khung", &[&["⌘", "+"], &["⌘", "−"], &["⌘", "0"]]),
        ],
    ),
    ("Sau khi bôi chọn", &[("Highlight bằng màu gần nhất", &[&["H"]]), ("Thêm ghi chú", &[&["N"]]), ("Giải thích", &[&["E"]])]),
];
