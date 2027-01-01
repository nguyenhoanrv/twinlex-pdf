use crate::gateway::Gateways;
use crate::redact::{is_secret_name, redact, redact_secrets, register_secret};

use super::support::variables;

#[test]
fn values_of_secret_variables_are_hidden() {
    variables(&[
        ("ZZ_TEST_API_KEY", "abcdef123456789"),
        ("ZZ_LONG_API_KEY", "abcdef123456789-extra-long"),
        ("ZZ_OTHER_SECRET", "shhh-secret-value"),
        ("ZZ_QUOTED_SECRET", "quo\"ted-secret"),
        ("ZZ_PLACEHOLDER_API_KEY", "key-DIEN-KEY-CUA-BAN"),
        ("ZZ_SHORT_API_KEY", "zzq"),
        ("ZZ_NOT_A_KEY", "plainvalue123"),
    ]);
    for (text, hidden) in [
        ("401: key abcdef123456789 sai", "401: key *** sai"),
        ("a abcdef123456789-extra-long b abcdef123456789 c", "a *** b *** c"),
        ("lỗi shhh-secret-value", "lỗi ***"),
        (r#"{"m": "quo\"ted-secret"}"#, r#"{"m": "***"}"#),
        ("key-DIEN-KEY-CUA-BAN", "key-DIEN-KEY-CUA-BAN"),
        ("zzq và plainvalue123", "zzq và plainvalue123"),
        ("", ""),
    ] {
        assert_eq!(redact(text), hidden);
    }
}

#[test]
fn what_looks_like_a_key_is_hidden() {
    for (text, hidden) in [
        ("Incorrect API key: sk-proj-AbCdEfGh1234 end", "Incorrect API key: *** end"),
        ("Authorization: Bearer eyJhbGciOi.abc-def_123", "Authorization: ***"),
        ("token eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJ1c2VyLTEyMyJ9.c2lnbmF0dXJlLXRlc3Q, hết", "token ***, hết"),
        ("eyJ là đầu của mọi JWT", "eyJ là đầu của mọi JWT"),
    ] {
        assert_eq!(redact(text), hidden);
        assert_eq!(redact_secrets(text), text, "legitimate text keeps what only looks like a key");
    }
    register_secret("0123abcd-token-cua-cong");
    assert_eq!(redact_secrets("gửi 0123abcd-token-cua-cong đi"), "gửi *** đi");
}

#[tokio::test]
async fn every_secret_of_the_catalog_is_known_by_its_name() {
    let gateways = Gateways::new(variables(&[]));
    let fields: Vec<_> = gateways.providers().await.unwrap().iter().flat_map(|provider| &provider.fields).collect();
    for name in ["AWS_BEARER_TOKEN_BEDROCK", "AWS_ACCESS_KEY_ID", "HF_TOKEN", "TWINLEX_CUSTOM_API_KEY"] {
        assert!(fields.iter().any(|field| field.secret && field.name == name), "{name}");
    }
    for field in fields {
        assert_eq!(is_secret_name(&field.name), field.secret, "{}", field.name); // hiding a region would only garble the messages
    }
}

/// The file the app writes (packages/desktop-core/src/model_config.rs locks the same text).
#[test]
fn the_apps_configuration_file_is_read() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let text = "ANTHROPIC_API_KEY=sk-ant-test=abc==def\nOPENAI_API_KEY=sk-openai-0123456789\n\
                TWINLEX_API_BASE=http://localhost:11434/v1\nTWINLEX_CUSTOM_API_KEY=\n";
    std::fs::write(file.path(), text).unwrap();
    let mut env = variables(&[]);
    env.load_file(file.path()).unwrap();
    assert_eq!(env.get("ANTHROPIC_API_KEY"), Some("sk-ant-test=abc==def"));
    assert_eq!(env.get("TWINLEX_CUSTOM_API_KEY"), Some(""));
    assert_eq!(env.get("TWINLEX_API_BASE"), Some("http://localhost:11434/v1"));
    assert_eq!(redact_secrets("401 sk-ant-test=abc==def và sk-openai-0123456789"), "401 *** và ***");
}

#[test]
fn a_file_written_by_hand_is_read_too() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let text = "# comment\r\n\r\n export A_A = \"x y\" \r\nB='q'\nB=second\nC=\"\nnot a line\nKEPT=from file\n";
    std::fs::write(file.path(), text).unwrap();
    let mut env = variables(&[("KEPT", "from the environment")]);
    env.load_file(file.path()).unwrap();
    let values = ["A_A", "B", "C", "KEPT"].map(|name| env.get(name).unwrap());
    assert_eq!(values, ["x y", "q", "\"", "from the environment"]);
}
