//! Choosing the AI: the list of providers, the form in Settings, accounts.

use desktop_core::contracts::model_catalog::{ModelCatalog, ModelInfo};
use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt as _;

use super::Ui;
use super::core::Core;
use crate::models::accounts::Accounts;
use crate::models::catalog::{price_text, short_model};
use crate::models::form::{provider_groups, qualified};

impl Ui<'_> {
    fn open_settings(&mut self) {
        self.window(crate::shell::open_settings);
        self.frame();
    }

    fn type_in(&mut self, id: impl Into<gpui_kit::ElementId>, text: &str) {
        self.click(id);
        self.type_text(text);
        self.frame();
    }

    /// Opens a list and chooses by typing.
    pub fn choose(&mut self, list: &'static str, words: &str) {
        self.click(list);
        self.type_text(words);
        self.frame();
        self.press("enter");
    }

    fn key_file(&mut self) -> String {
        let path = self.state(|state, _| state.backend().model_config_path().path);
        std::fs::read_to_string(path).unwrap_or_default()
    }
}

/// The core is there, but no AI was ever chosen.
fn unset(cx: &mut TestAppContext) -> (Ui<'_>, Core) {
    let mut ui = Ui::new(cx);
    let core = Core::new(ui.home.path());
    let program = core.program().to_str().unwrap().to_owned();
    ui.state(|state, cx| state.change_settings(cx, |s| s.core_path = Some(program)));
    ui.frame();
    (ui, core)
}

#[test]
fn a_model_says_its_price_and_its_short_name() {
    let model = |price_in, price_out, chat| ModelInfo { chat, id: "a/b".into(), max_input_tokens: None, name: "b".into(), price_in, price_out };
    assert_eq!(price_text(&model(Some(0.1), Some(2.0), None), false), "0,1 / 2 USD mỗi triệu token");
    assert_eq!(price_text(&model(None, Some(0.4), Some(false)), false), "? / 0,4 USD mỗi triệu token · không phải model trò chuyện");
    assert_eq!(price_text(&model(None, None, Some(true)), false), "chưa biết giá");
    assert_eq!(price_text(&model(None, None, Some(true)), true), "");
    assert_eq!((short_model("openrouter/deepseek/chat"), short_model("x")), ("chat", "x"));
}

#[test]
fn a_server_of_the_users_own_gets_its_prefix_once() {
    assert_eq!(qualified("other", " llama3 "), "other/llama3");
    assert_eq!(qualified("other", "other/llama3"), "other/llama3");
    assert_eq!(qualified("other", "otherwise"), "other/otherwise");
    assert_eq!(qualified("other", "  "), "");
}

#[test]
fn providers_are_grouped_by_who_pays() {
    let home = tempfile::tempdir().unwrap();
    Core::new(home.path());
    let text = std::fs::read_to_string(home.path().join("core/catalog.json")).unwrap();
    let catalog: ModelCatalog = serde_json::from_str(&text).unwrap();
    let groups = provider_groups(&catalog.providers);
    let names: Vec<_> = groups.iter().map(|group| (group.title.to_string(), group.items.len())).collect();
    assert_eq!(names, [("Gói đang có".into(), 1), ("API key".into(), 1), ("Khác".into(), 1)]);
}

#[gpui_kit::test]
fn a_key_is_saved_and_never_comes_back(cx: &mut TestAppContext) {
    let (mut ui, _core) = unset(cx);
    ui.open_settings();
    assert!(!ui.shows("model-list"));
    ui.choose("model-provider", "OpenAI");
    ui.type_in("model-list", "big");
    ui.press("enter");
    ui.type_in(("key", 0usize), "secret-of-the-test");
    ui.click("save-settings");
    assert!(!ui.window(|window, cx| window.has_active_dialog(cx)), "the dialog closes once it is saved");
    ui.state(|state, _| {
        let s = state.settings();
        assert_eq!((s.provider.as_deref(), s.model.as_str()), (Some("openai"), "openai/big"));
        assert_eq!(state.blocker(), None);
    });
    assert!(ui.key_file().contains("OPENAI_API_KEY=secret-of-the-test"));
    let settings = std::fs::read_to_string(ui.home.path().join("settings.json")).unwrap();
    assert!(!settings.contains("secret-of-the-test"));

    // It can be taken away again.
    ui.open_settings();
    ui.click(("clear-key", 0usize));
    assert!(!ui.key_file().contains("secret"));
    assert!(ui.state(|state, _| state.blocker()).unwrap().contains("Chưa nhập API key"));
}

#[gpui_kit::test]
fn saving_and_asking_the_model_leaves_the_dialog_open(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.with_core();
    ui.open_settings();
    ui.click("check-model");
    assert!(ui.shows("connection"));
    ui.click("close-settings");
    assert!(!ui.window(|window, cx| window.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn edits_are_dropped_with_cancel_and_kept_while_looking_at_the_app(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    ui.with_core();
    ui.open_settings();
    ui.click("review");
    ui.click("Ứng dụng");
    assert!(ui.shows("save-settings"), "leaving from here must not drop the edits unnoticed");
    ui.click("close-settings");
    assert!(ui.state(|state, _| state.settings().no_review), "reviewing is off until it is saved");
    ui.open_settings();
    ui.click("review");
    ui.click("save-settings");
    assert!(!ui.state(|state, _| state.settings().no_review));
}

#[gpui_kit::test]
fn an_account_is_signed_in_to_with_a_code_and_out_again(cx: &mut TestAppContext) {
    let (mut ui, _core) = unset(cx);
    ui.open_settings();
    ui.choose("model-provider", "Claude");
    ui.click("sign-in");
    ui.wait_until("the code is there", |ui| ui.shows("device-code"));
    ui.click("paste-address");
    ui.window(|_, cx| Accounts::global(cx).read(cx).paste("http://localhost/?code=1", cx)).unwrap();
    ui.wait_until("it is signed in", |ui| ui.shows("sign-out"));
    assert!(!ui.shows("device-code"), "the dialog of the sign-in closed by itself");
    ui.wait_until("the models are there", |ui| ui.shows("model-list"));
    ui.click("save-settings");
    assert_eq!(ui.state(|state, _| (state.settings().model.clone(), state.blocker())), ("claude/quick".into(), None));

    ui.open_settings();
    ui.click("sign-out");
    assert!(ui.shows("account-note") && ui.shows("sign-in"));

    // A sign-in that is closed is over.
    ui.click("sign-in");
    ui.wait_until("the code is there", |ui| ui.shows("device-code"));
    ui.click("close-sign-in");
    ui.frame();
    assert!(ui.window(|_, cx| Accounts::global(cx).read(cx).sign_in().is_none()));
    assert!(ui.shows("sign-in"));
}
