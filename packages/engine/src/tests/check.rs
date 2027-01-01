//! The `check` command, with the real gateway and fake providers.

use serde_json::{Value, json};

use super::support::{FakeServer, provider, refusing, variables};
use crate::commands::check::{Args, run};

const KEY: &str = "sk-checkcmd-SECRET-0123456789abcdef";
const CUSTOM: &str = "custom-key-ENDPOINT-0123456789";

/// The report on a configuration file with these lines.
async fn report(lines: &[&str], model: Option<&str>, environment: &[(&str, &str)]) -> Value {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), lines.join("\n")).unwrap();
    run(&Args::new(file.path(), model), variables(environment)).await
}

fn endpoint(server: &FakeServer) -> String {
    format!("TWINLEX_API_BASE={}", server.url("/v1"))
}

#[tokio::test]
async fn a_good_configuration() {
    let priced = FakeServer::start(provider(Some(0.001)));
    let key = format!("OPENAI_API_KEY={KEY}");
    let report_of = |server: &FakeServer| {
        let lines = [key.clone(), "TWINLEX_MODEL=openai/stub".into(), endpoint(server)];
        async move { report(&lines.each_ref().map(String::as_str), None, &[]).await }
    };
    let good = report_of(&priced).await;
    let keys: Vec<&str> = good.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["ok", "model", "latency_s", "price_known", "error"]);
    assert_eq!((&good["ok"], &good["model"], &good["price_known"], &good["error"]), (&json!(true), &json!("openai/stub"), &json!(true), &Value::Null));
    assert!(good["latency_s"].as_f64().unwrap() >= 0.0);
    let unpriced = report_of(&FakeServer::start(provider(None))).await;
    assert_eq!((&unpriced["ok"], &unpriced["price_known"]), (&json!(true), &json!(false)));
}

#[tokio::test]
async fn errors_are_part_of_the_report_and_hold_no_key() {
    let server = FakeServer::start(refusing);
    let lines = [format!("OPENAI_API_KEY={KEY}"), "TWINLEX_MODEL=openai/stub".into(), endpoint(&server)];
    let refused = report(&lines.each_ref().map(String::as_str), Some("openai/stub-khac"), &[]).await;
    assert_eq!((&refused["ok"], &refused["model"], &refused["latency_s"]), (&json!(false), &json!("openai/stub-khac"), &Value::Null));
    assert!(refused["error"].as_str().unwrap().contains("***") && !refused.to_string().contains(KEY), "{refused}");

    let missing = run(&Args::new("/khong-co/config.txt".as_ref(), None), variables(&[])).await;
    assert!(missing["error"].as_str().unwrap().contains("config.txt"), "{missing}");
    assert_eq!(missing["model"], "openrouter/deepseek/deepseek-chat", "the model a translation would use");

    let model = "openrouter/deepseek/deepseek-chat";
    let no_key = report(&[&format!("TWINLEX_MODEL={model}"), "OPENROUTER_API_KEY=DIEN-KEY"], None, &[]).await;
    assert!(no_key["error"].as_str().unwrap().contains("thiếu key") && no_key["model"] == model, "{no_key}");

    let closed = report(&["OPENAI_API_KEY=x", "TWINLEX_MODEL=openai/stub", "TWINLEX_API_BASE=http://127.0.0.1:1/v1"], None, &[]).await;
    assert!(closed["ok"] == false && !closed["error"].as_str().unwrap().is_empty(), "{closed}");

    let wrong = report(&["TWINLEX_QPS=nhanh", "TWINLEX_MODEL=openai/stub"], None, &[]).await;
    assert!(wrong["error"].as_str().unwrap().contains("TWINLEX_QPS") && wrong["model"] == "openai/stub", "{wrong}");
}

#[tokio::test]
async fn a_self_chosen_server_gets_only_the_key_meant_for_it() {
    let server = FakeServer::start(provider(None));
    let base = endpoint(&server);
    let openai = format!("OPENAI_API_KEY={KEY}");
    let custom = format!("TWINLEX_CUSTOM_API_KEY={CUSTOM}");
    let anthropic = "ANTHROPIC_API_KEY=sk-ant-CANARY-0123456789abcdef";
    let cases: [(&[&str], &str, &str); 7] = [
        (&[&openai, "TWINLEX_CUSTOM_API_KEY="], "openai/llama3.2", "Bearer no-key"),
        (&[&openai, "TWINLEX_CUSTOM_API_KEY="], "other/llama3.2", "Bearer no-key"),
        (&[&openai, &custom], "openai/llama3.2", "Bearer custom-key-ENDPOINT-0123456789"),
        (&[&openai, &custom], "other/llama3.2", "Bearer custom-key-ENDPOINT-0123456789"),
        // A file from before that variable existed: the key of the prefix in the model's name.
        (&[&openai, anthropic], "openai/llama3.2", "Bearer sk-checkcmd-SECRET-0123456789abcdef"),
        (&[&openai, anthropic], "anthropic/llama3.2", "Bearer sk-ant-CANARY-0123456789abcdef"),
        (&[&openai, anthropic], "may-chu-la/llama3.2", "Bearer no-key"),
    ];
    for (i, (lines, model, auth)) in cases.into_iter().enumerate() {
        report(&[lines, &[&base]].concat(), Some(model), &[]).await;
        let requests = server.requests();
        assert_eq!((requests.len(), requests[i].auth.as_str()), (i + 1, auth), "{model} {lines:?}");
        if !model.starts_with("may-chu-la") && !model.starts_with("anthropic") {
            assert_eq!(requests[i].body["model"], "llama3.2");
        }
    }

    let account = report(&[&base], Some("claude/claude-sonnet-4-5"), &[]).await;
    assert!(account["error"].as_str().unwrap().contains("Claude") && server.requests().len() == cases.len(), "{account}");

    let refusing = FakeServer::start(refusing);
    let leaked = report(&[&openai, &custom, &endpoint(&refusing)], Some("openai/stub"), &[]).await.to_string();
    assert!(!leaked.contains(KEY) && !leaked.contains(CUSTOM), "{leaked}");
}

/// The versions before the model gateway offered these providers, with this default model and variable.
#[tokio::test]
async fn configurations_saved_by_older_versions_still_work() {
    const SAVED: &str = "saved-key-0123456789";
    // Whether the fake provider speaks the API of the last column's host.
    for (model, variable, host, speaks) in [
        ("openrouter/deepseek/deepseek-chat", "OPENROUTER_API_KEY", "openrouter.ai", true),
        ("openai/gpt-4o-mini", "OPENAI_API_KEY", "api.openai.com", false),
        ("anthropic/claude-haiku-4-5", "ANTHROPIC_API_KEY", "api.anthropic.com", false),
        ("gemini/gemini-2.5-flash", "GEMINI_API_KEY", "generativelanguage.googleapis.com", false),
        ("deepseek/deepseek-chat", "DEEPSEEK_API_KEY", "api.deepseek.com", true),
        ("groq/openai/gpt-oss-20b", "GROQ_API_KEY", "api.groq.com", true),
        ("mistral/mistral-small-latest", "MISTRAL_API_KEY", "api.mistral.ai", true),
    ] {
        let server = FakeServer::with_hosts(&[host], provider(Some(0.001)));
        let proxy = server.trusting();
        let report = report(&[&format!("{variable}={SAVED}")], Some(model), &proxy.each_ref().map(|(name, value)| (*name, value.as_str()))).await;
        assert!(!server.hosts().is_empty() && server.hosts().iter().all(|called| called == host), "{model}: {:?} {report}", server.hosts());
        if speaks {
            assert_eq!(report["ok"], true, "{report}");
            assert_eq!(server.auths(), [format!("Bearer {SAVED}")]);
        }
        assert!(!report.to_string().contains(SAVED));
    }
}
