//! Signing in to and out of model accounts (Claude, ChatGPT...) through the model gateway's `login`, `logout` and `accounts` commands.
//!
//! Contract with the gateway: `packages/gateway/README.md` (one JSON object per stdout line; closing stdin cancels a sign-in). Contract with
//! the UI: `apps/desktop/src/translate/accounts.ts`.
//!
//! The tokens live in one file, `secrets/accounts.json`, next to the managed key file: only the gateway reads and writes it, and the
//! capability file denies the webview any read of that directory. Every core spawn gets its path in `TWINLEX_ACCOUNTS_FILE`
//! (`translate::prepare_core_child`). The webview only gets what the types below list: a gateway line is parsed into them and any other
//! field is dropped, so a token could not pass even if a line carried one.
//!
//! One sign-in runs at a time: starting another one, or `account_cancel_sign_in`, ends the running one and waits until its process is gone
//! (some providers need a fixed local port). When the app quits, the gateway's stdin closes with it and the sign-in ends by itself; it is
//! not killed, so it can finish writing the token file.

use crate::assist::AssistHost;
use crate::core_locator;
use crate::model_config::{ensure_private_dir, valid_provider_id};
use crate::proc_tree;
use crate::translate::prepare_core_child;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex as StdMutex, OnceLock};
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::State;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, watch, Mutex};
use tokio::time::Instant;
use url::{Host, Url};

/// The token file, in the same directory as `model_config::MODEL_FILE`.
pub const ACCOUNTS_FILE: &str = "accounts.json";
pub const ACCOUNTS_FILE_VAR: &str = "TWINLEX_ACCOUNTS_FILE";
/// Longer than the gateway waits for the token file's lock (45 s).
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_PASTE_LEN: usize = 8192;

static ACCOUNTS_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Set once at startup, so that every core spawn can pass the path on.
pub fn set_accounts_file(path: PathBuf) {
    let _ = ACCOUNTS_PATH.set(path);
}

pub fn accounts_file() -> Option<&'static Path> {
    ACCOUNTS_PATH.get().map(PathBuf::as_path)
}

// ---------- What the webview gets ----------

/// One account of the gateway's `accounts` command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountState {
    pub id: String,
    pub label: String,
    /// `plan` (a subscription) or `api` (paid per use).
    pub billing: String,
    pub signed_in: bool,
    /// The provider ended the sign-in: the user has to sign in again.
    pub expired: bool,
}

/// A step of a running sign-in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum SignInEvent {
    AuthUrl { url: String },
    DeviceCode { user_code: String, url: String, expires_in: Option<f64> },
    PasteAllowed,
    Progress { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    Closed,
    UnknownAccount,
    PortBusy,
    Timeout,
    Cancelled,
    /// Everything else, including a code this app does not know yet.
    #[serde(other)]
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInFailure {
    pub code: FailureCode,
    pub message: String,
}

impl SignInFailure {
    fn new(code: FailureCode, message: impl Into<String>) -> Self {
        SignInFailure { code, message: message.into() }
    }
    fn failed(message: impl Into<String>) -> Self {
        Self::new(FailureCode::Failed, message)
    }
    fn cancelled() -> Self {
        Self::new(FailureCode::Cancelled, "Đã hủy đăng nhập.")
    }
}

// ---------- Gateway lines ----------

#[derive(Debug, PartialEq)]
enum Line {
    Step(SignInEvent),
    End(Result<(), SignInFailure>),
}

/// The page is opened in the user's browser: only https, or http on this machine.
fn safe_url(raw: &str) -> bool {
    Url::parse(raw).is_ok_and(|url| match (url.scheme(), url.host()) {
        ("https", Some(_)) => true,
        ("http", Some(Host::Domain(name))) => name == "localhost",
        ("http", Some(Host::Ipv4(ip))) => ip.is_loopback(),
        ("http", Some(Host::Ipv6(ip))) => ip.is_loopback(),
        _ => false,
    })
}

/// A stdout line of `login`; `None` for a line this app does not know (a newer gateway may add events).
fn parse_line(line: &str) -> Option<Line> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    match value.get("event")?.as_str()? {
        "done" => Some(Line::End(Ok(()))),
        "error" => Some(Line::End(Err(serde_json::from_value(value).unwrap_or_else(|_| SignInFailure::failed("Đăng nhập không thành công."))))),
        _ => {
            let step: SignInEvent = serde_json::from_value(value).ok()?;
            match &step {
                SignInEvent::AuthUrl { url } | SignInEvent::DeviceCode { url, .. } if !safe_url(url) => {
                    Some(Line::End(Err(SignInFailure::failed("Địa chỉ trang đăng nhập không hợp lệ nên ứng dụng không mở."))))
                }
                _ => Some(Line::Step(step)),
            }
        }
    }
}

/// The address or code copied from the browser's last page, as one line for the gateway's stdin.
fn paste_line(raw: &str) -> Result<String, String> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("Hãy dán địa chỉ của trang cuối cùng trong trình duyệt.".into());
    }
    if text.len() > MAX_PASTE_LEN || text.chars().any(char::is_control) {
        return Err("Nội dung dán vào không phải một địa chỉ: hãy sao chép lại cả dòng địa chỉ của trình duyệt.".into());
    }
    Ok(format!("{text}\n"))
}

// ---------- Running the gateway ----------

/// Environment and process tree as for a core (the gateway itself ignores provider variables it is not told to use).
fn gateway_command(gateway: &Path, accounts_file: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(gateway);
    cmd.args(args);
    prepare_core_child(&mut cmd);
    cmd.env(ACCOUNTS_FILE_VAR, accounts_file).stderr(Stdio::null());
    cmd
}

/// Runs a command that answers with one JSON line (`accounts`, `logout`).
async fn run_command(gateway: &Path, accounts_file: &Path, args: &[&str]) -> Result<serde_json::Value, String> {
    let mut cmd = gateway_command(gateway, accounts_file, args);
    let child = cmd.stdin(Stdio::null()).spawn().map_err(|e| format!("Không chạy được cổng model ({}): {e}", gateway.display()))?;
    let output = match tokio::time::timeout(COMMAND_TIMEOUT, child.wait_with_output()).await {
        Ok(output) => output.map_err(|e| e.to_string())?,
        // `kill_on_drop`: the process is killed when the future is dropped.
        Err(_) => return Err("Cổng model không trả lời, đã dừng. Hãy thử lại.".into()),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let answer = stdout.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok());
    match answer {
        Some(answer) if output.status.success() => Ok(answer),
        Some(answer) if answer["error"]["message"].is_string() => Err(answer["error"]["message"].as_str().unwrap_or_default().to_string()),
        _ => Err(format!("Cổng model dừng bất ngờ ({}).", output.status)),
    }
}

async fn list(gateway: &Path, accounts_file: &Path) -> Result<Vec<AccountState>, String> {
    let mut answer = run_command(gateway, accounts_file, &["accounts"]).await?;
    serde_json::from_value(answer["accounts"].take()).map_err(|_| "Danh sách tài khoản của cổng model sai dạng.".to_string())
}

fn check_account_id(account: &str) -> Result<(), String> {
    if valid_provider_id(account) { Ok(()) } else { Err(format!("Tài khoản \"{account}\" không hợp lệ.")) }
}

async fn sign_out(gateway: &Path, accounts_file: &Path, account: &str) -> Result<(), String> {
    check_account_id(account)?;
    run_command(gateway, accounts_file, &["logout", account]).await.map(|_| ())
}

#[derive(Clone, Copy)]
struct Limits {
    /// The gateway gives up after 10 minutes and says so; this one is a little longer and only guards against a gateway that hangs.
    total: Duration,
    /// Time to exit after its stdin was closed.
    grace: Duration,
}

const LIMITS: Limits = Limits { total: Duration::from_secs(10 * 60 + 10), grace: Duration::from_secs(5) };

/// The running sign-in, if any.
pub struct SignIns {
    /// Number of the newest request; a sign-in whose number is no longer the newest has been cancelled or replaced.
    newest: watch::Sender<u64>,
    /// Held while a sign-in's process is alive.
    running: Mutex<()>,
    paste: StdMutex<Option<mpsc::Sender<String>>>,
}

impl Default for SignIns {
    fn default() -> Self {
        SignIns { newest: watch::Sender::new(0), running: Mutex::new(()), paste: StdMutex::new(None) }
    }
}

impl SignIns {
    fn next(&self) -> u64 {
        let mut ticket = 0;
        self.newest.send_modify(|newest| {
            *newest += 1;
            ticket = *newest;
        });
        ticket
    }

    fn set_paste(&self, sender: Option<mpsc::Sender<String>>) {
        *self.paste.lock().unwrap_or_else(|e| e.into_inner()) = sender;
    }

    /// Ends the running sign-in (if any); returns once its process is gone, so the account list read afterwards is final.
    async fn cancel(&self) {
        self.next();
        let _gone = self.running.lock().await;
    }

    fn paste(&self, raw: &str) -> Result<(), String> {
        let line = paste_line(raw)?;
        let sender = self.paste.lock().unwrap_or_else(|e| e.into_inner()).clone();
        sender.and_then(|s| s.try_send(line).ok()).ok_or_else(|| "Lần đăng nhập này đã kết thúc: hãy bấm đăng nhập lại.".to_string())
    }

    /// Runs `login account` to its end, passing its steps to `on_event`.
    async fn run(&self, gateway: &Path, accounts_file: &Path, account: &str, limits: Limits, on_event: impl Fn(SignInEvent)) -> Result<(), SignInFailure> {
        check_account_id(account).map_err(SignInFailure::failed)?;
        let ticket = self.next();
        let _running = self.running.lock().await;
        if *self.newest.borrow() != ticket {
            return Err(SignInFailure::cancelled());
        }
        let (paste_tx, paste_rx) = mpsc::channel(4);
        self.set_paste(Some(paste_tx));
        let result = self.drive(gateway_command(gateway, accounts_file, &["login", account]), ticket, limits, paste_rx, on_event).await;
        self.set_paste(None);
        result
    }

    async fn drive(&self, mut cmd: Command, ticket: u64, limits: Limits, mut paste: mpsc::Receiver<String>, on_event: impl Fn(SignInEvent)) -> Result<(), SignInFailure> {
        let mut child = cmd.stdin(Stdio::piped()).spawn().map_err(|e| SignInFailure::failed(format!("Không chạy được cổng model: {e}")))?;
        let pid = proc_tree::adopt(&mut child);
        let mut stdin = child.stdin.take();
        let mut lines = BufReader::new(child.stdout.take().ok_or_else(|| SignInFailure::failed("Không đọc được cổng model."))?).lines();
        let mut newest = self.newest.subscribe();
        let mut deadline = Instant::now() + limits.total;
        // Why this app ended the sign-in; its stdin is closed then and the gateway has `limits.grace` to exit.
        let mut stopped: Option<SignInFailure> = None;
        let answer = loop {
            tokio::select! {
                line = lines.next_line() => match line {
                    Ok(Some(line)) => match parse_line(&line) {
                        Some(Line::End(end)) => break Some(end),
                        Some(Line::Step(step)) if stopped.is_none() => on_event(step),
                        _ => {}
                    },
                    Ok(None) | Err(_) => break None,
                },
                Some(address) = paste.recv() => if let Some(pipe) = stdin.as_mut() {
                    // A write only fails when the gateway is gone, which the end of its stdout reports.
                    let _ = pipe.write_all(address.as_bytes()).await;
                    let _ = pipe.flush().await;
                },
                _ = async { newest.wait_for(|n| *n != ticket).await.is_ok() }, if stopped.is_none() => {
                    stopped = Some(SignInFailure::cancelled());
                    stdin = None;
                    deadline = Instant::now() + limits.grace;
                }
                _ = tokio::time::sleep_until(deadline) => {
                    if stopped.is_some() {
                        break None;
                    }
                    stopped = Some(SignInFailure::new(FailureCode::Timeout, "Quá 10 phút chưa đăng nhập xong."));
                    stdin = None;
                    deadline = Instant::now() + limits.grace;
                }
            }
        };
        drop(stdin);
        let status = match tokio::time::timeout(limits.grace, child.wait()).await {
            Ok(status) => status.ok(),
            Err(_) => {
                let _ = child.start_kill();
                child.wait().await.ok()
            }
        };
        if let Some(pid) = pid {
            proc_tree::sweep(pid).await;
        }
        match (answer, stopped) {
            // Also when the user cancelled too late: the tokens are saved, so say what is true.
            (Some(Ok(())), _) => Ok(()),
            (_, Some(why)) => Err(why),
            (Some(Err(failure)), None) => Err(failure),
            (None, None) => Err(SignInFailure::failed(match status {
                Some(status) => format!("Cổng model dừng giữa lúc đăng nhập ({status})."),
                None => "Cổng model dừng giữa lúc đăng nhập.".to_string(),
            })),
        }
    }
}

/// The assistant's core keeps a gateway running: a changed account stops it, and the next question starts a new one.
async fn reload_when_changed<E>(host: &AssistHost, result: Result<(), E>) -> Result<(), E> {
    if result.is_ok() {
        host.reload_keys().await;
    }
    result
}

// ---------- Commands ----------

/// The gateway and the token file; the directory is made private before the gateway writes there.
fn locate() -> Result<(PathBuf, &'static Path), String> {
    let file = accounts_file().ok_or("Không tìm thấy thư mục cấu hình của ứng dụng để lưu tài khoản.")?;
    if let Some(dir) = file.parent() {
        ensure_private_dir(dir)?;
    }
    Ok((core_locator::locate_gateway()?, file))
}

#[tauri::command]
pub async fn list_accounts() -> Result<Vec<AccountState>, String> {
    let (gateway, file) = locate()?;
    list(&gateway, file).await
}

/// Returns when the sign-in is over; meanwhile its steps go to `on_event`.
#[tauri::command]
pub async fn account_sign_in(host: State<'_, AssistHost>, sign_ins: State<'_, SignIns>, account: String, on_event: Channel<SignInEvent>) -> Result<(), SignInFailure> {
    let (gateway, file) = locate().map_err(SignInFailure::failed)?;
    let result = sign_ins
        .run(&gateway, file, &account, LIMITS, |event| {
            let _ = on_event.send(event); // fails only when the webview is gone
        })
        .await;
    reload_when_changed(&host, result).await
}

/// Passes on the address the user copied from the browser when the page could not come back to the app by itself.
#[tauri::command]
pub fn account_paste_address(sign_ins: State<'_, SignIns>, address: String) -> Result<(), String> {
    sign_ins.paste(&address)
}

#[tauri::command]
pub async fn account_cancel_sign_in(sign_ins: State<'_, SignIns>) -> Result<(), String> {
    sign_ins.cancel().await;
    Ok(())
}

#[tauri::command]
pub async fn account_sign_out(host: State<'_, AssistHost>, account: String) -> Result<(), String> {
    let (gateway, file) = locate()?;
    let result = sign_out(&gateway, file, &account).await;
    reload_when_changed(&host, result).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANARY: &str = "sk-ant-oat01-canary-token";

    #[test]
    fn only_known_fields_reach_the_webview() {
        let line = format!(r#"{{"event":"auth_url","url":"https://claude.ai/oauth?x=1","access":"{CANARY}"}}"#);
        let Some(Line::Step(step)) = parse_line(&line) else { panic!("phải là một bước") };
        assert_eq!(serde_json::to_string(&step).unwrap(), r#"{"event":"auth_url","url":"https://claude.ai/oauth?x=1"}"#);
        let line = format!(r#"{{"event":"error","code":"port_busy","message":"bận","refresh":"{CANARY}"}}"#);
        let Some(Line::End(Err(failure))) = parse_line(&line) else { panic!("phải là lỗi") };
        assert_eq!(serde_json::to_string(&failure).unwrap(), r#"{"code":"port_busy","message":"bận"}"#);
        let account: AccountState =
            serde_json::from_str(&format!(r#"{{"id":"claude","label":"Claude","billing":"plan","signed_in":true,"expired":false,"access":"{CANARY}"}}"#)).unwrap();
        assert!(!serde_json::to_string(&account).unwrap().contains(CANARY));
    }

    #[test]
    fn lines_of_the_gateway_contract_are_understood() {
        assert_eq!(
            parse_line(r#"{"event":"device_code","user_code":"AB-12","url":"https://x.ai/device","expires_in":null}"#),
            Some(Line::Step(SignInEvent::DeviceCode { user_code: "AB-12".into(), url: "https://x.ai/device".into(), expires_in: None }))
        );
        assert_eq!(parse_line(r#"{"event":"paste_allowed"}"#), Some(Line::Step(SignInEvent::PasteAllowed)));
        assert_eq!(parse_line(r#"{"event":"done","account":"claude"}"#), Some(Line::End(Ok(()))));
        for (code, expected) in [("closed", FailureCode::Closed), ("unknown_account", FailureCode::UnknownAccount), ("timeout", FailureCode::Timeout), ("cancelled", FailureCode::Cancelled), ("mã mới", FailureCode::Failed)] {
            let line = format!(r#"{{"event":"error","code":"{code}","message":"m"}}"#);
            assert_eq!(parse_line(&line), Some(Line::End(Err(SignInFailure::new(expected, "m")))));
        }
        for unknown in ["", "log lạ", "{}", r#"{"event":"mới"}"#] {
            assert_eq!(parse_line(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn only_https_or_local_pages_are_opened() {
        for good in ["https://claude.ai/oauth/authorize?code=true", "http://localhost:1455/auth", "http://127.0.0.1:53692/", "http://[::1]:1/"] {
            assert!(safe_url(good), "{good}");
        }
        for bad in ["http://claude.ai/", "file:///etc/passwd", "javascript:alert(1)", "mailto:a@b.c", "không phải url", ""] {
            assert!(!safe_url(bad), "{bad}");
            let line = serde_json::json!({"event": "auth_url", "url": bad}).to_string();
            assert!(matches!(parse_line(&line), Some(Line::End(Err(_)))), "{bad}");
        }
    }

    #[test]
    fn a_pasted_address_is_always_one_line() {
        assert_eq!(paste_line("  http://localhost:1455/cb?code=a#b \n").unwrap(), "http://localhost:1455/cb?code=a#b\n");
        for bad in ["", "  \n", "a\nb", &"x".repeat(MAX_PASTE_LEN + 1)] {
            assert!(paste_line(bad).is_err());
        }
        assert!(SignIns::default().paste("http://localhost/").unwrap_err().contains("đã kết thúc"), "không có lần đăng nhập nào đang chạy");
    }

    /// The real gateway of this repository (skipped when not built). Neither call reaches a provider.
    #[tokio::test]
    async fn the_built_gateway_speaks_this_contract() {
        let Some(gateway) = core_locator::repo_root().map(|root| core_locator::repo_gateway(&root)).filter(|p| p.is_file()) else {
            eprintln!("bỏ qua: chưa build cổng (npm run build --workspace @twinlex/gateway)");
            return;
        };
        let file = std::env::temp_dir().join(format!("twinlex-accounts-real-{}", std::process::id())).join(ACCOUNTS_FILE);
        let accounts = list(&gateway, &file).await.unwrap();
        assert!(accounts.iter().any(|a| a.id == "claude" && !a.signed_in && !a.expired), "{accounts:?}");
        assert!(sign_out(&gateway, &file, "khong-co").await.unwrap_err().contains("không biết tài khoản"));
        let failure = SignIns::default().run(&gateway, &file, "khong-co", LIMITS, |_| {}).await.unwrap_err();
        assert_eq!(failure.code, FailureCode::UnknownAccount);

        // A signed-in account: its state reaches the webview, its tokens do not.
        let credential = serde_json::json!({ "type": "oauth", "access": CANARY, "refresh": CANARY, "expires": 4_102_444_800_000_u64 });
        let tokens = serde_json::json!({ "version": 1, "device_id": "device-1", "accounts": { "anthropic": { "credential": credential } } });
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, tokens.to_string()).unwrap();
        let accounts = list(&gateway, &file).await.unwrap();
        assert!(accounts.iter().any(|a| a.id == "claude" && a.signed_in), "{accounts:?}");
        assert!(!serde_json::to_string(&accounts).unwrap().contains(CANARY));
        sign_out(&gateway, &file, "claude").await.unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains(CANARY), "đăng xuất thì token không còn trên máy");
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// Tests with a fake gateway, which is a shell script.
    #[cfg(unix)]
    mod with_fake_gateway {
        use super::*;
        use crate::assist::tests::{host_with_core, slow_core};
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Arc;

        const QUICK: Limits = Limits { total: Duration::from_secs(20), grace: Duration::from_millis(500) };
        const AUTH: &str = r#"echo '{"event":"auth_url","url":"https://example.test/login"}'"#;
        const PASTE: &str = r#"echo '{"event":"paste_allowed"}'"#;
        const DONE: &str = r#"echo '{"event":"done","account":"claude"}'"#;
        const CANCELLED: &str = r#"echo '{"event":"error","code":"cancelled","message":"đã hủy"}'; exit 1"#;

        struct Fake {
            dir: PathBuf,
            gateway: PathBuf,
            file: PathBuf,
        }

        impl Fake {
            fn new(name: &str, script: &str) -> Self {
                let dir = std::env::temp_dir().join(format!("twinlex-accounts-{name}-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                let gateway = dir.join("gateway.sh");
                std::fs::write(&gateway, format!("#!/bin/sh\ncd '{}'\n{script}\n", dir.display())).unwrap();
                std::fs::set_permissions(&gateway, std::fs::Permissions::from_mode(0o755)).unwrap();
                Fake { file: dir.join(ACCOUNTS_FILE), gateway, dir }
            }
            fn read(&self, name: &str) -> String {
                std::fs::read_to_string(self.dir.join(name)).unwrap_or_default().trim().to_string()
            }
            async fn wait_for(&self, name: &str) {
                for _ in 0..200 {
                    if self.dir.join(name).exists() {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                panic!("hết giờ chờ {name}");
            }
        }

        impl Drop for Fake {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }

        type Seen = Arc<StdMutex<Vec<SignInEvent>>>;

        fn start(fake: &Arc<Fake>, sign_ins: &Arc<SignIns>, limits: Limits) -> (Seen, tokio::task::JoinHandle<Result<(), SignInFailure>>) {
            let (seen, fake, sign_ins) = (Seen::default(), fake.clone(), sign_ins.clone());
            let events = seen.clone();
            let task = tokio::spawn(async move { sign_ins.run(&fake.gateway, &fake.file, "claude", limits, |e| events.lock().unwrap().push(e)).await });
            (seen, task)
        }

        #[tokio::test]
        async fn sign_in_relays_the_steps_and_the_pasted_address() {
            let script = format!("echo \"$*|$TWINLEX_ACCOUNTS_FILE\" > call\n{AUTH}\n{PASTE}\ntouch waiting\nread line\necho \"$line\" > pasted\n{DONE}");
            let fake = Arc::new(Fake::new("paste", &script));
            let sign_ins = Arc::new(SignIns::default());
            let (seen, task) = start(&fake, &sign_ins, QUICK);
            fake.wait_for("waiting").await;
            sign_ins.paste(" http://localhost:1/cb?code=abc ").unwrap();
            assert_eq!(task.await.unwrap(), Ok(()));
            assert_eq!(*seen.lock().unwrap(), [SignInEvent::AuthUrl { url: "https://example.test/login".into() }, SignInEvent::PasteAllowed]);
            assert_eq!(fake.read("pasted"), "http://localhost:1/cb?code=abc");
            assert_eq!(fake.read("call"), format!("login claude|{}", fake.file.display()));
            assert!(sign_ins.paste("http://localhost/").is_err(), "đã xong thì không nhận nữa");
        }

        #[tokio::test]
        async fn cancel_closes_stdin_and_waits_for_the_process() {
            let fake = Arc::new(Fake::new("cancel", &format!("{AUTH}\ntouch waiting\nread line\nsleep 0.2\ntouch ended\n{CANCELLED}")));
            let sign_ins = Arc::new(SignIns::default());
            let (_, task) = start(&fake, &sign_ins, QUICK);
            fake.wait_for("waiting").await;
            sign_ins.cancel().await;
            assert!(fake.dir.join("ended").exists(), "cổng tự kết thúc trước khi lệnh hủy trả về");
            assert_eq!(task.await.unwrap().unwrap_err().code, FailureCode::Cancelled);
        }

        #[tokio::test]
        async fn a_sign_in_that_finished_despite_cancel_is_reported_as_done() {
            let fake = Arc::new(Fake::new("late", &format!("touch waiting\nread line\n{DONE}")));
            let sign_ins = Arc::new(SignIns::default());
            let (_, task) = start(&fake, &sign_ins, QUICK);
            fake.wait_for("waiting").await;
            sign_ins.cancel().await;
            assert_eq!(task.await.unwrap(), Ok(()));
        }

        #[tokio::test]
        async fn a_gateway_that_hangs_is_killed_after_the_limit() {
            let fake = Arc::new(Fake::new("hang", "echo $$ > pid\nexec sleep 60"));
            let limits = Limits { total: Duration::from_millis(500), grace: Duration::from_millis(200) };
            let started = Instant::now();
            let (_, task) = start(&fake, &Arc::new(SignIns::default()), limits);
            assert_eq!(task.await.unwrap().unwrap_err().code, FailureCode::Timeout);
            assert!(started.elapsed() < Duration::from_secs(10));
            assert!(!proc_tree::alive(fake.read("pid").parse().unwrap()), "không để lại tiến trình");
        }

        #[tokio::test]
        async fn a_new_sign_in_replaces_the_running_one() {
            let fake = Arc::new(Fake::new("replace", &format!("if mkdir first 2>/dev/null; then touch waiting; read line; {CANCELLED}; fi\n{DONE}")));
            let sign_ins = Arc::new(SignIns::default());
            let (_, first) = start(&fake, &sign_ins, QUICK);
            fake.wait_for("waiting").await;
            let (_, second) = start(&fake, &sign_ins, QUICK);
            assert_eq!(first.await.unwrap().unwrap_err().code, FailureCode::Cancelled);
            assert_eq!(second.await.unwrap(), Ok(()));
        }

        #[tokio::test]
        async fn errors_and_a_crash_are_reported() {
            let sign_ins = SignIns::default();
            let busy = Fake::new("busy", r#"echo '{"event":"error","code":"port_busy","message":"cổng đăng nhập đang bận"}'; exit 1"#);
            let failure = sign_ins.run(&busy.gateway, &busy.file, "chatgpt", QUICK, |_| {}).await.unwrap_err();
            assert_eq!(failure, SignInFailure::new(FailureCode::PortBusy, "cổng đăng nhập đang bận"));
            let crash = Fake::new("crash", "exit 7");
            let failure = sign_ins.run(&crash.gateway, &crash.file, "claude", QUICK, |_| {}).await.unwrap_err();
            assert_eq!(failure.code, FailureCode::Failed);
            assert!(failure.message.contains('7'), "{}", failure.message);
            assert!(sign_ins.run(&crash.gateway, &crash.file, "--help", QUICK, |_| {}).await.unwrap_err().message.contains("không hợp lệ"));
            let missing = sign_ins.run(Path::new("/khong/co/cong"), &crash.file, "claude", QUICK, |_| {}).await.unwrap_err();
            assert!(missing.message.contains("Không chạy được"), "{}", missing.message);
        }

        #[tokio::test]
        async fn accounts_and_sign_out_read_the_answer_or_the_error() {
            let ok = Fake::new(
                "list",
                r#"echo "$*" >> calls
case "$1" in
  accounts) echo '{"accounts":[{"id":"claude","label":"Claude","billing":"plan","signed_in":true,"expired":false}]}';;
  logout) echo '{"account":"claude","signed_in":false}';;
esac"#,
            );
            let accounts = list(&ok.gateway, &ok.file).await.unwrap();
            assert_eq!(accounts, [AccountState { id: "claude".into(), label: "Claude".into(), billing: "plan".into(), signed_in: true, expired: false }]);
            sign_out(&ok.gateway, &ok.file, "claude").await.unwrap();
            assert!(sign_out(&ok.gateway, &ok.file, "-x").await.is_err());
            assert_eq!(ok.read("calls"), "accounts\nlogout claude", "mã sai không tới cổng");
            let broken = Fake::new("broken", r#"echo '{"error":{"code":"internal","message":"file tài khoản bị hỏng"}}'; exit 1"#);
            assert_eq!(list(&broken.gateway, &broken.file).await.unwrap_err(), "file tài khoản bị hỏng");
            let silent = Fake::new("silent", "exit 3");
            assert!(list(&silent.gateway, &silent.file).await.unwrap_err().contains('3'));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn a_changed_account_restarts_the_assistant_and_a_failure_does_not() {
            let (host, _) = host_with_core(slow_core("accounts", "0")).await;
            host.ask("a", "{}".into()).await.unwrap();
            let pid = host.current_pid().await.unwrap();
            let failed = reload_when_changed(&host, Err(SignInFailure::cancelled())).await;
            assert!(failed.is_err());
            assert_eq!(host.current_pid().await, Some(pid), "không đổi tài khoản thì trợ lý chạy tiếp");
            reload_when_changed::<String>(&host, Ok(())).await.unwrap();
            assert_eq!(host.current_pid().await, None, "câu hỏi kế tiếp chạy tiến trình mới");
            host.shutdown();
        }
    }
}
