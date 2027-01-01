//! The providers and their models, from the core. Asking may have to start the core first, so the answers are kept while the app runs.
//! Nothing here knows a provider by name: the table is the core's.

use std::collections::HashMap;
use std::sync::Arc;

use desktop_core::contracts::model_catalog::{ModelCatalog, ModelCatalogSource, ModelInfo, ProviderInfo, ProviderInfoAuth, ProviderInfoBilling};
use desktop_core::model_config::CatalogRequest;
use desktop_core::settings::missing_vars;
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Global, SharedString, Subscription, Task};

use super::Load;
use super::accounts::Accounts;
use crate::state::AppState;

#[derive(Clone, Debug, PartialEq)]
pub struct ModelList {
    pub models: Arc<[ModelInfo]>,
    /// From the provider itself, not the list that comes with the app.
    pub live: bool,
}

pub struct Catalog {
    state: Entity<AppState>,
    /// The core that was asked.
    core: Option<String>,
    providers: Load<Arc<[ProviderInfo]>>,
    models: HashMap<String, Load<ModelList>>,
    /// The number of the last question about each provider's models: only its answer counts.
    asking: HashMap<String, usize>,
    asked: usize,
    _core_changes: Subscription,
}

struct GlobalCatalog(Entity<Catalog>);

impl Global for GlobalCatalog {}

pub fn is_account(provider: &ProviderInfo) -> bool {
    provider.auth == ProviderInfoAuth::Account
}

pub fn is_plan(provider: &ProviderInfo) -> bool {
    provider.billing == ProviderInfoBilling::Plan
}

impl Catalog {
    pub(super) fn init(cx: &mut App) {
        let state = AppState::global(cx);
        let catalog = cx.new(|cx| {
            let core = state.read(cx).settings().core_path.clone();
            let changes = cx.observe(&state, |this: &mut Self, state, cx| {
                let core = &state.read(cx).settings().core_path;
                if *core != this.core {
                    this.core = core.clone();
                    this.models.clear();
                    this.asking.clear();
                    let shown = !matches!(this.providers, Load::Idle);
                    this.providers = Load::Idle;
                    if shown {
                        this.load(cx);
                    }
                }
            });
            Self { state, core, providers: Load::Idle, models: HashMap::new(), asking: HashMap::new(), asked: 0, _core_changes: changes }
        });
        cx.set_global(GlobalCatalog(catalog));
    }

    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalCatalog>().0.clone()
    }

    pub fn providers(&self) -> &Load<Arc<[ProviderInfo]>> {
        &self.providers
    }

    pub fn provider(&self, id: &str) -> Option<&ProviderInfo> {
        self.providers.ready()?.iter().find(|p| p.id == id)
    }

    pub fn models(&self, provider: &str) -> &Load<ModelList> {
        self.models.get(provider).unwrap_or(&Load::Idle)
    }

    fn ask(&self, provider: Option<&str>, live: bool, base_url: Option<String>, cx: &App) -> impl Future<Output = Result<ModelCatalog, String>> + use<> {
        let request = CatalogRequest { provider: provider.map(str::to_owned), live, base_url, core_path: self.core.clone() };
        let state = self.state.read(cx);
        let backend = state.backend().clone();
        state.run(async move {
            let catalog = backend.fetch_catalog(request).await?;
            serde_json::from_value(catalog).map_err(|e| format!("Danh mục model của lõi sai dạng ({e})."))
        })
    }

    /// Gets the providers unless they are there.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        if matches!(self.providers, Load::Loading | Load::Ready(_)) {
            return;
        }
        self.providers = Load::Loading;
        let (core, asking) = (self.core.clone(), self.ask(None, false, None, cx));
        cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                if this.core == core {
                    this.providers = match answer {
                        Ok(catalog) => Load::Ready(catalog.providers.into()),
                        Err(why) => Load::Failed(why.into()),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Gets the models of a provider unless they are there. An account that is not signed in has none.
    pub fn load_models(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(provider) = self.provider(id) else { return };
        let account = is_account(provider);
        if matches!(self.models(id), Load::Loading | Load::Ready(_)) || account && !Accounts::global(cx).read(cx).signed_in(id) {
            return;
        }
        // An account only has the live list: what it may use.
        self.fetch_models(id, account, None, cx).detach();
    }

    /// Asks the provider itself for its models, with the saved key. The list that was there stays when it does not answer.
    pub fn load_live(&mut self, id: &str, base_url: Option<String>, cx: &mut Context<Self>) -> Task<Result<(), SharedString>> {
        self.fetch_models(id, true, base_url, cx)
    }

    fn fetch_models(&mut self, id: &str, live: bool, base_url: Option<String>, cx: &mut Context<Self>) -> Task<Result<(), SharedString>> {
        let before = self.models.insert(id.into(), Load::Loading).filter(|list| list.ready().is_some());
        self.asked += 1;
        let (asked, id) = (self.asked, id.to_owned());
        self.asking.insert(id.clone(), asked);
        let asking = self.ask(Some(&id), live, base_url, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let answer = asking.await.map_err(SharedString::from);
            let result = answer.as_ref().map(|_| ()).map_err(SharedString::clone);
            let _ = this.update(cx, |this, cx| {
                if this.asking.get(&id) != Some(&asked) {
                    return;
                }
                this.asking.remove(&id);
                let list = match answer {
                    Ok(catalog) => Load::Ready(ModelList { live: catalog.source == Some(ModelCatalogSource::Live), models: catalog.models.unwrap_or_default().into() }),
                    Err(why) => before.unwrap_or(Load::Failed(why)),
                };
                this.models.insert(id, list);
                cx.notify();
            });
            result
        })
    }

    /// Another account may have signed in.
    pub(super) fn forget_accounts(&mut self, cx: &mut Context<Self>) {
        let accounts: Vec<String> = self.providers.ready().into_iter().flat_map(|all| all.iter()).filter(|p| is_account(p)).map(|p| p.id.clone()).collect();
        self.models.retain(|id, _| !accounts.contains(id));
        self.asking.retain(|id, _| !accounts.contains(id));
        cx.notify();
    }

    /// Everything again, after a failure.
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        self.models.clear();
        self.asking.clear();
        self.providers = Load::Idle;
        self.load(cx);
    }

    /// The providers to translate with right away: the chosen one, accounts that are signed in, and those whose key is saved. A server of the
    /// user's own also needs its address, which only the chosen one has.
    pub fn ready_providers(&self, chosen: Option<&str>, saved: &[String], cx: &App) -> Vec<&ProviderInfo> {
        let accounts = Accounts::global(cx).read(cx);
        let ready = |p: &&ProviderInfo| {
            let has_key = || !p.needs_base_url && !p.required_sets.is_empty() && missing_vars(p, saved).is_none();
            chosen == Some(&p.id) || if is_account(p) { accounts.signed_in(&p.id) } else { has_key() }
        };
        self.providers.ready().into_iter().flat_map(|all| all.iter()).filter(ready).collect()
    }
}

/// USD per million tokens in and out, or why there is no price. Empty for a model of a plan.
pub fn price_text(model: &ModelInfo, plan: bool) -> String {
    let usd = |price: Option<f64>| {
        price.map_or_else(|| "?".into(), |price| format!("{price:.4}").trim_end_matches('0').trim_end_matches('.').replace('.', ","))
    };
    let price = match (model.price_in, model.price_out) {
        (None, None) if plan => None,
        (None, None) => Some("chưa biết giá".to_owned()),
        (input, output) => Some(format!("{} / {} USD mỗi triệu token", usd(input), usd(output))),
    };
    let no_chat = (model.chat == Some(false)).then(|| "không phải model trò chuyện".to_owned());
    price.into_iter().chain(no_chat).collect::<Vec<_>>().join(" · ")
}

/// The last part of a model name, which is what people recognize.
pub fn short_model(model: &str) -> &str {
    model.rsplit('/').find(|part| !part.is_empty()).unwrap_or(model)
}
