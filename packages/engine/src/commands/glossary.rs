//! Finds the terms of a document and writes their table, as the first pass of a translation does, without translating.

use std::path::PathBuf;

use anyhow::Context;

use super::model_args::ModelArgs;
use super::plain::{self, get, say};
use crate::blocking::Blocking;
use crate::cancel::CancellationToken;
use crate::downloads::{self, OCR_MODELS};
use crate::env::Env;
use crate::file_errors::check_input;
use crate::gateway::Gateways;
use crate::glossary::{self, GlossaryError, fingerprint, sha256_of};
use crate::pipeline::calls::Models;
use crate::settings::Settings;
use crate::source_lang::{self, ENGLISH, JAPANESE, detect_pictures};
use crate::{image_pages, page_text, pages, scan};

#[derive(clap::Args)]
pub struct Args {
    #[command(flatten)]
    table: Table,
    #[command(flatten)]
    models: ModelArgs,
}

#[derive(Clone, clap::Args)]
struct Table {
    /// PDF cần rút thuật ngữ
    pdf: PathBuf,
    /// CSV kết quả; báo cáo nằm cạnh nó, tên kết thúc bằng .report.json
    #[arg(long)]
    out: PathBuf,
    /// CSV bảng ngành làm tham chiếu (mặc định bảng AI/NLP đi kèm, theo ngôn ngữ nguồn)
    #[arg(long)]
    core: Option<PathBuf>,
    /// trang cần rút thuật ngữ: 1,2,5-8
    #[arg(long, allow_hyphen_values = true)]
    pages: Option<String>,
    /// ngôn ngữ của tài liệu: auto = tự nhận từ chữ của PDF, en tiếng Anh, ja tiếng Nhật
    #[arg(long, default_value = "auto", value_parser = ["auto", ENGLISH, JAPANESE])]
    source_lang: String,
    /// không cho model soát lại bảng
    #[arg(long)]
    no_review: bool,
}

/// Runs the command and returns the exit code.
pub fn run(args: &Args, mut variables: Env, cancel: &CancellationToken) -> i32 {
    plain::run(cancel, |blocking| async move {
        let settings = args.models.settings(&mut variables)?;
        let gateways = Gateways::new(variables);
        let models = Models::new(&settings, &gateways, &blocking)?;
        let table = args.table.clone();
        let finished = tokio::task::spawn_blocking(move || table.make(&settings, &models, &blocking)).await;
        gateways.close().await;
        finished?
    })
}

impl Table {
    fn make(&self, settings: &Settings, models: &Models, blocking: &Blocking) -> anyhow::Result<()> {
        check_input(&self.pdf)?;
        let text = page_text::read(&self.pdf)?;
        let (pages, review) = (self.pages.as_deref(), !self.no_review);
        let selected = pages::parse(pages, text.len())?;
        let wanted = [ENGLISH, JAPANESE].into_iter().find(|lang| *lang == self.source_lang);
        let read_pictures = |pages: &[usize], others_have_text: bool| {
            let pages = image_pages::to_read_for_language(&self.pdf, &text, pages, others_have_text)?;
            if pages.is_empty() {
                return Ok(None);
            }
            say("== Nhận ngôn ngữ nguồn: OCR nhanh các trang đầu của bản scan");
            let home = downloads::home()?;
            get(&OCR_MODELS, &home, blocking)?;
            let readers = scan::Readers::new(&home, 1);
            detect_pictures(&pages, |page| {
                blocking.check()?;
                scan::quick_text(&self.pdf, page, &readers)
            })
            .map(Some)
        };
        let (lang, how) = source_lang::resolve(wanted, &text, selected.as_ref(), say, Some(read_pictures))?;
        say(format!("== Ngôn ngữ nguồn: {} ({how})", source_lang::name(lang)));
        let core = match &self.core {
            Some(path) => std::fs::read_to_string(path).with_context(|| format!("không đọc được bảng ngành {}", path.display()))?,
            None => source_lang::core_table(lang).to_owned(),
        };
        let job = glossary::Job {
            pdf: &self.pdf,
            pages: &text,
            selected: selected.as_ref(),
            core: &core,
            out: &self.out,
            model: &models.glossary,
            workers: settings.workers,
            review,
            source_lang: lang,
            resume: None,
            fingerprint: fingerprint(&sha256_of(&self.pdf)?, pages, &core, &settings.glossary_model, review, lang),
            log: &say,
            progress: &|_, _| {},
        };
        job.run().map_err(GlossaryError::cause)?;
        Ok(())
    }
}
