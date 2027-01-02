//! The arguments that choose the models and how fast they are called.

use std::path::PathBuf;

use crate::env::Env;
use crate::settings::Settings;

#[derive(clap::Args)]
pub struct ModelArgs {
    /// file biến môi trường
    #[arg(long, default_value = ".env")]
    env_file: PathBuf,
    /// model dạng nhà-cung-cấp/tên, ví dụ openrouter/deepseek/deepseek-chat, anthropic/claude-sonnet-4-5
    #[arg(long)]
    model: Option<String>,
    /// model cho lượt soát (mặc định giống --model)
    #[arg(long)]
    review_model: Option<String>,
    /// model cho lượt 0 rút thuật ngữ (mặc định giống --model)
    #[arg(long)]
    glossary_model: Option<String>,
    /// base URL máy chủ OpenAI-compatible tự chọn
    #[arg(long)]
    api_base: Option<String>,
    /// số request mỗi giây tới nhà cung cấp (mặc định 8)
    #[arg(long)]
    qps: Option<f64>,
    /// số luồng song song của lượt 0 rút thuật ngữ và, khi dịch, của các trang mục lục (mặc định 16)
    #[arg(long)]
    workers: Option<usize>,
}

impl ModelArgs {
    /// The arguments count more than the variables.
    pub fn settings(&self, variables: &mut Env) -> anyhow::Result<Settings> {
        if self.env_file.is_file() {
            variables.load_file(&self.env_file)?;
        }
        let chosen = [
            ("TWINLEX_REVIEW_MODEL", self.review_model.clone()),
            ("TWINLEX_GLOSSARY_MODEL", self.glossary_model.clone()),
            ("TWINLEX_API_BASE", self.api_base.clone()),
            ("TWINLEX_QPS", self.qps.map(|qps| qps.to_string())),
            ("TWINLEX_WORKERS", self.workers.map(|workers| workers.to_string())),
        ];
        for (name, value) in chosen {
            if let Some(value) = value {
                variables.set(name, value);
            }
        }
        Ok(Settings::from_variables(variables, self.model.as_deref())?)
    }
}
