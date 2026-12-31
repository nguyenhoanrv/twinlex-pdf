//! Colours and fonts, on top of GPUI Kit's theme.

use std::borrow::Cow;

use anyhow::Result;
use desktop_core::settings::ThemeSetting;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{Anchor, App, Hsla, px, rgba};

pub const SANS: &str = "Geist";
pub const SERIF: &str = "Source Serif 4";
pub const MONO: &str = "Geist Mono";

pub fn init(cx: &mut App) -> Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Geist.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/GeistMono.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/fonts/SourceSerif4.ttf").as_slice()),
    ])
}

/// Shows the chosen theme; `System` is the light or dark mode of the machine.
pub fn apply(setting: ThemeSetting, cx: &mut App) {
    let mode = match setting {
        ThemeSetting::System => ThemeMode::from(cx.window_appearance()),
        ThemeSetting::Light => ThemeMode::Light,
        ThemeSetting::Dark => ThemeMode::Dark,
    };
    set_mode(mode, cx);
}

fn set_mode(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        let color = |hex: u32| Hsla::from(rgba(hex));
        let dark = theme.is_dark();
        let pick = |light: u32, night: u32| color(if dark { night } else { light });
        theme.font_family = SANS.into();
        theme.font_size = px(14.0);
        theme.mono_font_family = MONO.into();
        theme.mono_font_size = px(13.0);
        theme.radius = px(8.0);
        theme.radius_lg = px(12.0);
        theme.background = pick(0xf3f5f9ff, 0x141a27ff);
        theme.foreground = pick(0x131a2aff, 0xe9edf5ff);
        theme.popover = pick(0xffffffff, 0x202939ff);
        theme.popover_foreground = theme.foreground;
        theme.sidebar = pick(0xcdd6e4ff, 0x080b12ff);
        theme.sidebar_foreground = theme.foreground;
        theme.sidebar_accent = color(0x7f91b438);
        theme.sidebar_accent_foreground = theme.foreground;
        theme.sidebar_border = pick(0x131a2a21, 0xdce6ff1f);
        theme.primary = pick(0x1a4be0ff, 0x8aa6ffff);
        theme.primary_hover = pick(0x143cb6ff, 0xa9beffff);
        theme.primary_active = theme.primary_hover;
        theme.primary_foreground = pick(0xffffffff, 0x0b1430ff);
        theme.button_primary = theme.primary;
        theme.button_primary_hover = theme.primary_hover;
        theme.button_primary_active = theme.primary_hover;
        theme.button_primary_foreground = theme.primary_foreground;
        theme.muted = pick(0xe3e8f0ff, 0x0c111bff);
        theme.muted_foreground = pick(0x434e64ff, 0xa6b1c6ff);
        theme.accent = pick(0x1a4be01a, 0x8aa6ff26);
        theme.accent_foreground = theme.foreground;
        theme.secondary = theme.muted;
        theme.secondary_foreground = theme.foreground;
        theme.secondary_hover = color(0x7f91b438);
        theme.secondary_active = color(0x7f91b454);
        theme.button_secondary = theme.secondary;
        theme.button_secondary_hover = theme.secondary_hover;
        theme.button_secondary_active = theme.secondary_active;
        theme.button_secondary_foreground = theme.foreground;
        theme.tab_bar_segmented = theme.muted;
        theme.tab_active = theme.popover;
        theme.tab_active_foreground = theme.foreground;
        theme.danger = pick(0xa8231aff, 0xff9a90ff);
        theme.success = pick(0x14653aff, 0x6fd6a3ff);
        theme.warning = pick(0x8f4e00ff, 0xf0b55cff);
        theme.chart_1 = pick(0x0d2878ff, 0xdbe4ffff);
        theme.chart_2 = pick(0x1a4be0ff, 0x8aa6ffff);
        theme.chart_3 = pick(0x7f9cf3ff, 0x4767c9ff);
        theme.chart_4 = pick(0x9db3f5ff, 0x2f57d6ff);
        theme.chart_5 = pick(0x143cb6ff, 0xb3c5ffff);
        theme.overlay = pick(0x131a2a75, 0x080c16a8);
        theme.border = pick(0x131a2a21, 0xdce6ff1f);
        theme.ring = theme.primary;
        theme.title_bar = pick(0xcdd6e4ff, 0x080b12ff);
        theme.title_bar_border = theme.border;
        theme.selection = pick(0x1a4be047, 0x8aa6ff4d);
        theme.switch = pick(0x131a2a4d, 0xdce6ff4d);
        theme.scrollbar_thumb = pick(0x131a2a66, 0xdce6ff66);
        theme.scrollbar_thumb_hover = pick(0x131a2a99, 0xdce6ff99);
        theme.notification.placement = Anchor::BottomRight;
        theme.notification.max_items = 3;
    });
}
