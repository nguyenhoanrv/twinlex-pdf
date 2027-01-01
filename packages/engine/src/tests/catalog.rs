//! The `catalog` command, with the real gateway and fake providers.

use serde_json::{Value, json};
use twinlex_contracts::model_catalog::ModelCatalog;

use super::support::{FakeServer, Reply, provider, refusing, variables};
use crate::commands::catalog::{Args, run};
use crate::json::line;
use crate::redact::redact;
use crate::settings::DEFAULT_MODEL;

const CUSTOM: &str = "custom-key-LIVETEST-0123456789";
const OPENAI: &str = "sk-openai-CANARY-0123456789abcdef";

fn parsed(text: &str) -> Value {
    assert!(!text.contains('\n'));
    let value: Value = serde_json::from_str(text).unwrap();
    serde_json::from_value::<ModelCatalog>(value.clone()).unwrap();
    assert_eq!(line(&value), text, "written as the Python core writes it");
    value
}

/// What the bundled list says, with every way out to the network closed.
async fn bundled(provider: Option<&str>) -> Value {
    let dead = [("HTTP_PROXY", "http://127.0.0.1:1"), ("HTTPS_PROXY", "http://127.0.0.1:1")];
    parsed(&run(&Args::new(provider, false, None, None), variables(&dead)).await.unwrap())
}

/// The list of a provider itself, with a configuration file of these lines.
async fn live(provider: &str, lines: &[&str], base_url: Option<&str>) -> Result<Value, String> {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), lines.join("\n")).unwrap();
    run(&Args::new(Some(provider), true, Some(file.path()), base_url), variables(&[])).await.map(|text| parsed(&text))
}

#[tokio::test]
async fn the_provider_table() {
    let out = bundled(None).await;
    assert!(["provider", "models", "source"].iter().all(|key| out[key].is_null()));
    let providers = out["providers"].as_array().unwrap();
    let ids: Vec<&str> = providers.iter().map(|provider| provider["id"].as_str().unwrap()).collect();
    assert_eq!(ids[..7], ["openrouter", "openai", "anthropic", "gemini", "deepseek", "groq", "mistral"]);
    assert_eq!(ids.last(), Some(&"other"));
    let of = |id: &str| providers.iter().find(|provider| provider["id"] == id).unwrap();
    assert_eq!(of("other")["fields"][0]["name"], "TWINLEX_CUSTOM_API_KEY");
    assert_eq!(of("openai")["fields"][0]["name"], "OPENAI_API_KEY");
    assert_eq!((&of("other")["auth"], &of("other")["needs_base_url"], &of("other")["default_model"]), (&json!("none"), &json!(true), &Value::Null));
    assert_eq!(of("openrouter")["default_model"], DEFAULT_MODEL);
    for provider in providers.iter().filter(|provider| provider["auth"] == "api_key") {
        assert!(provider["fields"].as_array().unwrap().iter().any(|field| field["secret"] == true), "{provider}");
        assert_ne!(provider["required_sets"], json!([]), "{provider}");
    }
    for id in ["claude", "chatgpt"] {
        assert_eq!((&of(id)["auth"], &of(id)["billing"], &of(id)["fields"]), (&json!("account"), &json!("plan"), &json!([])));
    }
    assert_eq!(of("anthropic")["auth"], "api_key");
}

#[tokio::test]
async fn bundled_models_have_prices_and_the_providers_prefix() {
    for id in ["openrouter", "openai", "anthropic", "gemini", "deepseek", "groq", "mistral"] {
        let out = bundled(Some(id)).await;
        assert_eq!((&out["source"], &out["provider"]), (&json!("registry"), &json!(id)));
        let provider = out["providers"].as_array().unwrap().iter().find(|provider| provider["id"] == id).unwrap();
        let models = out["models"].as_array().unwrap();
        let mut names: Vec<&str> = models.iter().map(|model| model["id"].as_str().unwrap()).collect();
        let prefix = format!("{}/", provider["prefix"].as_str().unwrap());
        assert!(names.iter().all(|name| name.starts_with(&prefix)) && models.iter().all(|model| model["chat"] == true), "{id}");
        let unpriced = models.iter().filter(|model| model["price_in"].is_null() || model["price_out"].is_null()).count();
        assert!(unpriced * 10 < models.len(), "{id}: {unpriced} of {} without a price", models.len());
        let default = models.iter().find(|model| model["id"] == provider["default_model"]).unwrap();
        assert!(default["price_in"].is_number(), "{id}");
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), models.len(), "{id}: no name twice");
    }
    let other = bundled(Some("other")).await;
    assert_eq!((&other["models"], &other["source"]), (&json!([]), &json!("registry")));
}

#[tokio::test]
async fn a_self_chosen_server_lists_its_models_and_gets_only_its_own_key() {
    let server = FakeServer::start(provider(None));
    let (openai, custom, base) = (format!("OPENAI_API_KEY={OPENAI}"), format!("TWINLEX_CUSTOM_API_KEY={CUSTOM}"), server.url("/v1"));
    let out = live("other", &[&openai, &custom], Some(&base)).await.unwrap();
    assert_eq!((&out["source"], &out["provider"]), (&json!("live"), &json!("other")));
    let model = |id: &str| out["models"].as_array().unwrap().iter().find(|model| model["id"] == id).unwrap();
    assert_eq!(out["models"].as_array().unwrap().len(), 3);
    assert!(model("other/openai/qwen2.5").is_object());
    assert_eq!((&model("other/nomic-embed-text")["chat"], &model("other/llama3.2")["chat"]), (&json!(false), &Value::Null));
    assert!(model("other/llama3.2")["price_in"].is_null());
    assert_eq!((server.paths(), server.auths()), (vec!["/v1/models".to_owned()], vec![format!("Bearer {CUSTOM}")]));
    live("other", &[&openai, "TWINLEX_CUSTOM_API_KEY="], Some(&base)).await.unwrap();
    assert_eq!(server.auths().last().unwrap(), "", "no key: no header, and not another provider's key");
}

#[tokio::test]
async fn errors() {
    let custom = format!("TWINLEX_CUSTOM_API_KEY={CUSTOM}");
    let refused = run(&Args::new(Some("khong-co"), false, None, None), variables(&[])).await.unwrap_err();
    assert!(refused.contains("khong-co"), "{refused}");
    let refused = run(&Args::new(None, true, None, None), variables(&[])).await.unwrap_err();
    assert_eq!(refused, "--live cần --provider");
    let refused = live("anthropic", &[&custom], None).await.unwrap_err();
    assert!(refused.contains("thiếu key ANTHROPIC_API_KEY"), "{refused}");
    let refused = live("other", &[&custom], None).await.unwrap_err();
    assert!(refused.contains("base URL"), "{refused}");

    let server = FakeServer::start(provider(None));
    let refused = live("other", &[&custom], Some(&server.url(""))).await.unwrap_err();
    assert!(refused.contains("404"), "a base URL without /v1: {refused}");
    let server = FakeServer::start(|_| Reply::json(200, &json!({"hello": "world"})));
    let refused = live("other", &[&custom], Some(&server.url(""))).await.unwrap_err();
    assert!(refused.contains("OpenAI"), "not a list of models: {refused}");
    let server = FakeServer::start(refusing);
    let refused = redact(&live("other", &[&custom], Some(&server.url(""))).await.unwrap_err());
    assert!(refused.contains("401") && refused.contains("***") && !refused.contains(CUSTOM), "{refused}");
    let refused = live("other", &[&custom], Some("http://127.0.0.1:1")).await.unwrap_err();
    assert!(!refused.trim().is_empty() && !refused.contains(CUSTOM), "{refused}");
}
