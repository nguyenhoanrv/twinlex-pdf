//! The form that chooses the AI, shared by Settings, the Translate dialog and the Welcome screen: provider or account, its key or sign-in, the
//! address of a server of the user's own, and the model.
//!
//! The provider, the model and the address go into the settings; keys go only to the file the backend keeps. The app never gets a key back:
//! it only learns which variables have one.

use std::sync::Arc;
use std::time::Duration;

use desktop_core::contracts::model_catalog::{ModelInfo, ProviderField, ProviderInfo};
use desktop_core::env_check::{EnvCheck, EnvStatus};
use desktop_core::model_config::{SaveRequest, validate_api_base};
use desktop_core::settings::{self, LEGACY_ENV_NOTICE, Notice, Settings, missing_vars};
use desktop_core::translate::normalize_model;
use desktop_core::onboarding;
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::form::{Field, field, v_form};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::link::Link;
use gpui_kit::component::searchable_list::{SearchableGroup, SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, SharedString, Subscription, Task, Window, div, px};

use super::Load;
use super::accounts::Accounts;
use super::catalog::{Catalog, is_account, is_plan, price_text};
use super::sign_in::account_row;
use crate::state::{AppState, CoreStatus};
use crate::theme::MONO;
use crate::translate::plans::plan_of;

/// The key file is looked at this long after the last letter of a model name.
const CHECK_AFTER: Duration = Duration::from_millis(250);

const KEPT: &str = "Chỉ lưu trên máy này.";

/// Subscriptions whose owner also gets credits for this provider's API every month.
const CREDITS: [(&str, &str, &str); 2] = [
    (
        "anthropic",
        "Gói Claude Max, Ultra và Team có kèm tiền dùng API hằng tháng, phải tự nhận một lần.",
        "https://platform.claude.com/docs/en/about-claude/api-credits-for-subscribers",
    ),
    ("gemini", "Gói Google AI Pro và Ultra có kèm tiền dùng Gemini API hằng tháng, phải tự nhận trong AI Studio.", "https://aistudio.google.com/billing"),
];

/// Which providers the form offers. The chosen one is always there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    All,
    /// Paid by a subscription.
    Plans,
    /// Paid per use, or on the user's own machine.
    Keys,
}

impl Offer {
    pub fn has(self, provider: &ProviderInfo) -> bool {
        match self {
            Offer::All => true,
            Offer::Plans => is_plan(provider),
            Offer::Keys => !is_plan(provider),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProviderItem {
    id: String,
    label: SharedString,
}

impl SearchableListItem for ProviderItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &String {
        &self.id
    }
}

#[derive(Clone, Debug)]
pub struct ModelItem {
    id: String,
    price: SharedString,
}

impl SearchableListItem for ModelItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.id.clone().into()
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(div().flex_1().min_w_0().truncate().font_family(MONO).text_xs().child(self.id.clone()))
            .child(div().flex_none().text_xs().text_color(cx.theme().muted_foreground).child(self.price.clone()))
    }

    fn value(&self) -> &String {
        &self.id
    }
}

type ProviderList = SearchableVec<SearchableGroup<ProviderItem>>;

/// The groups in the order they show, each in the order of the catalog.
pub fn provider_groups(providers: &[ProviderInfo]) -> Vec<SearchableGroup<ProviderItem>> {
    let label = |p: &ProviderInfo| {
        // OpenRouter is there twice: by key and by sign-in.
        let twin = is_account(p) && providers.iter().any(|other| other.id != p.id && other.label == p.label);
        if twin { format!("{} (đăng nhập)", p.label) } else { p.label.clone() }
    };
    let group = |title: &'static str, wanted: fn(&ProviderInfo) -> bool| {
        let items = providers.iter().filter(|p| wanted(p)).map(|p| ProviderItem { id: p.id.clone(), label: label(p).into() });
        SearchableGroup::new(title).items(items)
    };
    let groups = [
        group("Gói đang có", is_plan),
        group("API key", |p| !is_plan(p) && !p.needs_base_url),
        group("Khác", |p| !is_plan(p) && p.needs_base_url),
    ];
    groups.into_iter().filter(|group| !group.items.is_empty()).collect()
}

/// `name` as `<prefix>/<name>` unless it is already.
pub fn qualified(prefix: &str, model: &str) -> String {
    let model = model.trim();
    if model.is_empty() || model.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/')) { model.into() } else { format!("{prefix}/{model}") }
}

/// The model to suggest for an account without one of its own: accounts differ in what they may call. OpenAI lists the models in the order it
/// wants them shown, so it is the first small one ("luna") that can chat, else the first that can.
fn suggested<'a>(provider: &ProviderInfo, models: &'a [ModelInfo]) -> Option<&'a str> {
    if provider.id != "chatgpt" {
        return None;
    }
    let mut usable = models.iter().filter(|m| m.chat != Some(false)).map(|m| m.id.as_str());
    let first = usable.clone().next();
    usable.find(|id| id.ends_with("-luna")).or(first)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Busy {
    Save,
    Check,
    List,
    Clear,
}

/// The answer of a model to a very short question.
#[derive(Clone, Debug, PartialEq)]
pub struct Connection {
    pub ok: bool,
    pub model: Option<String>,
    pub seconds: Option<f64>,
    pub error: Option<String>,
}

pub struct ModelForm {
    state: Entity<AppState>,
    catalog: Entity<Catalog>,
    offer: Offer,
    provider: Option<String>,
    model: String,
    provider_select: Entity<SelectState<ProviderList>>,
    model_select: Entity<SelectState<SearchableVec<ModelItem>>>,
    model_input: Entity<InputState>,
    address_input: Entity<InputState>,
    /// What the provider needs, each with its box.
    boxes: Vec<(ProviderField, Entity<InputState>, Subscription)>,
    /// What the lists show now.
    listed: Listed,
    check: Option<Result<EnvCheck, String>>,
    checking: Task<()>,
    busy: Option<Busy>,
    write_error: Option<SharedString>,
    list_error: Option<SharedString>,
    connection: Load<Connection>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Default)]
struct Listed {
    providers: Option<Arc<[ProviderInfo]>>,
    models: Option<Arc<[ModelInfo]>>,
}

impl ModelForm {
    /// Starts with what is saved.
    pub fn new(offer: Offer, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = AppState::global(cx);
        let catalog = Catalog::global(cx);
        let accounts = Accounts::global(cx);
        catalog.update(cx, |catalog, cx| catalog.load(cx));
        accounts.update(cx, Accounts::show);
        let provider_select = cx.new(|cx| SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true));
        let model_select = cx.new(|cx| SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true));
        let model_input = cx.new(|cx| InputState::new(window, cx));
        let address_input = cx.new(|cx| InputState::new(window, cx).placeholder("http://localhost:11434/v1"));
        let subscriptions = vec![
            cx.observe_in(&catalog, window, |this, _, window, cx| this.follow_lists(window, cx)),
            cx.observe_in(&accounts, window, |this, _, window, cx| {
                this.look_at_keys(Duration::ZERO, cx);
                this.follow_lists(window, cx);
            }),
            cx.subscribe_in(&provider_select, window, |this, _, SelectEvent::Confirm(id): &SelectEvent<ProviderList>, window, cx| {
                if let Some(id) = id {
                    this.set_provider(id, window, cx);
                }
            }),
            cx.subscribe_in(&model_select, window, |this, _, SelectEvent::Confirm(id): &SelectEvent<SearchableVec<ModelItem>>, window, cx| {
                if let Some(id) = id {
                    this.set_model(id, window, cx);
                }
            }),
            cx.subscribe(&model_input, |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.model = input.read(cx).value().to_string();
                    this.look_at_keys(CHECK_AFTER, cx);
                    cx.notify();
                }
            }),
            cx.subscribe(&address_input, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        let mut form = Self {
            state,
            catalog,
            offer,
            provider: None,
            model: String::new(),
            provider_select,
            model_select,
            model_input,
            address_input,
            boxes: Vec::new(),
            listed: Listed::default(),
            check: None,
            checking: Task::ready(()),
            busy: None,
            write_error: None,
            list_error: None,
            connection: Load::Idle,
            _subscriptions: subscriptions,
        };
        form.reset(window, cx);
        form
    }

    /// Back to what is saved, without what was typed.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (provider, model, address) = self.saved_choice(cx);
        self.provider = provider;
        self.address_input.update(cx, |input, cx| input.set_value(address, window, cx));
        self.boxes.clear();
        self.listed = Listed::default();
        (self.write_error, self.list_error, self.connection) = (None, None, Load::Idle);
        self.set_model(&model, window, cx);
        self.follow_lists(window, cx);
    }

    /// Provider, model and address in the settings. The model of a user's own file from an older app may be any provider's: it does not count.
    fn saved_choice(&self, cx: &App) -> (Option<String>, String, String) {
        let state = self.state.read(cx);
        match state.env_file() {
            Some(_) => {
                let s = state.settings();
                (s.provider.clone(), s.model.clone(), s.api_base.clone().unwrap_or_default())
            }
            None => Default::default(),
        }
    }

    /// Something differs from what is saved.
    pub fn is_changed(&self, cx: &App) -> bool {
        let (provider, model, address) = self.saved_choice(cx);
        self.is_typed(cx) || self.provider != provider || self.model.trim() != model || self.address(cx) != address
    }

    /// Nothing was ever saved, so there is nothing to keep.
    pub fn is_unset(&self, cx: &App) -> bool {
        self.state.read(cx).env_file().is_none()
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    pub fn provider<'a>(&self, cx: &'a App) -> Option<&'a ProviderInfo> {
        self.catalog.read(cx).provider(self.provider.as_deref()?)
    }

    fn address(&self, cx: &App) -> String {
        self.address_input.read(cx).value().trim().to_owned()
    }

    /// The model as it is saved: a server of the user's own gets its prefix.
    pub fn model(&self, cx: &App) -> String {
        match self.provider(cx) {
            Some(p) if p.needs_base_url => qualified(&p.prefix, &self.model),
            _ => self.model.trim().into(),
        }
    }

    /// What is typed in the boxes and not saved yet, by variable.
    fn typed(&self, cx: &App) -> Vec<(String, String)> {
        let filled = |(field, input, _): &(ProviderField, Entity<InputState>, Subscription)| {
            let value = input.read(cx).value().trim().to_owned();
            (!value.is_empty()).then(|| (field.name.clone(), value))
        };
        self.boxes.iter().filter_map(filled).collect()
    }

    fn is_typed(&self, cx: &App) -> bool {
        self.boxes.iter().any(|(_, input, _)| !input.read(cx).value().trim().is_empty())
    }

    fn has_saved(&self, var: &str) -> bool {
        matches!(&self.check, Some(Ok(check)) if check.key_vars_present.iter().any(|name| name == var))
    }

    pub fn set_provider(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.provider.as_deref() == Some(id) {
            return;
        }
        // It starts from its suggested model; what was typed for the one before is dropped.
        self.provider = Some(id.into());
        self.boxes.clear();
        (self.write_error, self.list_error, self.connection) = (None, None, Load::Idle);
        self.listed.models = None;
        let model = self.provider(cx).and_then(|p| p.default_model.clone()).unwrap_or_default();
        self.set_model(&model, window, cx);
        self.provider_select.update(cx, |select, cx| select.set_selected_value(&id.to_owned(), window, cx));
        self.follow_lists(window, cx);
    }

    pub fn set_model(&mut self, model: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.model = model.into();
        self.model_input.update(cx, |input, cx| input.set_value(model.to_owned(), window, cx));
        self.model_select.update(cx, |select, cx| select.set_selected_value(&model.to_owned(), window, cx));
        self.look_at_keys(Duration::ZERO, cx);
        cx.notify();
    }

    /// Takes over what the catalog has learned since.
    fn follow_lists(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(providers) = self.catalog.read(cx).providers().ready().cloned() else { return };
        if self.listed.providers.as_ref().is_none_or(|listed| !Arc::ptr_eq(listed, &providers)) {
            let offered: Vec<_> = providers.iter().filter(|p| self.offer.has(p) || Some(&p.id) == self.provider.as_ref()).cloned().collect();
            let chosen = self.provider.clone();
            self.provider_select.update(cx, |select, cx| {
                select.set_items(SearchableVec::new(provider_groups(&offered)), window, cx);
                if let Some(id) = &chosen {
                    select.set_selected_value(id, window, cx);
                }
            });
            self.listed.providers = Some(providers);
        }
        let Some(provider) = self.provider(cx).cloned() else { return };
        if self.boxes.is_empty() {
            self.boxes = provider.fields.iter().map(|field| self.key_box(field, window, cx)).collect();
            self.name_boxes(window, cx);
        }
        self.catalog.update(cx, |catalog, cx| catalog.load_models(&provider.id, cx));
        let models = self.catalog.read(cx).models(&provider.id).ready().map(|list| list.models.clone());
        let same = match (&self.listed.models, &models) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        // A saved name the list does not have can still be chosen.
        let all = models.as_deref().unwrap_or_default();
        let own = Some(self.model(cx)).filter(|model| !model.is_empty() && !all.is_empty() && all.iter().all(|m| m.id != *model));
        let own = own.map(|id| ModelItem { id, price: SharedString::default() });
        let listed = all.iter().map(|m| ModelItem { id: m.id.clone(), price: price_text(m, is_plan(&provider)).into() });
        let items: Vec<ModelItem> = own.into_iter().chain(listed).collect();
        self.model_select.update(cx, |select, cx| select.set_items(SearchableVec::new(items), window, cx));
        let first = suggested(&provider, all).filter(|_| self.model.trim().is_empty()).map(str::to_owned);
        let model = first.unwrap_or_else(|| if all.is_empty() { self.model.clone() } else { self.model(cx) });
        self.listed.models = models;
        self.set_model(&model, window, cx);
    }

    fn key_box(&self, field: &ProviderField, window: &mut Window, cx: &mut Context<Self>) -> (ProviderField, Entity<InputState>, Subscription) {
        let input = cx.new(|cx| InputState::new(window, cx).masked(field.secret));
        let changes = cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        (field.clone(), input, changes)
    }

    /// Says in the empty boxes what they are for.
    fn name_boxes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let single = self.boxes.len() == 1;
        let optional = self.provider(cx).is_some_and(|p| p.required_sets.is_empty());
        for (field, input, _) in &self.boxes {
            let hint = match (self.has_saved(&field.name), single) {
                (true, true) => "Để trống để giữ key đã lưu",
                (true, false) => "Để trống để giữ giá trị đã lưu",
                (false, true) if optional => "Để trống nếu máy chủ không cần key",
                (false, true) => "Dán API key vào đây",
                (false, false) => "",
            };
            input.update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        }
    }

    /// Finds out which keys are saved, and whether they are the ones the model needs.
    fn look_at_keys(&mut self, after: Duration, cx: &mut Context<Self>) {
        let checking = self.ask_keys(cx);
        self.checking = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(after).await;
            let check = checking.await;
            let _ = this.update(cx, |this, cx| {
                this.check = Some(check);
                cx.notify();
            });
        });
    }

    fn ask_keys(&self, cx: &App) -> impl Future<Output = Result<EnvCheck, String>> + use<> {
        let model = normalize_model(Some(&self.model(cx))).ok().flatten().map(|model| model.to_owned());
        let state = self.state.read(cx);
        let (backend, core_path) = (state.backend().clone(), state.settings().core_path.clone());
        state.run(async move {
            let file = backend.model_config_path().path;
            backend.check_env_file(Some(file), model, core_path).await
        })
    }

    fn model_error(&self, cx: &App) -> Option<String> {
        normalize_model(Some(&self.model(cx))).err().filter(|_| !self.model.trim().is_empty())
    }

    fn address_error(&self, cx: &App) -> Option<String> {
        self.provider(cx).filter(|p| p.needs_base_url)?;
        validate_api_base(&self.address(cx)).err()
    }

    /// Why it cannot be saved yet.
    pub fn problem(&self, cx: &App) -> Option<String> {
        if self.provider(cx).is_none() {
            return Some("Chọn nhà cung cấp model.".into());
        }
        if self.model.trim().is_empty() {
            return Some("Chọn hoặc gõ model dịch.".into());
        }
        self.model_error(cx).or_else(|| self.address_error(cx))
    }

    /// What there is to say about the choice. What is typed counts as saved: it describes what the file will have.
    fn notices(&self, cx: &App) -> Vec<Notice> {
        let Some(provider) = self.provider(cx) else { return Vec::new() };
        if self.model_error(cx).is_some() || self.address_error(cx).is_some() && !self.address(cx).is_empty() {
            return Vec::new();
        }
        let mut check = match &self.check {
            Some(Ok(check)) => check.clone(),
            Some(Err(why)) => return vec![Notice::Error(format!("Không kiểm được cấu hình model: {why}"))],
            None => return Vec::new(),
        };
        let typed = self.typed(cx);
        if !typed.is_empty() {
            check.key_vars_present.extend(typed.into_iter().map(|(name, _)| name));
            let usable = matches!(check.status, EnvStatus::MissingKey | EnvStatus::NotFound | EnvStatus::NoFile);
            if usable && missing_vars(provider, &check.key_vars_present).is_none() {
                check.status = EnvStatus::Ok;
            }
        }
        let managed = self.state.read(cx).backend().model_config_path().path;
        let address = Some(self.address(cx)).filter(|address| !address.is_empty());
        let settings = Settings { env_file: Some(managed.clone()), model: self.model(cx), provider: Some(provider.id.clone()), api_base: address, ..Default::default() };
        settings::notices(&settings, Some(&check), &managed, Some(std::slice::from_ref(provider)))
    }

    /// Writes the key file, then the settings. `None` when it could not; else whether the model has everything it needs now.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<Option<bool>> {
        self.write(Busy::Save, window, cx)
    }

    fn write(&mut self, busy: Busy, window: &mut Window, cx: &mut Context<Self>) -> Task<Option<bool>> {
        let problem = self.problem(cx);
        let Some(provider) = self.provider(cx).filter(|_| problem.is_none()).cloned() else {
            self.write_error = problem.map(Into::into);
            cx.notify();
            return Task::ready(None);
        };
        let address = provider.needs_base_url.then(|| self.address(cx));
        let request = SaveRequest { api_base: address.clone(), values: self.typed(cx).into_iter().collect() };
        let model = self.model(cx);
        self.busy = Some(busy);
        (self.write_error, self.list_error, self.connection) = (None, None, Load::Idle);
        cx.notify();
        let state = self.state.read(cx);
        let backend = state.backend().clone();
        let saving = state.run(async move { backend.save_model_config(request).await });
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving.await;
            let checking = this
                .update_in(cx, |this, window, cx| {
                    let path = match saved {
                        Ok(saved) => saved.path,
                        Err(why) => {
                            this.busy = None;
                            this.write_error = Some(format!("Không lưu được cấu hình model: {why}").into());
                            cx.notify();
                            return None;
                        }
                    };
                    for (_, input, _) in &this.boxes {
                        input.update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    this.set_model(&model, window, cx);
                    this.state.update(cx, |state, cx| {
                        state.change_settings(cx, |s| (s.env_file, s.provider, s.model, s.api_base) = (Some(path), Some(provider.id), model, address));
                        // The key may be all that changed.
                        state.check_model(cx);
                    });
                    Some(this.ask_keys(cx))
                })
                .ok()??;
            let check = checking.await;
            let ok = matches!(&check, Ok(check) if check.status == EnvStatus::Ok);
            this.update_in(cx, |this, window, cx| {
                this.check = Some(check);
                this.name_boxes(window, cx);
                if busy == Busy::Save {
                    this.busy = None;
                }
                cx.notify();
            })
            .ok()?;
            Some(ok)
        })
    }

    /// Saves, then asks the model something very short.
    fn save_and_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let writing = self.write(Busy::Check, window, cx);
        cx.spawn(async move |this, cx| {
            if writing.await.is_none() {
                return;
            }
            let Ok(asking) = this.update(cx, |this, cx| {
                this.connection = Load::Loading;
                cx.notify();
                let state = this.state.read(cx);
                let s = state.settings();
                state.run(onboarding::check_connection(state.env_file(), Some(s.model.clone()), s.core_path.clone()))
            }) else {
                return;
            };
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                this.connection = match answer {
                    Ok(answer) => Load::Ready(Connection {
                        ok: answer["ok"] == true,
                        model: answer["model"].as_str().map(str::to_owned),
                        seconds: answer["latency_s"].as_f64(),
                        error: answer["error"].as_str().map(str::to_owned),
                    }),
                    Err(why) => Load::Failed(why.into()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves, then asks the provider for its models. An account has nothing to save first.
    fn list_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(provider) = self.provider(cx).cloned() else { return };
        let address = provider.needs_base_url.then(|| self.address(cx));
        let writing = if is_account(&provider) {
            self.busy = Some(Busy::List);
            Task::ready(Some(true))
        } else {
            self.write(Busy::List, window, cx)
        };
        cx.spawn(async move |this, cx| {
            if writing.await.is_none() {
                return;
            }
            let Ok(asking) = this.update(cx, |this, cx| this.catalog.update(cx, |catalog, cx| catalog.load_live(&provider.id, address, cx))) else { return };
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                this.list_error = answer.err().map(|why| format!("Không lấy được danh sách model: {why}").into());
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn clear_key(&mut self, var: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = Some(Busy::Clear);
        self.write_error = None;
        let state = self.state.read(cx);
        let (backend, var) = (state.backend().clone(), var.to_owned());
        let clearing = state.run(async move { backend.clear_model_key(var).await });
        cx.spawn_in(window, async move |this, cx| {
            let cleared = clearing.await;
            let Ok(checking) = this.update(cx, |this, cx| {
                this.write_error = cleared.err().map(|why| format!("Không xóa được giá trị đã lưu: {why}").into());
                this.state.update(cx, |state, cx| state.check_model(cx));
                this.ask_keys(cx)
            }) else {
                return;
            };
            let check = checking.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                this.check = Some(check);
                this.name_boxes(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    // ---------- What shows ----------

    fn core_problem(&self, why: &SharedString, cx: &App) -> AnyElement {
        let text = match self.state.read(cx).core() {
            CoreStatus::Missing(_) => {
                format!("Không tìm thấy lõi dịch twinlex. {why} Cài lõi bằng lệnh {} rồi bấm Thử lại, hoặc chọn lõi trong Cài đặt.", crate::shell::INSTALL_COMMAND)
            }
            _ => format!("Không tải được danh sách nhà cung cấp AI: {why}. Kiểm tra lõi dịch và mạng rồi bấm Thử lại."),
        };
        let retry = Button::new("retry-catalog").outline().small().label("Thử lại").on_click(|_, _, cx| Catalog::global(cx).update(cx, |catalog, cx| catalog.retry(cx)));
        v_flex().id("catalog-failed").test_support().items_start().gap_2().child(Alert::error("why", text)).child(retry).into_any_element()
    }

    /// Why no model can be listed, or something worth knowing about the list.
    fn model_hint(&self, provider: &ProviderInfo, cx: &App) -> Option<String> {
        let account = is_account(provider);
        if account && !Accounts::global(cx).read(cx).signed_in(&provider.id) {
            return Some(format!("Đăng nhập {} để xem các model dùng được.", provider.label));
        }
        let hint = match self.catalog.read(cx).models(&provider.id) {
            Load::Idle | Load::Loading => Some("Đang tải gợi ý model…".into()),
            Load::Failed(why) => Some(format!("Không tải được gợi ý model ({why}). Bạn vẫn gõ được tên model.")),
            Load::Ready(list) if list.models.is_empty() && provider.live && !account => {
                Some("Chưa có gợi ý cho nhà cung cấp này: gõ tên model, hoặc bấm Lưu và tải danh sách model.".into())
            }
            Load::Ready(list) if list.models.is_empty() => Some("Chưa có gợi ý cho nhà cung cấp này: gõ tên model.".into()),
            Load::Ready(list) if account => Some(format!("Tài khoản này dùng được {} model.", list.models.len())),
            Load::Ready(list) if list.live => Some(format!("Đã tải {} model mới nhất.", list.models.len())),
            Load::Ready(_) => None,
        };
        let server = provider.needs_base_url.then(|| "Ghi đúng tên model trên máy chủ.".to_owned());
        Some(hint.into_iter().chain(server).collect::<Vec<_>>().join(" ")).filter(|hint| !hint.is_empty())
    }

    fn model_field(&self, provider: &ProviderInfo, cx: &App) -> Field {
        let busy = self.busy.is_some();
        let listed = self.listed.models.as_ref().is_some_and(|models| !models.is_empty());
        let control = if listed {
            Select::new(&self.model_select)
                .id("model-list")
                .accessibility_label("Model dịch")
                .placeholder("Chọn model")
                .search_placeholder("Tìm model")
                .disabled(busy)
                .into_any_element()
        } else {
            Input::new(&self.model_input).id("model-name").aria_label("Model dịch").disabled(busy).into_any_element()
        };
        let plan = plan_of(Some(&format!("{}/x", provider.prefix))).filter(|_| is_account(provider) && Accounts::global(cx).read(cx).signed_in(&provider.id));
        let (hint, list_error) = (self.model_hint(provider, cx), self.list_error.clone());
        field()
            .label("Model dịch")
            .description_fn(move |_, cx| {
                let plan = plan.map(|plan| {
                    let usage = plan.usage_url.map(|url| Link::new("plan-usage").href(url).child("Quản lý mức dùng"));
                    h_flex().gap_1().child(format!("Đang dùng gói {}.", plan.name)).children(usage)
                });
                let error = list_error.clone().map(|why| div().text_color(cx.theme().danger).child(why));
                v_flex().children(hint.clone()).children(plan).children(error)
            })
            .when_some(self.model_error(cx), Field::error)
            .child(control)
    }

    fn key_field(&self, at: usize, provider: &ProviderInfo, cx: &mut Context<Self>) -> Field {
        let (key, input, _) = &self.boxes[at];
        let single = self.boxes.len() == 1;
        let optional = provider.required_sets.is_empty();
        let busy = self.busy.is_some();
        let label: SharedString = match (single, optional) {
            (true, true) => "API key (không bắt buộc)".into(),
            (true, false) => "API key".into(),
            _ => key.label.clone().into(),
        };
        let (saved, var, form, name) = (self.has_saved(&key.name), key.name.clone(), cx.weak_entity(), label.clone());
        let help = (single && optional).then(|| format!("Ollama, LM Studio thường không cần key. {KEPT}")).or_else(|| single.then(|| KEPT.to_owned()));
        field()
            .label_fn(move |_, _| {
                let (form, var) = (form.clone(), var.clone());
                let clear = move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                    let _ = form.update(cx, |form, cx| form.clear_key(&var, window, cx));
                };
                h_flex().gap_2().child(label.clone()).when(saved, |row| {
                    row.child(Tag::secondary().small().child(if single { "Đã lưu key" } else { "Đã lưu" })).child(
                        Button::new(("clear-key", at))
                            .ghost()
                            .xsmall()
                            .label(if single { "Xóa key" } else { "Xóa" })
                            .accessibility_label(format!("Xóa {label}"))
                            .disabled(busy)
                            .on_click(clear),
                    )
                })
            })
            .when_some(help, |field, help| field.description(help))
            .child(Input::new(input).id(("key", at)).aria_label(name).disabled(busy))
    }

    /// Where to get the key when the ordinary one is not the right one, or when the user may already have paid for it.
    fn key_hint(provider: &ProviderInfo) -> Option<(String, &'static str, &'static str)> {
        let plan = plan_of(Some(&format!("{}/x", provider.prefix))).filter(|_| !is_account(provider));
        if let Some((plan, url)) = plan.and_then(|plan| Some((plan, plan.key_url?))) {
            let text = format!("Phải dùng key riêng của gói {}; key API thường của hãng không tính vào gói.", plan.name);
            return Some((text, "Lấy key của gói", url));
        }
        CREDITS.iter().find(|(id, ..)| *id == provider.id).map(|(_, text, url)| ((*text).to_owned(), "Cách nhận", *url))
    }

    fn connection_line(&self, cx: &App) -> Option<AnyElement> {
        let theme = cx.theme();
        let line = div().id("connection").test_support().text_sm();
        Some(match &self.connection {
            Load::Idle => return None,
            Load::Loading => line.text_color(theme.muted_foreground).child("Đang gửi một yêu cầu rất ngắn tới model…"),
            Load::Failed(why) => line.text_color(theme.danger).child(format!("Không kiểm được kết nối: {why}")),
            Load::Ready(c) if c.ok => {
                let seconds = c.seconds.map_or_else(|| "?".into(), |s| format!("{s:.1}").replace('.', ","));
                line.text_color(theme.success).child(format!("{} phản hồi sau {seconds} giây.", c.model.as_deref().unwrap_or("Model")))
            }
            Load::Ready(c) => line.text_color(theme.danger).child(format!("Model không phản hồi: {}", c.error.as_deref().unwrap_or("không rõ lỗi"))),
        }
        .into_any_element())
    }

    fn buttons(&self, provider: &ProviderInfo, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let account = is_account(provider);
        let signed_out = account && !Accounts::global(cx).read(cx).signed_in(&provider.id);
        let blocked = self.busy.is_some() || signed_out;
        let problem = self.problem(cx).is_some();
        let list = (account || provider.live).then(|| {
            Button::new("list-models")
                .outline()
                .small()
                .label(if account { "Lấy lại danh sách" } else { "Lưu và tải danh sách model" })
                .loading(self.busy == Some(Busy::List))
                .disabled(blocked || !account && problem)
                .on_click(cx.listener(|this, _, window, cx| this.list_models(window, cx)))
        });
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("check-model")
                    .outline()
                    .small()
                    .label("Lưu và kiểm tra")
                    .tooltip("Lưu ngay, rồi gửi một câu rất ngắn để xem model có trả lời không")
                    .loading(self.busy == Some(Busy::Check))
                    .disabled(blocked || problem)
                    .on_click(cx.listener(|this, _, window, cx| this.save_and_check(window, cx))),
            )
            .children(list)
    }
}

impl Render for ModelForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = v_flex().w_full().gap_4();
        match self.catalog.read(cx).providers() {
            Load::Ready(_) => {}
            Load::Failed(why) => return body.child(self.core_problem(why, cx)),
            _ => {
                let quiet = cx.theme().muted_foreground;
                let text = h_flex().gap_2().text_xs().text_color(quiet).child(Spinner::new().xsmall()).child("Đang tải danh sách nhà cung cấp, lần đầu có thể mất một lúc…");
                return body.child(text).child(Skeleton::new().w_full().h(px(32.0))).child(Skeleton::new().w_full().h(px(32.0)));
            }
        }
        let provider = self.provider(cx).cloned();
        let state = self.state.read(cx);
        let legacy = settings::is_legacy_env_file(state.settings().env_file.as_deref(), &state.backend().model_config_path().path);
        let busy = self.busy.is_some();
        let choose = Select::new(&self.provider_select)
            .id("model-provider")
            .accessibility_label("Nhà cung cấp")
            .placeholder("Chọn nhà cung cấp")
            .search_placeholder("Tìm nhà cung cấp")
            .disabled(busy);
        let mut form = v_form().child(field().label("Nhà cung cấp").child(choose));
        let body = body.when(legacy, |body| body.child(Alert::info("legacy", LEGACY_ENV_NOTICE)));
        let Some(provider) = provider else { return body.child(form) };
        if provider.needs_base_url {
            let error = self.address_error(cx).filter(|_| !self.address(cx).is_empty());
            form = form.child(
                field()
                    .label("Địa chỉ máy chủ")
                    .description("Ollama, LM Studio, vLLM… Thường kết thúc bằng /v1.")
                    .when_some(error, Field::error)
                    .child(Input::new(&self.address_input).id("api-base").aria_label("Địa chỉ máy chủ").disabled(busy)),
            );
        }
        if is_account(&provider) {
            form = form.child(field().label("Tài khoản").child(account_row(&provider.id, cx)));
        }
        form = form.child(self.model_field(&provider, cx));
        let single = self.boxes.len() == 1;
        if self.boxes.len() > 1 {
            // In the words of the boxes: "Access key ID và Secret access key; hoặc Bedrock API key".
            let needed = missing_vars(&provider, &[]).unwrap_or_default();
            let text = format!("Cần điền: {needed}. Các ô khác không bắt buộc. {KEPT}");
            form = form.child(field().child(div().text_xs().text_color(cx.theme().muted_foreground).child(text)));
        }
        for at in 0..self.boxes.len() {
            form = form.child(self.key_field(at, &provider, cx));
        }
        let hint = Self::key_hint(&provider).filter(|_| single || !self.boxes.is_empty());
        let theme = cx.theme();
        let hint = hint.map(|(text, words, url)| v_flex().text_xs().text_color(theme.muted_foreground).child(text).child(Link::new("key-link").href(url).child(words)));
        let notices = self.notices(cx).into_iter().map(|notice| match notice {
            Notice::Error(text) => div().text_sm().text_color(theme.danger).child(text),
            Notice::Warning(text) => div().text_xs().text_color(theme.muted_foreground).child(text),
        });
        let notices = v_flex().id("model-notices").gap_1().children(notices);
        let write_error = self.write_error.clone().map(|why| div().text_sm().text_color(theme.danger).child(why));
        let connection = self.connection_line(cx);
        body.child(form).children(hint).child(notices).children(write_error).child(v_flex().gap_2().child(self.buttons(&provider, cx)).children(connection))
    }
}
