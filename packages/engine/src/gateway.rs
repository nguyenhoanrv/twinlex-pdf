//! The model gateway `twinlex-gateway` (packages/gateway, contract in its README.md): finds the executable, asks it for the provider
//! table, and keeps it running for this process.
//!
//! It is one local executable that calls every model provider. [`Gateways::connect`] starts its `serve` command at the first model call;
//! it runs until this process ends, however it ends: it exits as soon as its stdin closes, and that pipe is open only here. Calls that need
//! another environment (a self-chosen server) get a second gateway, because a gateway reads its environment once.
//!
//! Keys travel only through the gateway's environment. It ignores every provider variable that is not named in TWINLEX_GATEWAY_ENV, and
//! with a self-chosen server (`api_base`) no provider variable is passed at all, only the key meant for that server.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::{Mutex, OnceCell};
use tokio::time::timeout;
use twinlex_contracts::model_catalog::ProviderInfo;
use twinlex_contracts::own_files::start_child;

use crate::env::{API_BASE_VAR, Env, PROGRAM_VAR};
use crate::install::{self, GATEWAY};
use crate::redact::{redact, register_secret};
use crate::settings::provider_of;

pub const NAMED_VARS: &str = "TWINLEX_GATEWAY_ENV";
pub const TIMEOUT_VAR: &str = "TWINLEX_GATEWAY_TIMEOUT_S";
/// The key of a self-chosen OpenAI-compatible endpoint ("Khác" in the app). It is never `OPENAI_API_KEY`: a real key of OpenAI must not go
/// to an arbitrary URL.
pub const CUSTOM_KEY_VAR: &str = "TWINLEX_CUSTOM_API_KEY";
/// Sent to a self-chosen endpoint that needs no key (Ollama, LM Studio).
const NO_KEY: &str = "no-key";
/// The first start after an install can wait for a virus scanner.
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// `catalog --live` gives up by itself after 10 s.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// The gateway cannot be found, does not start, or refused a command, or the configuration has no way to pay for a model. The message is
/// meant for the user.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct GatewayError(pub String);

fn fail<T>(message: impl Into<String>) -> Result<T, GatewayError> {
    Err(GatewayError(message.into()))
}

/// TWINLEX_GATEWAY, else the one in the app, else this repository's build.
pub fn executable(env: &Env) -> Result<PathBuf, GatewayError> {
    if let Some(chosen) = env.get(PROGRAM_VAR).map(str::trim).filter(|chosen| !chosen.is_empty()) {
        return if Path::new(chosen).is_file() { Ok(chosen.into()) } else { fail(format!("không có file {chosen} (biến {PROGRAM_VAR})")) };
    }
    let bundled = install::bundle().map(|bundle| bundle.gateway());
    let built = || Some(install::repository()?.join("packages/gateway/dist").join(GATEWAY));
    bundled.filter(|path| path.is_file()).or_else(|| built().filter(|path| path.is_file())).ok_or_else(|| {
        GatewayError(format!(
            "không tìm thấy {GATEWAY}: cài lại ứng dụng, hoặc trong repo chạy `npm run build --workspace @twinlex/gateway`, hoặc đặt \
             {PROGRAM_VAR} trỏ tới file"
        ))
    })
}

fn object(line: &str) -> Option<Value> {
    serde_json::from_str(line).ok().filter(Value::is_object)
}

fn error_text(answer: Option<&Value>) -> Option<String> {
    answer?.get("error")?.get("message")?.as_str().filter(|message| !message.is_empty()).map(redact)
}

/// A gateway that answers model calls.
#[derive(Clone)]
pub struct Connection {
    pub base_url: String,
    pub token: String,
}

struct Running {
    process: Child,
    /// Kept open: the gateway must not fail when it writes.
    _stdout: BufReader<ChildStdout>,
    connection: Connection,
}

/// The gateways of one environment.
pub struct Gateways {
    variables: Env,
    providers: OnceCell<Vec<ProviderInfo>>,
    /// By the environment each was started with.
    running: Mutex<HashMap<Vec<(String, OsString)>, Running>>,
    #[cfg(test)]
    fixed: Option<Result<Connection, GatewayError>>,
}

impl Gateways {
    pub fn new(variables: Env) -> Arc<Self> {
        Arc::new(Self {
            variables,
            providers: OnceCell::new(),
            running: Mutex::default(),
            #[cfg(test)]
            fixed: None,
        })
    }

    /// Every call goes to `answer`, without a gateway of its own.
    #[cfg(test)]
    pub fn fixed(variables: Env, answer: Result<Connection, GatewayError>) -> Arc<Self> {
        Arc::new(Self { variables, providers: OnceCell::new(), running: Mutex::default(), fixed: Some(answer) })
    }

    pub fn variables(&self) -> &Env {
        &self.variables
    }

    fn spawn(&self, args: &[&str], env: &Env) -> Result<Child, GatewayError> {
        let mut command = Command::new(executable(&self.variables)?);
        command.args(args).env_clear().envs(env.iter()).stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        start_child(|| command.spawn()).map_err(|e| GatewayError(format!("không chạy được {GATEWAY}: {e}")))
    }

    /// Runs a command that answers with one line of JSON (`catalog`, `accounts`).
    pub async fn command(&self, args: &[&str], env: Option<&Env>) -> Result<Value, GatewayError> {
        let system = self.system_environment();
        let mut process = self.spawn(args, env.unwrap_or(&system))?;
        drop(process.stdin.take());
        let name = args.first().copied().unwrap_or_default();
        let answer = async {
            let mut out = Vec::new();
            process.stdout.take().expect("stdout is a pipe").read_to_end(&mut out).await?;
            io::Result::Ok((String::from_utf8_lossy(&out).into_owned(), process.wait().await?))
        };
        // On a timeout the process is killed when it is dropped.
        let (out, status) = match timeout(COMMAND_TIMEOUT, answer).await {
            Err(_) => return fail(format!("`{GATEWAY} {name}` không trả lời trong {} giây", COMMAND_TIMEOUT.as_secs())),
            Ok(Err(e)) => return fail(format!("không đọc được câu trả lời của `{GATEWAY} {name}`: {e}")),
            Ok(Ok(done)) => done,
        };
        match object(&out) {
            Some(answer) if status.success() => Ok(answer),
            answer => fail(error_text(answer.as_ref()).unwrap_or_else(|| format!("`{GATEWAY} {name}` kết thúc với {status}"))),
        }
    }

    /// The provider table, which the gateway keeps.
    pub async fn providers(&self) -> Result<&[ProviderInfo], GatewayError> {
        let providers = self.providers.get_or_try_init(|| async {
            let mut answer = self.command(&["catalog"], None).await?;
            serde_json::from_value(answer["providers"].take())
                .map_err(|e| GatewayError(format!("`{GATEWAY} catalog` trả lời sai dạng: {e}")))
        });
        providers.await.map(Vec::as_slice)
    }

    /// State of a sign-in, asked anew each time: the app signs in and out while the engine runs.
    async fn account(&self, id: &str) -> Result<Value, GatewayError> {
        let answer = self.command(&["accounts"], None).await?;
        let mut accounts = answer["accounts"].as_array().into_iter().flatten();
        Ok(accounts.find(|account| account["id"] == id).cloned().unwrap_or_default())
    }

    /// Fails clearly when the model cannot be called (no key, not signed in), instead of in the middle of the run.
    pub async fn check_can_pay(&self, model: &str, api_base: Option<&str>) -> Result<(), GatewayError> {
        let prefix = provider_of(model);
        let Some(provider) = self.providers().await?.iter().find(|provider| provider.prefix == prefix) else {
            return Ok(()); // the gateway accepts a few more spellings, and reports a name it does not know
        };
        let label = &provider.label;
        let is_account = provider.auth.to_string() == "account";
        if api_base.is_some() {
            return if is_account { fail(format!("model {model} dùng tài khoản {label} nên không đi cùng base URL tự chọn")) } else { Ok(()) };
        }
        if is_account {
            let state = self.account(&provider.id).await?;
            return if state["expired"] == true {
                fail(format!("phiên đăng nhập {label} đã hết hạn (model {model}): hãy đăng nhập lại"))
            } else if state["signed_in"] != true {
                fail(format!("chưa đăng nhập {label} (model {model})"))
            } else {
                Ok(())
            };
        }
        match self.missing_key(provider) {
            Some(missing) => fail(format!("thiếu key cho model {model}: đặt {missing} trong .env hoặc môi trường (xem .env.example)")),
            None => Ok(()),
        }
    }

    /// The variables to set before `provider` can be called with a key; `None` when it already can.
    pub fn missing_key(&self, provider: &ProviderInfo) -> Option<String> {
        let sets = &provider.required_sets;
        if sets.is_empty() || sets.iter().any(|names| names.iter().all(|name| self.variables.real(name).is_some())) {
            return None;
        }
        Some(sets.iter().map(|names| names.join(" + ")).collect::<Vec<_>>().join(", hoặc "))
    }

    /// The environment without secrets and without the settings that [`Self::environment`] decides on.
    fn system_environment(&self) -> Env {
        let mut env = self.variables.for_programs();
        env.remove(NAMED_VARS);
        env.remove(CUSTOM_KEY_VAR);
        env
    }

    /// The key for a self-chosen endpoint. When TWINLEX_CUSTOM_API_KEY is there, even empty (the app always writes it for "Khác"), it is that
    /// value, or a placeholder when empty, never another provider's key. An old configuration file has no such variable: its endpoint keeps
    /// receiving the key of the provider the model's name starts with (`OPENAI_API_KEY` for `openai/<name>`), as it always did.
    /// An endpoint named by the file of the current folder receives only a key from that file.
    async fn custom_endpoint_key(&self, model: &str) -> Result<String, GatewayError> {
        let may_have = |name: &str| !self.variables.is_from_folder(API_BASE_VAR) || self.variables.is_from_folder(name);
        let key = match self.variables.get(CUSTOM_KEY_VAR).filter(|_| may_have(CUSTOM_KEY_VAR)) {
            Some(key) => Some(key.trim()),
            None => {
                let prefix = provider_of(model);
                let provider = self.providers().await?.iter().find(|provider| provider.prefix == prefix);
                let field = provider.and_then(|provider| provider.fields.iter().find(|field| field.secret));
                field.filter(|field| may_have(&field.name)).and_then(|field| self.variables.real(&field.name))
            }
        };
        Ok(key.filter(|key| !key.is_empty()).unwrap_or(NO_KEY).to_owned())
    }

    /// The gateway's environment for calls of `model`: the variables of every configured provider, or, with `api_base`, only the key for
    /// that server.
    pub async fn environment(&self, model: &str, api_base: Option<&str>) -> Result<Env, GatewayError> {
        let mut env = self.system_environment();
        let mut names: Vec<&str> =
            self.providers().await?.iter().flat_map(|provider| &provider.fields).map(|field| field.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        names.iter().for_each(|name| env.remove(name));
        if api_base.is_some() {
            env.set(NAMED_VARS, "");
            env.set(CUSTOM_KEY_VAR, self.custom_endpoint_key(model).await?);
            return Ok(env);
        }
        names.retain(|name| *name != CUSTOM_KEY_VAR && self.variables.real(name).is_some());
        for name in &names {
            env.set(name, self.variables.real(name).expect("just checked"));
        }
        env.set(NAMED_VARS, names.join(","));
        Ok(env)
    }

    /// The running gateway for `model`, started at the first call and started again if it died.
    pub async fn connect(&self, model: &str, api_base: Option<&str>) -> Result<Connection, GatewayError> {
        #[cfg(test)]
        if let Some(fixed) = &self.fixed {
            return fixed.clone();
        }
        let env = self.environment(model, api_base).await?;
        let key: Vec<_> = env.iter().map(|(name, value)| (name.to_owned(), value.to_owned())).collect();
        let mut running = self.running.lock().await;
        if let Some(gateway) = running.get_mut(&key)
            && gateway.process.try_wait().is_ok_and(|ended| ended.is_none())
        {
            return Ok(gateway.connection.clone());
        }
        let gateway = self.start(&env).await?;
        let connection = gateway.connection.clone();
        running.insert(key, gateway);
        Ok(connection)
    }

    async fn start(&self, env: &Env) -> Result<Running, GatewayError> {
        let mut process = self.spawn(&["serve"], env)?;
        let mut stdout = BufReader::new(process.stdout.take().expect("stdout is a pipe"));
        let mut first = String::new();
        let _ = timeout(START_TIMEOUT, stdout.read_line(&mut first)).await; // nothing read: the answer below is missing
        let answer = object(&first);
        let port = answer.as_ref().and_then(|answer| answer["port"].as_u64());
        let token = answer.as_ref().and_then(|answer| answer["token"].as_str());
        let (Some(port), Some(token)) = (port, token) else {
            let _ = process.kill().await;
            let ended = process.wait().await.map_or_else(|e| e.to_string(), |status| status.to_string());
            return fail(error_text(answer.as_ref()).unwrap_or_else(|| format!("{GATEWAY} không khởi động được ({ended})")));
        };
        register_secret(token);
        let connection = Connection { base_url: format!("http://127.0.0.1:{port}"), token: token.to_owned() };
        Ok(Running { process, _stdout: stdout, connection })
    }

    /// Asks every gateway to exit, and waits for it. A gateway exits by itself when this process ends; this is for a caller that wants to see
    /// the end.
    pub async fn close(&self) {
        for (_, mut gateway) in self.running.lock().await.drain() {
            drop(gateway.process.stdin.take()); // the request to exit
            if timeout(STOP_TIMEOUT, gateway.process.wait()).await.is_err() {
                let _ = gateway.process.kill().await;
            }
        }
    }

    #[cfg(test)]
    pub async fn running_count(&self) -> usize {
        self.running.lock().await.len()
    }

    #[cfg(test)]
    pub async fn kill_all(&self) {
        for gateway in self.running.lock().await.values_mut() {
            gateway.process.kill().await.unwrap();
        }
    }
}
