//! The choices for one translation, which are not saved: the language, reviewing, starting afresh.

use gpui_kit::TestSupportExt as _;
use gpui_kit::component::button::{Toggle, ToggleGroup, ToggleVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, FontWeight, SharedString, div, px};

use super::source_lang::{Guess, Lang};
use crate::queue::jobs::Options;
use crate::state::AppState;

const LANGS: [(Option<Lang>, &str); 3] = [(None, "Tự nhận"), (Some(Lang::En), "Tiếng Anh"), (Some(Lang::Ja), "Tiếng Nhật")];

pub struct RunOptions {
    pub review: bool,
    pub fresh: bool,
    /// `None`: found out from the document.
    pub lang: Option<Lang>,
    /// The language of the translation that is there, which cannot change.
    pub locked: Option<Lang>,
    /// Throwing away what was translated before makes no sense when pages are added.
    pub can_start_afresh: bool,
}

/// What is known about the language of the document, for the line under the choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detected {
    /// Several documents, each with its own.
    Each,
    One { guess: Guess, has_text: bool },
}

impl RunOptions {
    pub fn new(locked: Option<Lang>, can_start_afresh: bool, cx: &App) -> Self {
        let review = !AppState::global(cx).read(cx).settings().no_review;
        Self { review, fresh: false, lang: None, locked, can_start_afresh }
    }

    /// The language to estimate with.
    pub fn lang_or(&self, guess: Guess) -> Lang {
        self.locked.or(self.lang).unwrap_or(match guess {
            Guess::Lang(lang) => lang,
            _ => Lang::default(),
        })
    }

    pub fn for_job(&self, model: Option<String>) -> Options {
        Options { model, review: self.review, ignore_cache: self.fresh && self.can_start_afresh, lang: self.locked.or(self.lang), again: None }
    }

    /// "Tự nhận ngôn ngữ, không soát lại"
    pub fn summary(&self) -> String {
        let lang = self.locked.or(self.lang).map_or("Tự nhận ngôn ngữ", Lang::name);
        let review = if self.review { "có soát lại" } else { "không soát lại" };
        let fresh = (self.fresh && self.can_start_afresh).then_some("dịch lại từ đầu");
        [lang, review].into_iter().chain(fresh).collect::<Vec<_>>().join(", ")
    }

    pub fn lang_line(&self, detected: Detected) -> SharedString {
        if let Some(lang) = self.locked {
            return format!("{} (theo bản dịch đã có)", lang.name()).into();
        }
        if let Some(lang) = self.lang {
            return format!("{} (bạn chọn)", lang.name()).into();
        }
        match detected {
            Detected::Each => "Mỗi bài tự nhận ngôn ngữ nguồn riêng (bản scan: khi nhận chữ).".into(),
            Detected::One { guess: Guess::Lang(lang), .. } => format!("{} (tự nhận)", lang.name()).into(),
            Detected::One { guess: Guess::OtherCjk, .. } => "Chưa rõ (nhiều chữ Hán, ít kana). Hãy chọn tay nếu là tiếng Nhật.".into(),
            Detected::One { has_text: true, .. } => "Chưa đủ chữ để đoán, lõi sẽ tự nhận khi dịch.".into(),
            Detected::One { has_text: false, .. } => "Tự nhận khi nhận chữ trong ảnh.".into(),
        }
    }

    pub fn fields(&mut self, detected: Detected, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let quiet = cx.theme().muted_foreground;
        let locked = self.locked.is_some();
        let langs = (!locked).then(|| {
            ToggleGroup::new("source-lang")
                .segmented()
                .outline()
                .single()
                .small()
                .accessibility_label("Ngôn ngữ nguồn")
                .children(LANGS.map(|(lang, label)| Toggle::new(label).label(label).checked(lang == self.lang)))
                .on_click(cx.listener(|this, checked: &Vec<bool>, _, cx| {
                    if let Some(i) = checked.iter().position(|on| *on) {
                        this.lang = LANGS[i].0;
                        cx.notify();
                    }
                }))
        });
        let review = Switch::new("run-review").checked(self.review).accessibility_label("Soát lại bản dịch").on_change(cx.listener(|this, on: &bool, _, cx| {
            this.review = *on;
            cx.notify();
        }));
        let fresh = Switch::new("run-fresh").checked(self.fresh).accessibility_label("Dịch lại từ đầu").on_change(cx.listener(|this, on: &bool, _, cx| {
            this.fresh = *on;
            cx.notify();
        }));
        v_flex()
            .gap_4()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("Ngôn ngữ nguồn"))
                    .children(langs)
                    .child(div().id("source-lang-line").test_support().text_xs().text_color(quiet).child(self.lang_line(detected))),
            )
            .child(switch_row(
                "Soát lại bản dịch",
                "Gọi model thêm một lượt để đọc lại từng đoạn. Chậm và tốn gần gấp đôi, thường chỉ sửa vài chỗ.",
                review,
                cx,
            ))
            .when(self.can_start_afresh, |fields| {
                fields.child(switch_row("Dịch lại từ đầu", "Bỏ qua bản dịch đã lưu tạm và rút lại bảng thuật ngữ.", fresh, cx))
            })
    }
}

/// A switch at the end of its name and what it does.
pub fn switch_row(name: &'static str, about: &'static str, switch: Switch, cx: &App) -> impl IntoElement + use<> {
    let words = v_flex()
        .flex_1()
        .min_w(px(0.0))
        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(name))
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(about));
    h_flex().gap_4().items_start().child(words).child(switch)
}
