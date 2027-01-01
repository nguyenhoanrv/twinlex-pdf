//! Checks a configuration file and the connection to its model with the cheapest request there is.

use std::path::PathBuf;
use std::time::Instant;

use serde_json::{Value, json};

use crate::env::Env;
use crate::gateway::Gateways;
use crate::json::round;
use crate::llm::{Llm, Options};
use crate::redact::redact;
use crate::settings::{DEFAULT_MODEL, Settings};

#[derive(clap::Args)]
pub struct Args {
    /// file biến môi trường chứa key
    #[arg(long)]
    env_file: PathBuf,
    /// model cần kiểm (mặc định TWINLEX_MODEL trong file, rồi model mặc định)
    #[arg(long)]
    model: Option<String>,
}

#[cfg(test)]
impl Args {
    pub fn new(env_file: &std::path::Path, model: Option<&str>) -> Self {
        Self { env_file: env_file.to_owned(), model: model.map(str::to_owned) }
    }
}

/// The line the command prints: every error is a result of the check, in `error`.
pub async fn run(args: &Args, mut variables: Env) -> Value {
    let mut report = json!({"ok": false, "model": args.model, "latency_s": null, "price_known": null, "error": null});
    if let Err(e) = ask(args, &mut variables, &mut report).await {
        report["error"] = redact(&e.to_string()).into();
        if report["model"].is_null() {
            // The file is at fault: the model a translation would use.
            report["model"] = variables.get("TWINLEX_MODEL").filter(|model| !model.is_empty()).unwrap_or(DEFAULT_MODEL).into();
        }
    }
    report
}

async fn ask(args: &Args, variables: &mut Env, report: &mut Value) -> Result<(), Box<dyn std::error::Error>> {
    let file = &args.env_file;
    if !file.is_file() {
        return Err(format!("không đọc được file cấu hình {}", file.display()).into());
    }
    variables.load_file(file).map_err(|e| format!("không đọc được file cấu hình {}: {e}", file.display()))?;
    let settings = Settings::from_variables(variables, args.model.as_deref())?;
    let gateways = Gateways::new(variables.clone());
    for model in settings.models() {
        gateways.check_can_pay(model, settings.api_base.as_deref()).await?;
    }
    report["model"] = settings.model.as_str().into();
    let llm = Llm::new(&gateways, &settings.model, settings.api_base.as_deref(), 0.0, 1)?; // one attempt: report errors at once
    let started = Instant::now();
    // One token is always cut.
    let options = Options { max_tokens: Some(1), allow_truncated: true, ..Options::default() };
    llm.complete(&[json!({"role": "user", "content": "ping"})], options).await?;
    report["latency_s"] = round(started.elapsed().as_secs_f64(), 2).into();
    report["price_known"] = llm.usage().cost_usd.is_some().into();
    report["ok"] = true.into();
    Ok(())
}
