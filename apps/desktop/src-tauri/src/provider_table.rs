//! The provider table of the core's catalog (`twinlex catalog`): which providers there are, which variables configure them, who pays.
//!
//! The app keeps no list of its own. The table is loaded from the core the first time something needs it and kept for the session; every
//! catalog the settings screen fetches replaces it. `env_check` uses it to tell whether a model has its key, `model_config` to decide which
//! variables may be written to the managed file.

use crate::contracts::model_catalog::{ModelCatalog, ProviderInfo};
use crate::core_locator;
use crate::model_config::{run_catalog, CatalogRequest, API_BASE_VAR, CUSTOM_KEY_VAR};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

pub type Providers = Arc<Vec<ProviderInfo>>;

#[derive(Default)]
pub struct ProviderTable(Mutex<Option<Providers>>);

impl ProviderTable {
    /// The table, loaded from the core at `core_path` (or the one found on this machine) if there is none yet. Callers that arrive while it is
    /// loading wait for that one load; a failure is not kept.
    pub async fn get(&self, core_path: Option<String>) -> Result<Providers, String> {
        let mut slot = self.0.lock().await;
        if let Some(providers) = slot.as_ref() {
            return Ok(providers.clone());
        }
        let locate = move || core_locator::locate(core_path.map(PathBuf::from).as_deref());
        let core = tauri::async_runtime::spawn_blocking(locate).await.map_err(|e| e.to_string())??;
        let providers = parse(run_catalog(&core, &CatalogRequest::default(), None).await?)?;
        Ok(slot.insert(providers).clone())
    }

    /// Keeps the table of a catalog that was just fetched. One in a shape this app does not know is left for the web UI to report.
    pub async fn remember(&self, catalog: &serde_json::Value) {
        if let Ok(providers) = parse(catalog.clone()) {
            *self.0.lock().await = Some(providers);
        }
    }
}

fn parse(catalog: serde_json::Value) -> Result<Providers, String> {
    let catalog: ModelCatalog = serde_json::from_value(catalog).map_err(|e| format!("Danh mục model của lõi sai dạng ({e})."))?;
    Ok(Arc::new(catalog.providers))
}

/// The provider of a model name; one without a slash is OpenAI's (`config.provider_of`).
pub fn provider_of<'a>(providers: &'a [ProviderInfo], model: &str) -> Option<&'a ProviderInfo> {
    let prefix = model.split_once('/').map_or("openai", |(prefix, _)| prefix);
    providers.iter().find(|p| p.prefix == prefix)
}

/// Whether `name` is a variable that configures a provider. The managed file is made of `NAME=value` lines, so the name also has to be a
/// plain variable name, and none of the core's own settings can be written this way.
pub fn is_provider_var(providers: &[ProviderInfo], name: &str) -> bool {
    let plain = name.starts_with(|c: char| c.is_ascii_uppercase()) && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let own = name == API_BASE_VAR || (name.starts_with("TWINLEX_") && name != CUSTOM_KEY_VAR);
    plain && !own && providers.iter().any(|p| p.fields.iter().any(|f| f.name == name))
}

/// One provider of a test table.
#[cfg(test)]
pub fn test_provider(prefix: &str, auth: &str, secret: &[&str], plain: &[&str], required_sets: &[&[&str]]) -> ProviderInfo {
    let field = |name: &&str, secret: bool| serde_json::json!({ "name": name, "label": name, "secret": secret });
    let fields: Vec<_> = secret.iter().map(|n| field(n, true)).chain(plain.iter().map(|n| field(n, false))).collect();
    serde_json::from_value(serde_json::json!({
        "id": prefix, "label": format!("Nhà {prefix}"), "prefix": prefix, "auth": auth, "billing": if auth == "account" { "plan" } else { "api" },
        "fields": fields, "required_sets": required_sets, "needs_base_url": prefix == "other", "default_model": null, "live": true,
    }))
    .unwrap()
}

/// One of each kind of provider: one key, several variables, an account, the self-chosen server.
#[cfg(test)]
pub fn sample_table() -> Vec<ProviderInfo> {
    let keyed = |prefix: &str, var: &str| test_provider(prefix, "api_key", &[var], &[], &[&[var]]);
    vec![
        keyed("openrouter", "OPENROUTER_API_KEY"),
        keyed("openai", "OPENAI_API_KEY"),
        keyed("anthropic", "ANTHROPIC_API_KEY"),
        keyed("gemini", "GEMINI_API_KEY"),
        keyed("huggingface", "HF_TOKEN"),
        test_provider(
            "amazon-bedrock",
            "api_key",
            &["AWS_BEARER_TOKEN_BEDROCK", "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY"],
            &["AWS_REGION"],
            &[&["AWS_BEARER_TOKEN_BEDROCK"], &["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY"]],
        ),
        test_provider("claude", "account", &[], &[], &[]),
        test_provider("other", "none", &[CUSTOM_KEY_VAR], &[], &[]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_read_from_the_catalog_the_contract_describes() {
        let catalog = include_str!("../../../../packages/contracts/corpus/model-catalog/providers.json");
        let providers = parse(serde_json::from_str(catalog).unwrap()).unwrap();
        assert!(is_provider_var(&providers, "ANTHROPIC_API_KEY") && is_provider_var(&providers, "GOOGLE_CLOUD_PROJECT"));
        assert!(is_provider_var(&providers, CUSTOM_KEY_VAR));
        assert_eq!(provider_of(&providers, "claude/claude-x").unwrap().id, "claude");
        assert!(parse(serde_json::json!({ "providers": [{ "id": "x" }] })).is_err());
    }

    #[test]
    fn only_names_in_the_table_are_provider_variables_and_never_the_cores_own_settings() {
        let table = [test_provider("x", "api_key", &["X_API_KEY", "TWINLEX_MODEL", "TWINLEX_API_BASE", "a b", "lower"], &[], &[])];
        assert!(is_provider_var(&table, "X_API_KEY"));
        for name in ["PATH", "Y_API_KEY", "TWINLEX_MODEL", "TWINLEX_API_BASE", "a b", "lower", ""] {
            assert!(!is_provider_var(&table, name), "{name}");
        }
    }

    #[test]
    fn a_name_without_a_slash_is_openai() {
        let table = sample_table();
        assert_eq!(provider_of(&table, "gpt-x").unwrap().id, "openai");
        assert!(provider_of(&table, "bedrock/x").is_none(), "tên khác của nhà cung cấp do cổng model nhận");
    }

    #[tokio::test]
    async fn a_fetched_catalog_becomes_the_table_and_a_broken_one_does_not_replace_it() {
        let table = ProviderTable::default();
        let catalog = serde_json::json!({ "providers": sample_table(), "provider": null, "models": null, "source": null });
        table.remember(&catalog).await;
        table.remember(&serde_json::json!({ "providers": "hỏng" })).await;
        assert_eq!(table.get(Some("/không/có/lõi".into())).await.unwrap().len(), sample_table().len(), "không cần chạy lõi");
    }
}
