//! Model calls against a scripted gateway.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::support::{FakeServer, Reply, variables};
use crate::env::Env;
use crate::gateway::{Connection, GatewayError, Gateways};
use crate::llm::{Billing, CallUsage, Llm, LlmError, Options, Usage};

const TOKEN: &str = "token-of-the-gateway";

fn error(code: &str, retry_after: Option<f64>) -> Value {
    json!({"error": {"code": code, "type": code, "message": format!("lỗi thử {code}"), "retry_after": retry_after}})
}

fn status(code: &str) -> u16 {
    match code {
        "auth" => 401,
        "plan_limit" | "billing" => 402,
        "rate_limit" => 429,
        "bad_request" => 400,
        _ => 502,
    }
}

/// What the fake gateway answers with: the errors in turn, then "xin chào".
struct Script {
    errors: Vec<Value>,
    usage: Value,
    finish_reason: &'static str,
    /// The lines of a streamed answer after its first piece of text.
    end: Option<Vec<Value>>,
}

struct Fake {
    server: FakeServer,
    script: Arc<Mutex<Script>>,
}

impl Fake {
    fn new() -> Self {
        let usage = json!({"prompt_tokens": 3, "completion_tokens": 2, "cost": 0.25, "billing": "api"});
        let script = Arc::new(Mutex::new(Script { errors: vec![], usage, finish_reason: "stop", end: None }));
        let shared = script.clone();
        let server = FakeServer::start(move |request| {
            let mut script = shared.lock().unwrap();
            if !script.errors.is_empty() {
                let error = script.errors.remove(0);
                return Reply::json(status(error["error"]["code"].as_str().unwrap()), &error);
            }
            if request.body["stream"] != true {
                let choice = json!({"index": 0, "message": {"content": "xin chào"}, "finish_reason": script.finish_reason});
                return Reply::json(200, &json!({"choices": [choice], "usage": script.usage}));
            }
            let text = json!({"choices": [{"index": 0, "delta": {"content": "xin chào"}, "finish_reason": null}]});
            let (lines, done) = match &script.end {
                Some(lines) => (lines.clone(), ""),
                None => (vec![json!({"choices": [], "usage": script.usage})], "data: [DONE]\n\n"),
            };
            let lines: String = std::iter::once(text).chain(lines).map(|line| format!("data: {line}\n\n")).collect();
            Reply::new(200, lines + done)
        });
        Self { server, script }
    }

    fn fail(&self, errors: Vec<Value>) {
        self.script.lock().unwrap().errors = errors;
    }

    fn llm_with(&self, env: Env, attempts: u32) -> Llm {
        let connection = Connection { base_url: self.server.url(""), token: TOKEN.into() };
        Llm::new(&Gateways::fixed(env, Ok(connection)), "openai/stub", None, 0.0, attempts).unwrap()
    }

    fn llm(&self) -> Llm {
        self.llm_with(Env::default(), 3)
    }

    /// The code of the error (`None` for an answer), the pauses and the number of calls of a question met with `errors`.
    async fn ask(&self, errors: Vec<Value>, attempts: u32) -> (Option<String>, Vec<f64>, usize) {
        let before = self.server.requests().len();
        self.fail(errors);
        let llm = self.llm_with(Env::default(), attempts);
        let answer = llm.complete(&question(), Options::default()).await;
        self.fail(vec![]);
        let code = answer.err().map(|e| e.code.unwrap());
        (code, llm.pauses.lock().unwrap().clone(), self.server.requests().len() - before)
    }
}

fn question() -> Vec<Value> {
    vec![json!({"role": "user", "content": "thử"})]
}

async fn streamed(llm: &Llm) -> (String, Result<CallUsage, LlmError>) {
    let mut text = String::new();
    let usage = llm.stream(&question(), Options { max_tokens: Some(5), ..Options::default() }, |piece| text += piece).await;
    (text, usage)
}

#[tokio::test]
async fn a_rate_limit_is_waited_for_longer_each_time() {
    let fake = Fake::new();
    let limits = |count| vec![error("rate_limit", None); count];
    assert_eq!(fake.ask(limits(4), 3).await, (None, vec![2.0, 4.0, 8.0, 16.0], 5));
    assert_eq!(fake.ask(limits(10), 3).await, (Some("rate_limit".into()), vec![2.0, 4.0, 8.0, 16.0, 30.0], 6));
    assert_eq!(fake.ask(limits(1), 1).await, (Some("rate_limit".into()), vec![], 1), "one attempt is one attempt");
    let asked_for = [7.0, 1.0, 90.0].map(|seconds| error("rate_limit", Some(seconds)));
    assert_eq!(fake.ask(asked_for.into(), 3).await, (None, vec![7.0, 4.0, 30.0], 4), "the provider may ask for more, up to 30 s");
}

#[tokio::test]
async fn other_errors_are_tried_three_times_or_not_again() {
    let fake = Fake::new();
    assert_eq!(fake.ask(vec![error("network", None); 5], 3).await, (Some("network".into()), vec![2.0, 4.0], 3));
    for code in ["auth", "plan_limit", "billing", "bad_request", "gateway_token"] {
        assert_eq!(fake.ask(vec![error(code, None)], 3).await, (Some(code.into()), vec![], 1));
    }
    assert_eq!(fake.ask(vec![], 3).await, (None, vec![], 1));
}

#[tokio::test]
async fn ask_returns_only_the_errors_that_stop_the_run() {
    let fake = Fake::new();
    let llm = fake.llm();
    fake.fail(vec![error("bad_request", None)]);
    assert_eq!(llm.ask("thử", 0.0).await.as_deref(), Ok(""));
    assert_eq!(llm.failed_calls(), 1);
    for code in ["auth", "plan_limit", "billing"] {
        fake.fail(vec![error(code, None)]);
        let stopped = llm.ask("thử", 0.0).await.unwrap_err();
        assert!(stopped.stops_run() && stopped.to_string().contains(&format!("({code}, HTTP {})", status(code))), "{stopped}");
    }
    assert_eq!(llm.failed_calls(), 1);
}

#[tokio::test]
async fn without_a_gateway_the_run_stops() {
    let missing = variables(&[("TWINLEX_GATEWAY", "/khong-co/gateway")]);
    let llm = Llm::new(&Gateways::new(missing), "openai/stub", None, 0.0, 3).unwrap();
    let stopped = llm.ask("thử", 0.0).await.unwrap_err();
    assert_eq!(stopped.code.as_deref(), Some("gateway"));
    assert!(stopped.stops_run() && stopped.to_string().contains("TWINLEX_GATEWAY"), "{stopped}");
}

#[tokio::test]
async fn tokens_and_money_are_added_up() {
    let fake = Fake::new();
    let llm = fake.llm();
    llm.ask("một", 0.0).await.unwrap();
    llm.ask("hai", 0.0).await.unwrap();
    let wanted = json!({"prompt_tokens": 6, "completion_tokens": 4, "calls": 2, "cost_usd": 0.5, "billing": "api"});
    assert_eq!(llm.usage().to_json(), wanted);

    fake.script.lock().unwrap().usage = json!({"prompt_tokens": 3, "completion_tokens": 2, "cost": null, "billing": "plan"});
    let llm = fake.llm();
    llm.ask("một", 0.0).await.unwrap();
    assert_eq!(llm.usage(), Usage { prompt_tokens: 3, completion_tokens: 2, calls: 1, cost_usd: None, billing: Billing::Plan });
    let (_, usage) = streamed(&llm).await;
    assert_eq!(usage, Ok(CallUsage { prompt_tokens: 3, completion_tokens: 2, cost_usd: None, billing: Billing::Plan }));
}

#[tokio::test]
async fn an_answer_is_streamed_and_a_cut_one_is_an_error() {
    let fake = Fake::new();
    let llm = fake.llm();
    let (text, usage) = streamed(&llm).await;
    assert_eq!((text.as_str(), usage.unwrap().cost_usd), ("xin chào", Some(0.25)));
    let request = fake.server.requests().pop().unwrap();
    assert_eq!(request.auth, format!("Bearer {TOKEN}"));
    assert_eq!((&request.body["stream"], &request.body["max_tokens"]), (&json!(true), &json!(5)));

    fake.script.lock().unwrap().end = Some(vec![]);
    assert_eq!(streamed(&llm).await.1.unwrap_err().code.as_deref(), Some("network"), "no [DONE]");
    fake.script.lock().unwrap().end = Some(vec![error("plan_limit", None)]);
    assert_eq!(streamed(&llm).await.1.unwrap_err().code.as_deref(), Some("plan_limit"), "an error in the middle keeps its code");
    assert!(llm.pauses.lock().unwrap().is_empty(), "text already came out: no second attempt");
    fake.script.lock().unwrap().end = None;
    fake.fail(vec![error("network", None)]);
    assert_eq!(streamed(&llm).await.0, "xin chào", "no text yet: tried again");
}

#[tokio::test]
async fn an_answer_cut_at_the_length_limit_is_an_error_and_still_counted() {
    let fake = Fake::new();
    fake.script.lock().unwrap().finish_reason = "length";
    let llm = fake.llm();
    let cut = llm.complete(&question(), Options::default()).await.unwrap_err();
    assert_eq!(cut.code.as_deref(), Some("truncated"));
    assert_eq!((llm.usage().calls, llm.usage().completion_tokens), (1, 2));
    assert_eq!(llm.ask("x", 0.0).await.as_deref(), Ok(""));
    assert_eq!(llm.failed_calls(), 1);
    let unused = Options { allow_truncated: true, ..Options::default() };
    assert_eq!(llm.complete(&question(), unused).await.unwrap().0, "xin chào");
}

#[tokio::test]
async fn calls_are_spread_over_time() {
    let fake = Fake::new();
    let connection = Connection { base_url: fake.server.url(""), token: TOKEN.into() };
    let llm = Llm::new(&Gateways::fixed(Env::default(), Ok(connection)), "openai/stub", None, 10.0, 1).unwrap();
    let started = std::time::Instant::now();
    let three = || llm.ask("thử", 0.0);
    let _ = tokio::join!(three(), three(), three());
    assert!(started.elapsed() >= Duration::from_millis(200), "{:?}", started.elapsed());
}

#[tokio::test]
async fn a_dropped_call_hangs_up() {
    let server = FakeServer::start(|_| Reply { delay: Duration::from_secs(5), ..Reply::new(200, "{}") });
    let connection = Connection { base_url: server.url(""), token: TOKEN.into() };
    let llm = Llm::new(&Gateways::fixed(Env::default(), Ok(connection)), "openai/stub", None, 0.0, 3).unwrap();
    let cancelled = tokio::time::timeout(Duration::from_millis(300), llm.ask("thử", 0.0)).await;
    assert!(cancelled.is_err() && server.requests().len() == 1 && llm.usage().calls == 0);
}

#[test]
fn the_choice_of_a_provider_is_checked_for_openrouter_only() {
    const MODEL: &str = "openrouter/deepseek/deepseek-chat";
    let create = |sort: &str, model: &str, api_base| {
        let gateways = Gateways::fixed(variables(&[("TWINLEX_PROVIDER_SORT", sort)]), Err(GatewayError("unused".into())));
        Llm::new(&gateways, model, api_base, 0.0, 1).map(|_| ())
    };
    for sort in ["Latency", "price", "throughput", "default", ""] {
        assert_eq!(create(sort, MODEL, None), Ok(()), "{sort}");
    }
    assert!(create("fastest", MODEL, None).unwrap_err().to_string().contains("TWINLEX_PROVIDER_SORT='fastest'"));
    assert_eq!(create("fastest", "openai/gpt-4o", None), Ok(()));
    assert_eq!(create("fastest", MODEL, Some("http://127.0.0.1:1/v1")), Ok(()));
}
