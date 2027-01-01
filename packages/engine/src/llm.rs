//! Model calls through the model gateway (`gateway.rs`): one type shared by the glossary, the review and the assistant.
//!
//! Limits the rate of calls, tries again after network errors and rate limits, and counts tokens and money. The gateway reports the cost of
//! each call: what the provider billed, else the price in its catalog, else null for "unknown"; a call paid by a plan has no price of its own.
//!
//! Dropping the future of a call hangs up, which makes the gateway cancel the provider's call.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use reqwest::Response;
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use crate::env::Env;
use crate::gateway::{Gateways, TIMEOUT_VAR};
use crate::json::round;
use crate::redact::{log, redact};

/// The run cannot go on, whatever is asked next: the key or sign-in is refused, the plan's quota or the money is used up, or there is no
/// gateway to call. Every other error concerns one request.
const STOP_CODES: [&str; 5] = ["auth", "plan_limit", "billing", "gateway", CANCELLED];
/// The user stopped the run while it waited for an answer.
pub const CANCELLED: &str = "cancelled";
/// Trying the same request again gives the same answer, as it does for [`STOP_CODES`].
const FINAL_CODES: [&str; 2] = ["bad_request", "gateway_token"];
/// The answer was cut at the length limit. Like `bad_request`, it is about one request's content: asking again gives the same.
pub const TRUNCATED: &str = "truncated";

const PROVIDER_SORT_VAR: &str = "TWINLEX_PROVIDER_SORT";
const PROVIDER_SORTS: [&str; 3] = ["throughput", "latency", "price"];
/// A rate limit is waited for longer than other errors (2, 4, 8, 16, 30 s): giving up early leaves that paragraph untranslated.
const RATE_LIMIT_ATTEMPTS: u32 = 6;
const RATE_LIMIT_MAX_WAIT_S: f64 = 30.0;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The gateway's own default.
const GATEWAY_TIMEOUT_S: f64 = 600.0;

/// A failed model call. `code` is the gateway's error code (packages/gateway/README.md), `gateway` when there is no gateway, or `None` for
/// a wrong setting.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct LlmError {
    pub message: String,
    pub code: Option<String>,
    pub retry_after: Option<f64>,
}

impl LlmError {
    fn new(message: impl Into<String>, code: &str) -> Self {
        Self { message: message.into(), code: Some(code.to_owned()), retry_after: None }
    }

    /// What a call ends with when the user stops the run meanwhile.
    pub fn cancelled() -> Self {
        Self::new("đã hủy", CANCELLED)
    }

    fn lost(error: reqwest::Error) -> Self {
        Self::new(format!("mất kết nối với cổng model: {} (network)", redact(&causes(&error.without_url()))), "network")
    }

    /// The gateway's error object. The text keeps the code and the HTTP status: the app explains errors by them.
    fn of_gateway(error: &Value, status: Option<u16>) -> Self {
        let text = |key| error.get(key).and_then(Value::as_str).filter(|text| !text.is_empty());
        let code = text("code").unwrap_or("internal");
        let shown = status.map_or_else(|| code.to_owned(), |status| format!("{code}, HTTP {status}"));
        let message = text("message").unwrap_or("cổng model trả lỗi không có nội dung");
        Self { retry_after: error.get("retry_after").and_then(Value::as_f64), ..Self::new(redact(&format!("{message} ({shown})")), code) }
    }

    /// Whether the whole run has to end with this error instead of going on without the answer.
    pub fn stops_run(&self) -> bool {
        self.code.as_deref().is_some_and(|code| STOP_CODES.contains(&code))
    }

    /// The provider does not translate this text, whoever asks again.
    pub fn refuses_content(&self) -> bool {
        self.code.as_deref().is_some_and(|code| code == "bad_request" || code == TRUNCATED)
    }

    /// Asking the same again gives the same answer.
    pub fn is_final(&self) -> bool {
        self.stops_run() || self.code.as_deref().is_some_and(|code| FINAL_CODES.contains(&code))
    }

    fn is_rate_limit(&self) -> bool {
        self.code.as_deref() == Some("rate_limit")
    }
}

/// An error with what caused it: the HTTP client says only "error sending request" by itself.
pub(crate) fn causes(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(error) = cause {
        text = format!("{text}: {error}");
        cause = error.source();
    }
    text
}

/// Refuses a wrong TWINLEX_PROVIDER_SORT before the run starts; the gateway applies the value (default throughput).
///
/// OpenRouter serves one model through several providers of very different speeds at nearly the same price, and by default picks among them
/// at random. The translation mostly waits for output, so the fastest one shortens every pass without changing the model. The value
/// "default" lets OpenRouter split as before; other providers and self-chosen servers are not affected.
fn check_provider_sort(variables: &Env, model: &str, api_base: Option<&str>) -> Result<(), LlmError> {
    if !model.starts_with("openrouter/") || api_base.is_some() {
        return Ok(());
    }
    let sort = variables.get(PROVIDER_SORT_VAR).unwrap_or_default().trim().to_lowercase();
    if sort.is_empty() || sort == "default" || PROVIDER_SORTS.contains(&sort.as_str()) {
        return Ok(());
    }
    let message = format!("{PROVIDER_SORT_VAR}='{sort}' không hợp lệ: dùng {} hoặc default", PROVIDER_SORTS.join(", "));
    Err(LlmError { message, code: None, retry_after: None })
}

/// The gateway gives a call up after TWINLEX_GATEWAY_TIMEOUT_S without a sign from the provider, but an answer that keeps coming may take
/// longer in total, and nothing of it is seen here before its end.
fn read_timeout(variables: &Env) -> Duration {
    let limit = variables.get(TIMEOUT_VAR).and_then(|limit| limit.trim().parse::<f64>().ok());
    Duration::from_secs_f64(3.0 * limit.filter(|limit| limit.is_finite() && *limit > 0.0).unwrap_or(GATEWAY_TIMEOUT_S))
}

/// Who paid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Billing {
    #[default]
    Api,
    /// A subscription: its calls have no price of their own.
    Plan,
}

impl Billing {
    pub fn name(self) -> &'static str {
        if self == Self::Plan { "plan" } else { "api" }
    }
}

/// What one call used; `cost_usd` is `None` when the price is unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CallUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cost_usd: Option<f64>,
    pub billing: Billing,
}

/// What all calls of a model used; `cost_usd` is `None` once one call has an unknown price, or was paid by a plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub calls: u64,
    pub cost_usd: Option<f64>,
    pub billing: Billing,
}

impl Default for Usage {
    fn default() -> Self {
        Self { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: Some(0.0), billing: Billing::Api }
    }
}

impl Usage {
    /// As `result.json` and `runs.jsonl` keep it.
    pub fn to_json(self) -> Value {
        json!({
            "prompt_tokens": self.prompt_tokens,
            "completion_tokens": self.completion_tokens,
            "calls": self.calls,
            "cost_usd": self.cost_usd,
            "billing": self.billing.name(),
        })
    }

    fn add(&mut self, call: &CallUsage, cost: Option<f64>) {
        self.calls += 1;
        self.prompt_tokens += call.prompt_tokens;
        self.completion_tokens += call.completion_tokens;
        if call.billing == Billing::Plan {
            self.billing = Billing::Plan;
        }
        self.cost_usd = self.cost_usd.zip(cost).map(|(sum, cost)| round(sum + cost, 6));
    }
}

/// What a request may set besides its messages.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub temperature: f64,
    pub max_tokens: Option<u32>,
    pub top_p: Option<f64>,
    /// For a caller that does not use the text: an answer cut at the length limit is not an error.
    pub allow_truncated: bool,
}

pub struct Llm {
    pub model: String,
    api_base: Option<String>,
    attempts: u32,
    gateways: Arc<Gateways>,
    http: reqwest::Client,
    min_interval: Duration,
    last_call: tokio::sync::Mutex<Option<Instant>>,
    usage: Mutex<Usage>,
    failed_calls: Mutex<u64>,
    /// Tests look at the pauses instead of waiting for them.
    #[cfg(test)]
    pub pauses: Mutex<Vec<f64>>,
}

impl Llm {
    /// `qps` 0 means no limit. `attempts` is how often one request is sent before its error is reported.
    pub fn new(gateways: &Arc<Gateways>, model: &str, api_base: Option<&str>, qps: f64, attempts: u32) -> Result<Self, LlmError> {
        check_provider_sort(gateways.variables(), model, api_base)?;
        // No proxy: one set for the system must not get the calls to 127.0.0.1. No certificates: the gateway speaks plain http there, and
        // loading the system's takes time.
        let http = reqwest::Client::builder()
            .no_proxy()
            .tls_built_in_root_certs(false)
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(read_timeout(gateways.variables()))
            .build()
            .map_err(LlmError::lost)?;
        Ok(Self {
            model: model.to_owned(),
            api_base: api_base.map(str::to_owned),
            attempts,
            gateways: gateways.clone(),
            http,
            min_interval: if qps > 0.0 { Duration::from_secs_f64(1.0 / qps) } else { Duration::ZERO },
            last_call: tokio::sync::Mutex::default(),
            usage: Mutex::default(),
            failed_calls: Mutex::default(),
            #[cfg(test)]
            pauses: Mutex::default(),
        })
    }

    pub fn usage(&self) -> Usage {
        *self.usage.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The calls of [`Self::ask`] that were given up.
    pub fn failed_calls(&self) -> u64 {
        *self.failed_calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until the next call may start.
    async fn throttle(&self) {
        let mut last = self.last_call.lock().await;
        if let Some(last) = *last {
            tokio::time::sleep_until(last + self.min_interval).await;
        }
        *last = Some(Instant::now());
    }

    async fn pause(&self, seconds: f64) {
        #[cfg(test)]
        self.pauses.lock().unwrap().push(seconds);
        #[cfg(not(test))]
        tokio::time::sleep(Duration::from_secs_f64(seconds)).await;
    }

    /// Sends one request; starts the gateway if it is not running.
    async fn send(&self, messages: &[Value], options: &Options, stream: bool) -> Result<Response, LlmError> {
        let gateway = self.gateways.connect(&self.model, self.api_base.as_deref()).await.map_err(|e| LlmError::new(e.0, "gateway"))?;
        let mut body = json!({"model": self.model, "messages": messages, "temperature": options.temperature});
        let extra = [
            ("stream", stream.then_some(Value::Bool(true))),
            ("max_tokens", options.max_tokens.map(Value::from)),
            ("top_p", options.top_p.map(Value::from)),
            ("base_url", self.api_base.clone().map(Value::from)),
        ];
        for (name, value) in extra {
            if let Some(value) = value {
                body[name] = value;
            }
        }
        let request = self.http.post(format!("{}/v1/chat/completions", gateway.base_url)).bearer_auth(&gateway.token).json(&body);
        let response = request.send().await.map_err(LlmError::lost)?;
        if response.status() == 200 {
            return Ok(response);
        }
        let status = response.status().as_u16();
        let answer = object(&response.bytes().await.map_err(LlmError::lost)?)?;
        Err(LlmError::of_gateway(answer.get("error").unwrap_or(&Value::Null), Some(status)))
    }

    /// Adds one call to the totals.
    fn count(&self, usage: Option<&Value>) -> CallUsage {
        let number = |name| usage.and_then(|usage| usage.get(name)).and_then(Value::as_u64).unwrap_or(0);
        let cost = usage.and_then(|usage| usage.get("cost")).and_then(Value::as_f64);
        let plan = usage.is_some_and(|usage| usage["billing"] == "plan");
        let call = CallUsage {
            prompt_tokens: number("prompt_tokens"),
            completion_tokens: number("completion_tokens"),
            cost_usd: cost.map(|cost| round(cost, 6)),
            billing: if plan { Billing::Plan } else { Billing::Api },
        };
        self.usage.lock().unwrap_or_else(PoisonError::into_inner).add(&call, cost);
        call
    }

    /// The answer to `messages`, once the whole of it is there. An answer cut at the model's length limit is an error (`truncated`): half a
    /// translation reads as a whole one.
    pub async fn complete(&self, messages: &[Value], options: Options) -> Result<(String, CallUsage), LlmError> {
        let mut attempt = 1;
        let answer = loop {
            self.throttle().await;
            let answer = async { object(&self.send(messages, &options, false).await?.bytes().await.map_err(LlmError::lost)?) };
            let error = match answer.await {
                Ok(answer) => break answer,
                Err(error) => error,
            };
            let limited = self.attempts > 1 && error.is_rate_limit();
            if error.is_final() || attempt >= if limited { RATE_LIMIT_ATTEMPTS } else { self.attempts } {
                return Err(error);
            }
            let wait = if limited { f64::from(1 << attempt).max(error.retry_after.unwrap_or(0.0)) } else { f64::from(2 * attempt) };
            self.pause(wait.min(RATE_LIMIT_MAX_WAIT_S)).await;
            attempt += 1;
        };
        let call = self.count(answer.get("usage"));
        let choice = answer.get("choices").and_then(|choices| choices.get(0));
        let text = match choice.and_then(|choice| choice.get("message")?.get("content")) {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Null) => String::new(),
            _ => return Err(LlmError::new("cổng model trả lời thiếu nội dung (internal)", "internal")),
        };
        if choice.is_some_and(|choice| choice["finish_reason"] == "length") && !options.allow_truncated {
            return Err(LlmError::new("câu trả lời bị cắt vì chạm giới hạn độ dài của model (truncated)", TRUNCATED));
        }
        Ok((text, call))
    }

    /// The answer to `messages`, handed to `on_text` piece by piece. Tries again only while no text has come out yet.
    pub async fn stream(&self, messages: &[Value], options: Options, mut on_text: impl FnMut(&str)) -> Result<CallUsage, LlmError> {
        let mut attempt = 1;
        loop {
            self.throttle().await;
            let mut started = false;
            let mut usage = None;
            let answer = self.read_stream(messages, &options, &mut usage, |text| {
                started = true;
                on_text(text);
            });
            match answer.await {
                Ok(()) => return Ok(self.count(usage.as_ref())),
                Err(error) if started || error.is_final() || attempt >= self.attempts => return Err(error),
                Err(_) => self.pause(f64::from(2 * attempt)).await,
            }
            attempt += 1;
        }
    }

    /// Reads one streamed answer. One that ends without `[DONE]` was cut off: that is an error, not a short answer.
    async fn read_stream(
        &self,
        messages: &[Value],
        options: &Options,
        usage: &mut Option<Value>,
        mut on_text: impl FnMut(&str),
    ) -> Result<(), LlmError> {
        let mut response = self.send(messages, options, true).await?;
        let mut buffer = Vec::new();
        while let Some(bytes) = response.chunk().await.map_err(LlmError::lost)? {
            buffer.extend_from_slice(&bytes);
            while let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = buffer.drain(..=end).collect();
                let Some(data) = line.strip_prefix(b"data:").map(<[u8]>::trim_ascii) else { continue };
                if data == b"[DONE]" {
                    return Ok(());
                }
                let mut chunk = object(data)?;
                if let Some(error) = chunk.get("error") {
                    return Err(LlmError::of_gateway(error, None));
                }
                for choice in chunk.get("choices").and_then(Value::as_array).into_iter().flatten() {
                    if let Some(text) = choice["delta"]["content"].as_str().filter(|text| !text.is_empty()) {
                        on_text(text);
                    }
                }
                if let Some(counted) = chunk.remove("usage").filter(Value::is_object) {
                    *usage = Some(counted);
                }
            }
        }
        Err(LlmError::new("câu trả lời bị ngắt giữa chừng (network)", "network"))
    }

    /// One question, one answer; an error is logged and answered with an empty text, for steps that tolerate gaps. An error that stops the
    /// run is returned.
    pub async fn ask(&self, prompt: &str, temperature: f64) -> Result<String, LlmError> {
        let options = Options { temperature, ..Options::default() };
        match self.complete(&[json!({"role": "user", "content": prompt})], options).await {
            Ok((text, _)) => Ok(text),
            Err(error) if error.stops_run() => Err(error),
            Err(error) => {
                *self.failed_calls.lock().unwrap_or_else(PoisonError::into_inner) += 1;
                log(format!("  lỗi LLM, bỏ qua: {error}"));
                Ok(String::new())
            }
        }
    }
}

fn object(text: &[u8]) -> Result<Map<String, Value>, LlmError> {
    match serde_json::from_slice(text) {
        Ok(Value::Object(object)) => Ok(object),
        _ => Err(LlmError::new("cổng model trả lời không phải JSON (internal)", "internal")),
    }
}
