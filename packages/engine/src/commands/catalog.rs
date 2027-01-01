//! The providers, accounts and models the app offers in its settings.
//!
//! The lists come from the model gateway (`twinlex-gateway catalog`) and are passed on unchanged. Without a provider it is the provider table.
//! With `--provider` it adds that provider's models, either from the gateway's bundled list (offline, fixed by its version) or, with `--live`,
//! from the provider itself. The bundled list is not complete; the app lets the user type any model, these lists are only suggestions.

use std::path::PathBuf;

use crate::env::Env;
use crate::gateway::{CUSTOM_KEY_VAR, Gateways, NAMED_VARS};
use crate::json::line;

#[derive(clap::Args)]
pub struct Args {
    /// id provider cần liệt kê model, ví dụ openrouter, anthropic, claude, other (lệnh không tham số liệt kê mọi id)
    #[arg(long)]
    provider: Option<String>,
    /// hỏi thẳng provider (cần key trong --env-file, hoặc đã đăng nhập) thay vì danh mục đi kèm
    #[arg(long)]
    live: bool,
    /// file biến môi trường chứa key, chỉ để liệt kê trực tiếp
    #[arg(long)]
    env_file: Option<PathBuf>,
    /// base URL của endpoint tương thích OpenAI (bắt buộc với provider other khi --live)
    #[arg(long)]
    base_url: Option<String>,
}

#[cfg(test)]
impl Args {
    pub fn new(provider: Option<&str>, live: bool, env_file: Option<&std::path::Path>, base_url: Option<&str>) -> Self {
        Self { provider: provider.map(str::to_owned), live, env_file: env_file.map(Into::into), base_url: base_url.map(str::to_owned) }
    }
}

/// The line the command prints (packages/contracts/schema/model-catalog.schema.json).
pub async fn run(args: &Args, mut variables: Env) -> Result<String, String> {
    let live = args.live.then_some(args.provider.as_deref().unwrap_or_default());
    if live == Some("") {
        return Err("--live cần --provider".into());
    }
    if let Some(file) = args.env_file.as_deref().filter(|file| file.is_file()) {
        variables.load_file(file).map_err(|e| format!("không đọc được file cấu hình {}: {e}", file.display()))?;
    }
    if live == Some("openrouter") {
        variables.adopt_legacy_openrouter_key();
    }
    let mut command = vec!["catalog".to_owned()];
    command.extend(args.provider.as_ref().map(|id| format!("--provider={id}")));
    command.extend(live.map(|_| "--live".to_owned()));
    command.extend(args.base_url.as_ref().filter(|url| !url.is_empty()).map(|url| format!("--base-url={url}")));
    let command: Vec<&str> = command.iter().map(String::as_str).collect();

    let gateways = Gateways::new(variables);
    let environment = match live {
        Some(id) => Some(live_environment(&gateways, id).await?),
        None => None,
    };
    gateways.command(&command, environment.as_ref()).await.map(|answer| line(&answer)).map_err(|e| e.to_string())
}

/// The gateway's environment for a live list. The self-chosen endpoint (`other`) gets only its own key, never another provider's, and no key
/// at all when that is empty.
async fn live_environment(gateways: &Gateways, id: &str) -> Result<Env, String> {
    let providers = gateways.providers().await.map_err(|e| e.to_string())?;
    let missing = providers.iter().find(|provider| provider.id == id).and_then(|provider| Some((gateways.missing_key(provider)?, provider)));
    if let Some((missing, provider)) = missing {
        return Err(format!("thiếu key {missing} để lấy danh sách model của {}", provider.label));
    }
    let mut variables = gateways.environment("", None).await.map_err(|e| e.to_string())?;
    if id == "other" {
        variables.set(NAMED_VARS, "");
        variables.set(CUSTOM_KEY_VAR, gateways.variables().get(CUSTOM_KEY_VAR).unwrap_or_default());
    }
    Ok(variables)
}
