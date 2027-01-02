//! Translates a PDF into Vietnamese.
//!
//! The command takes every argument of the Python core's, which still translates some documents ([`is_ours`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::blocking::Blocking;
use crate::cancel::{self, CancellationToken};
use crate::env::Env;
use crate::events::Progress;
use crate::file_errors::code_of;
use crate::gateway::Gateways;
use crate::onnx_temp;
use crate::image_page;
use crate::pipeline::{self, OcrMode, Options, Retranslate, Work};
use crate::redact::log;
use crate::settings::Settings;
use crate::source_lang::{ENGLISH, JAPANESE};

/// The exit code of a run the user stopped.
const CANCELLED: i32 = 130;

#[derive(clap::Args)]
pub struct Args {
    /// PDF cần dịch
    pdf: PathBuf,
    /// thư mục đầu ra (mặc định <tên>-vi/ cạnh file gốc)
    #[arg(long)]
    out: Option<PathBuf>,
    /// CSV thuật ngữ đã có (source,target,tgt_lng); bỏ qua lượt 0
    #[arg(long)]
    glossary: Option<PathBuf>,
    /// CSV bảng ngành làm tham chiếu cho lượt 0 (mặc định bảng AI/NLP đi kèm)
    #[arg(long)]
    core: Option<PathBuf>,
    /// tắt lượt soát từng đoạn (nhanh hơn, rẻ hơn); bảng thuật ngữ vẫn được soát
    #[arg(long)]
    no_review: bool,
    /// OCR cho PDF scan (mặc định tự phát hiện)
    #[arg(long, default_value = "auto", value_parser = ["auto", "force", "skip"])]
    ocr: String,
    /// ngôn ngữ của tài liệu: auto = tự nhận từ chữ của PDF (bản scan: OCR nhanh vài trang đầu), en tiếng Anh, ja tiếng Nhật (chữ ngang).
    /// Dựng lại và dịch thêm dùng ngôn ngữ của bản dịch đã có
    #[arg(long, default_value = "auto", value_parser = ["auto", ENGLISH, JAPANESE])]
    source_lang: String,
    /// An old name of --source-lang.
    #[arg(long, hide = true, value_parser = ["eng", "jpn"])]
    ocr_lang: Option<String>,
    /// trang chỉ có ảnh (slide xuất ảnh, ảnh chụp, scan): auto = đọc chữ trong ảnh rồi vẽ lại chữ dịch với màu, font, cỡ lấy từ ảnh;
    /// overlay = luôn vẽ lại; babeldoc = luôn OCR rồi dàn trang như trang có chữ (ô trắng chữ đen)
    #[arg(long, default_value = "auto", value_parser = ["auto", "overlay", "babeldoc"])]
    image_mode: String,
    /// trang cần dịch: 1,2,5-8
    #[arg(long, allow_hyphen_values = true)]
    pages: Option<String>,
    /// dịch lại từ đầu dù đã có bản dịch
    #[arg(long)]
    ignore_cache: bool,
    /// dựng lại bản dịch đã có trong --out từ bộ nhớ dịch (translations.json) cộng chỗ sửa tay (overrides.json, glossary-user.csv); chỉ các
    /// đoạn thiếu hoặc bị sửa thuật ngữ mới gọi LLM; hỏng thì bản cũ còn nguyên
    #[arg(long)]
    rebuild: bool,
    /// dịch thêm các trang của --pages chưa dịch vào bản dịch của cuốn sách đã có trong --out (cần --out và --pages): chỉ trang mới gọi LLM,
    /// bản dịch, highlight, ghi chú và chỗ sửa cũ giữ nguyên; hỏng thì bản cũ còn nguyên
    #[arg(long)]
    append: bool,
    /// đi cùng --append: các trang đã dịch trong --pages được dịch lại trong cùng lần chạy. reuse = dùng lại câu đã lưu trong bộ nhớ dịch;
    /// fresh = gửi lại LLM các đoạn chỉ có ở những trang đó. Chỗ sửa tay vẫn được áp
    #[arg(long, value_parser = ["reuse", "fresh"])]
    retranslate: Option<String>,
    /// không dựng lại trang mục lục theo cột của trang gốc
    #[arg(long)]
    no_toc: bool,
    /// không vẽ lại tiêu đề bị thu nhỏ và không lấy lại bản gốc cho danh sách tài liệu tham khảo
    #[arg(long)]
    no_retouch: bool,
    /// không dịch chữ trong hình dạng ảnh của trang có chữ (sơ đồ, nhãn trục, bảng chụp)
    #[arg(long)]
    no_figure_labels: bool,
    /// stdout chỉ in JSON mỗi dòng một sự kiện (stage, progress, done, error); log người đọc đi stderr
    #[arg(long)]
    progress_json: bool,
    /// hủy (dọn dẹp rồi thoát mã 130) khi stdin bị đóng; app dùng trên Windows, nơi không có SIGTERM
    #[arg(long)]
    cancel_on_stdin_eof: bool,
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
    /// số luồng song song của lượt 0 rút thuật ngữ và của các trang mục lục (mặc định 16)
    #[arg(long)]
    workers: Option<usize>,
    /// The port of the Python core's proxy; this engine has none.
    #[arg(long = "port", hide = true)]
    _port: Option<u16>,
    /// How long a request through that proxy may take.
    #[arg(long = "timeout", hide = true)]
    _timeout: Option<u64>,
}

impl Args {
    fn source_lang(&self) -> Option<&'static str> {
        let named = match self.source_lang.as_str() {
            ENGLISH => Some(ENGLISH),
            JAPANESE => Some(JAPANESE),
            _ => None,
        };
        named.or(self.ocr_lang.as_deref().map(|lang| if lang == "jpn" { JAPANESE } else { ENGLISH }))
    }

    /// Refuses arguments that do not go together.
    fn check(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.append || self.retranslate.is_none(),
            "--retranslate chỉ đi cùng --append (dịch lại trang trong bản dịch đã có)"
        );
        if let (Some(ocr_lang), Some(lang)) = (&self.ocr_lang, self.source_lang()) {
            let alias = if ocr_lang == "jpn" { JAPANESE } else { ENGLISH };
            anyhow::ensure!(alias == lang, "--ocr-lang {ocr_lang} (nguồn {alias}) khác --source-lang {lang}");
        }
        anyhow::ensure!(!self.append || !self.rebuild && !self.ignore_cache, "--append không đi cùng --rebuild hay --ignore-cache");
        Ok(())
    }

    fn work(&self) -> Work {
        let retranslate = self.retranslate.as_deref().map(|mode| if mode == "fresh" { Retranslate::Fresh } else { Retranslate::Reuse });
        match (self.append, self.rebuild) {
            (true, _) => Work::Append { retranslate },
            (false, true) => Work::Rebuild,
            (false, false) => Work::Translate,
        }
    }

    fn options(&self) -> Options {
        Options {
            pdf: self.pdf.clone(),
            out: self.out.clone(),
            glossary: self.glossary.clone(),
            core: self.core.clone(),
            review: !self.no_review,
            source_lang: self.source_lang(),
            ocr: match self.ocr.as_str() {
                "force" => OcrMode::Force,
                "skip" => OcrMode::Skip,
                _ => OcrMode::Auto,
            },
            image_mode: match self.image_mode.as_str() {
                "babeldoc" => "babeldoc",
                "overlay" => "overlay",
                _ => "auto",
            },
            image_engine: image_page::read::Engine::default(),
            pages: self.pages.clone(),
            ignore_cache: self.ignore_cache,
            work: self.work(),
            toc: !self.no_toc,
            figure_labels: !self.no_figure_labels,
            retouch: !self.no_retouch,
        }
    }

    /// The arguments count more than the variables.
    fn settings(&self, variables: &mut Env) -> anyhow::Result<Settings> {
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

/// Whether this engine is the one for what the arguments ask for, with this document.
pub fn is_ours(args: &Args) -> bool {
    let wants_more = args.ocr == "force" || args.ocr_lang.is_some() || args.image_mode == "overlay";
    let options = args.options();
    !wants_more && pipeline::is_covered(&options) && !pipeline::has_figures(&options)
}

/// Says that the user stopped the command, and returns the exit code for it.
pub fn cancelled(as_events: bool) -> i32 {
    let progress = Progress::new(as_events);
    progress.error("Đã hủy", None, true, None);
    progress.log("đã hủy");
    CANCELLED
}

/// Runs the command until `cancel` is cancelled, and returns the exit code.
pub fn run(args: &Args, mut variables: Env, cancel: &CancellationToken) -> i32 {
    onnx_temp::sweep(); // what runs that were killed left behind
    let progress = Arc::new(Progress::new(args.progress_json));
    let finished = match super::runtime() {
        Ok(runtime) => runtime.block_on(work(args, &mut variables, &progress, cancel)),
        Err(e) => Err(e.into()),
    };
    onnx_temp::sweep();
    match finished {
        Ok(()) => 0,
        Err(_) if cancel.is_cancelled() => cancelled(args.progress_json),
        Err(e) => {
            let (message, run_log) = (format!("{e:#}"), args.options().out_dir().join("run.log"));
            let run_log: Option<&Path> = run_log.exists().then_some(&run_log);
            progress.error(&message, run_log, false, e.chain().find_map(code_of).as_deref());
            log(format!("lỗi: {message}"));
            1
        }
    }
}

/// The translation has a thread of its own; this one drives its model calls.
async fn work(args: &Args, variables: &mut Env, progress: &Arc<Progress>, cancel: &CancellationToken) -> anyhow::Result<()> {
    if args.cancel_on_stdin_eof {
        cancel::on_eof(cancel::take_stdin()?, cancel);
    }
    args.check()?;
    let settings = args.settings(variables)?;
    let gateways = Gateways::new(variables.clone());
    let blocking = Blocking::new(cancel.clone());
    let job = {
        let options = Options { image_engine: image_page::read::Engine::choose(variables)?, ..args.options() };
        let (gateways, progress) = (gateways.clone(), progress.clone());
        move || pipeline::translate(&options, &settings, &gateways, &progress, &blocking)
    };
    let finished = tokio::task::spawn_blocking(job).await;
    gateways.close().await;
    finished?
}
