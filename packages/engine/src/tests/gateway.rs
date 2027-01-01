//! How the engine runs the model gateway, with the real executable: build it first (`npm run build --workspace @twinlex/gateway`).

use std::sync::Arc;

use serde_json::json;

use super::support::{FakeServer, provider, variables};
use crate::gateway::{CUSTOM_KEY_VAR, Gateways, NAMED_VARS};
use crate::llm::{Llm, Options};
use crate::redact::redact_secrets;
use crate::settings::Settings;

#[tokio::test]
async fn calls_at_the_same_time_share_one_process_and_a_dead_one_is_started_again() {
    let server = FakeServer::start(provider(None));
    let base = server.url("/v1");
    let gateways = Gateways::new(variables(&[]));
    let ask = || async {
        let llm = Llm::new(&gateways, "openai/stub", Some(&base), 0.0, 3).unwrap();
        llm.complete(&[json!({"role": "user", "content": "thử"})], Options::default()).await.unwrap().0
    };
    assert_eq!(tokio::join!(ask(), ask(), ask(), ask()), ("xin chào".into(), "xin chào".into(), "xin chào".into(), "xin chào".into()));
    let first = gateways.connect("openai/stub", Some(&base)).await.unwrap();
    assert_eq!(gateways.running_count().await, 1);
    assert_eq!(redact_secrets(&format!("x {} y", first.token)), "x *** y");
    gateways.kill_all().await;
    assert_eq!(ask().await, "xin chào");
    assert_ne!(gateways.connect("openai/stub", Some(&base)).await.unwrap().token, first.token);
    gateways.close().await;
    assert_eq!(gateways.running_count().await, 0);
}

#[tokio::test]
async fn the_environment_holds_only_what_the_call_needs() {
    let (openai, groq) = ("sk-openai-0123456789", "gsk-0123456789");
    let given = [
        ("OPENAI_API_KEY", openai),
        ("GROQ_API_KEY", "DIEN-KEY"),
        ("MAY_NAY_SECRET", "khong-lien-quan"),
        ("TWINLEX_PROVIDER_SORT", "price"),
    ];
    let gateways = Gateways::new(variables(&given));
    let env = gateways.environment("openai/gpt-4o", None).await.unwrap();
    assert_eq!(env.get(NAMED_VARS), Some("OPENAI_API_KEY"), "only names with a real value");
    assert_eq!((env.get("OPENAI_API_KEY"), env.get("TWINLEX_PROVIDER_SORT")), (Some(openai), Some("price")));
    assert!(!["GROQ_API_KEY", "MAY_NAY_SECRET", CUSTOM_KEY_VAR].iter().any(|name| env.contains(name)));
    let first = gateways.connect("openai/gpt-4o", None).await.unwrap();
    assert_eq!(gateways.connect("groq/x", None).await.unwrap().token, first.token, "the same keys share a gateway");

    let gateways = Gateways::new(variables(&[("OPENAI_API_KEY", openai), ("GROQ_API_KEY", groq), (CUSTOM_KEY_VAR, "key-rieng-0123")]));
    let env = gateways.environment("openai/llama", Some("http://127.0.0.1:1/v1")).await.unwrap();
    assert_eq!((env.get(CUSTOM_KEY_VAR), env.get(NAMED_VARS)), (Some("key-rieng-0123"), Some("")));
    assert!(!env.iter().any(|(_, value)| value == openai || value == groq), "no provider's key for a self-chosen server");
    gateways.connect("openai/gpt-4o", None).await.unwrap();
    gateways.connect("openai/llama", Some("http://127.0.0.1:1/v1")).await.unwrap();
    assert_eq!(gateways.running_count().await, 2, "another environment needs another gateway");
}

#[tokio::test]
async fn a_model_its_provider_switched_off_goes_on_with_its_successor() {
    let mut env = variables(&[("DEEPSEEK_API_KEY", "sk-deepseek-0123456789"), ("TWINLEX_MODEL", "deepseek/deepseek-chat")]);
    let settings = Settings::from_variables(&mut env, None).unwrap();
    assert_eq!(settings.models(), ["deepseek/deepseek-flash"], "in all three roles");
    let catalog = Gateways::new(env.clone()).command(&["catalog", "--provider=deepseek"], None).await.unwrap();
    let successor = catalog["models"].as_array().unwrap().iter().find(|model| model["id"] == "deepseek/deepseek-flash").unwrap();
    assert!(successor["price_in"].is_number());
    env.set("TWINLEX_API_BASE", "http://127.0.0.1:1/v1");
    assert_eq!(Settings::from_variables(&mut env, None).unwrap().models(), ["deepseek/deepseek-chat"], "another server's own name");
    let openrouter = "openrouter/deepseek/deepseek-chat";
    assert_eq!(Settings::from_variables(&mut variables(&[]), Some(openrouter)).unwrap().models(), [openrouter]);
}

#[tokio::test]
async fn a_model_of_an_account_needs_its_sign_in_and_never_falls_back_to_a_key() {
    let folder = tempfile::tempdir().unwrap();
    let accounts = folder.path().join("accounts.json");
    let given = [
        ("ANTHROPIC_API_KEY", "sk-ant-0123456789"),
        ("OPENAI_API_KEY", "sk-0123456789"),
        ("TWINLEX_ACCOUNTS_FILE", accounts.to_str().unwrap()),
    ];
    let gateways: Arc<Gateways> = Gateways::new(variables(&given));
    for (model, label) in [("claude/claude-sonnet-4-5", "Claude"), ("chatgpt/gpt-5", "ChatGPT")] {
        let refused = gateways.check_can_pay(model, None).await.unwrap_err().to_string();
        assert!(refused.contains(&format!("chưa đăng nhập {label}")), "{refused}");
        let refused = gateways.check_can_pay(model, Some("http://127.0.0.1:1/v1")).await.unwrap_err().to_string();
        assert!(refused.contains("không đi cùng base URL"), "{refused}");
    }
}

#[tokio::test]
async fn an_old_scripts_key_stands_in_for_openrouter() {
    let mut env = variables(&[("PDF2ZH_OPENAI_COMPATIBLE_API_KEY", "sk-or-legacy-0123456789")]);
    let settings = Settings::from_variables(&mut env, None).unwrap();
    let gateways = Gateways::new(env);
    gateways.check_can_pay(&settings.model, None).await.unwrap();
    assert_eq!(gateways.environment(&settings.model, None).await.unwrap().get("OPENROUTER_API_KEY"), Some("sk-or-legacy-0123456789"));
}
