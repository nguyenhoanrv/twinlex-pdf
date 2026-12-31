//! Choosing the model where a translation starts: a list of what is ready to use, and the whole form for another AI. Choosing here is the same
//! as choosing in Settings.

use std::sync::Arc;

use desktop_core::contracts::model_catalog::ModelInfo;
use desktop_core::model_config::SaveRequest;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::searchable_list::{SearchableGroup, SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, FontWeight, SharedString, Subscription, Window, div};

use super::plans::plan_of;
use crate::models::accounts::Accounts;
use crate::models::catalog::{Catalog, is_plan, short_model};
use crate::models::form::{ModelForm, Offer};
use crate::state::AppState;
use crate::toasts::Message;

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Model { provider: String, model: String },
    /// Set up another AI.
    Add,
}

#[derive(Clone, Debug)]
pub struct PickItem {
    pick: Pick,
    title: SharedString,
}

impl SearchableListItem for PickItem {
    type Value = Pick;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Pick {
        &self.pick
    }

    fn matches(&self, query: &str) -> bool {
        // The way to another AI is always there.
        self.pick == Pick::Add || self.title.to_lowercase().contains(&query.to_lowercase())
    }
}

type PickList = SearchableVec<SearchableGroup<PickItem>>;

pub struct ModelChoice {
    state: Entity<AppState>,
    catalog: Entity<Catalog>,
    select: Entity<SelectState<PickList>>,
    /// What the list shows: the provider's id and name, and its models.
    listed: Vec<(String, SharedString, Vec<String>)>,
    /// The form for another AI, in place of everything else in the dialog.
    form: Option<(Entity<ModelForm>, Subscription)>,
    _subscriptions: Vec<Subscription>,
}

impl ModelChoice {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (state, catalog, accounts) = (AppState::global(cx), Catalog::global(cx), Accounts::global(cx));
        catalog.update(cx, |catalog, cx| catalog.load(cx));
        accounts.update(cx, Accounts::show);
        let select = cx.new(|cx| SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true));
        let subscriptions = vec![
            cx.observe_in(&state, window, |this, _, window, cx| this.follow(window, cx)),
            cx.observe_in(&catalog, window, |this, _, window, cx| this.follow(window, cx)),
            cx.observe_in(&accounts, window, |this, _, window, cx| this.follow(window, cx)),
            cx.subscribe_in(&select, window, |this, _, SelectEvent::Confirm(pick): &SelectEvent<PickList>, window, cx| {
                if let Some(pick) = pick.clone() {
                    this.pick(pick, window, cx);
                }
            }),
        ];
        let mut choice = Self { state, catalog, select, listed: Vec::new(), form: None, _subscriptions: subscriptions };
        choice.follow(window, cx);
        choice
    }

    /// The provider and the model of the settings, when the app keeps the keys itself.
    fn chosen(&self, cx: &App) -> Option<(String, String)> {
        let state = self.state.read(cx);
        state.env_file()?;
        let settings = state.settings();
        Some((settings.provider.clone()?, settings.model.clone())).filter(|(_, model)| !model.is_empty())
    }

    /// Lists what is ready, as it is known now.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let chosen = self.chosen(cx);
        let saved = self.state.read(cx).model_check().map(|check| check.key_vars_present.clone()).unwrap_or_default();
        let ready: Vec<_> = {
            let catalog = self.catalog.read(cx);
            let ready = catalog.ready_providers(chosen.as_ref().map(|(id, _)| id.as_str()), &saved, cx);
            ready.into_iter().map(|p| (p.id.clone(), if is_plan(p) { format!("{} (dùng gói)", p.label) } else { p.label.clone() })).collect()
        };
        for (id, _) in &ready {
            self.catalog.update(cx, |catalog, cx| catalog.load_models(id, cx));
        }
        let catalog = self.catalog.read(cx);
        let listed: Vec<_> = ready
            .into_iter()
            .map(|(id, label)| {
                let models: Option<Arc<[ModelInfo]>> = catalog.models(&id).ready().map(|list| list.models.clone());
                let mut names: Vec<String> = models.iter().flat_map(|all| all.iter()).filter(|m| m.chat != Some(false)).map(|m| m.id.clone()).collect();
                // The chosen model is there also when the provider's list does not have it.
                if let Some((_, model)) = chosen.as_ref().filter(|(provider, model)| *provider == id && !names.contains(model)) {
                    names.insert(0, model.clone());
                }
                (id, SharedString::from(label), names)
            })
            .collect();
        let pick = chosen.map(|(provider, model)| Pick::Model { provider, model });
        if self.listed != listed || self.select.read(cx).selected_value().is_none() {
            let groups = listed.iter().filter(|(.., models)| !models.is_empty()).map(|(id, label, models)| {
                let item = |model: &String| PickItem { pick: Pick::Model { provider: id.clone(), model: model.clone() }, title: short_model(model).to_owned().into() };
                SearchableGroup::new(label.clone()).items(models.iter().map(item))
            });
            let add = SearchableGroup::new("Khác").item(PickItem { pick: Pick::Add, title: "Thêm AI khác…".into() });
            let groups: Vec<_> = groups.chain([add]).collect();
            self.select.update(cx, |select, cx| select.set_items(SearchableVec::new(groups), window, cx));
            self.listed = listed;
            self.show(pick, window, cx);
        } else if self.select.read(cx).selected_value() != pick.as_ref() {
            self.show(pick, window, cx);
        }
    }

    fn show(&self, pick: Option<Pick>, window: &mut Window, cx: &mut Context<Self>) {
        self.select.update(cx, |select, cx| match &pick {
            Some(pick) => select.set_selected_value(pick, window, cx),
            None => select.set_selected_index(None, window, cx),
        });
    }

    fn pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        let Pick::Model { provider, model } = pick else {
            let form = cx.new(|cx| ModelForm::new(Offer::All, window, cx));
            let changes = cx.observe(&form, |_, _, cx| cx.notify());
            self.form = Some((form, changes));
            let chosen = self.chosen(cx).map(|(provider, model)| Pick::Model { provider, model });
            self.show(chosen, window, cx);
            cx.notify();
            return;
        };
        let own_address = self.catalog.read(cx).provider(&provider).is_some_and(|p| p.needs_base_url);
        let state = self.state.read(cx);
        let api_base = state.settings().api_base.clone().filter(|_| own_address);
        if state.env_file().is_some() {
            self.state.update(cx, |state, cx| state.change_settings(cx, |s| (s.provider, s.model, s.api_base) = (Some(provider), model, api_base)));
            return;
        }
        // Nothing is set up in the app's own file yet: an account that was signed in to but never saved, or an older app's file.
        let backend = state.backend().clone();
        let saving = state.run(async move { backend.save_model_config(SaveRequest::default()).await });
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving.await;
            let _ = this.update_in(cx, |this, window, cx| match saved {
                Ok(saved) => this.state.update(cx, |state, cx| {
                    state.change_settings(cx, |s| (s.env_file, s.provider, s.model, s.api_base) = (Some(saved.path), Some(provider), model, api_base));
                }),
                Err(why) => Message::error(why).title("Không lưu được cấu hình model").show(window, cx),
            });
        })
        .detach();
    }

    /// The form for another AI, while it is open.
    pub fn form(&self) -> Option<&Entity<ModelForm>> {
        self.form.as_ref().map(|(form, _)| form)
    }

    pub fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        cx.notify();
    }

    /// The buttons under the form.
    pub fn form_footer(&self, cx: &mut Context<Self>) -> Option<DialogFooter> {
        let form = self.form()?.read(cx);
        let disabled = form.is_busy() || form.problem(cx).is_some();
        let use_it = cx.listener(|this, _, window, cx| {
            let Some(form) = this.form().cloned() else { return };
            let saving = form.update(cx, |form, cx| form.save(window, cx));
            cx.spawn(async move |this, cx| {
                if saving.await.is_some() {
                    let _ = this.update(cx, |this, cx| this.close_form(cx));
                }
            })
            .detach();
        });
        Some(
            DialogFooter::new()
                .child(Button::new("model-form-back").outline().label("Quay lại").on_click(cx.listener(|this, _, _, cx| this.close_form(cx))))
                .child(Button::new("use-model").primary().label("Dùng model này").disabled(disabled).on_click(use_it)),
        )
    }
}

impl Render for ModelChoice {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (provider, model) = self.chosen(cx).unzip();
        let label = provider.and_then(|id| self.catalog.read(cx).provider(&id).map(|p| p.label.clone())).unwrap_or_default();
        let who = if plan_of(model.as_deref()).is_some() { format!("{label} (dùng gói)") } else { label };
        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child("Model dịch"))
                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(who)),
            )
            .child(Select::new(&self.select).id("translate-model").accessibility_label("Model dịch").placeholder("Chọn model").search_placeholder("Tìm model"))
    }
}
