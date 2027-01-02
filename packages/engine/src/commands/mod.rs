//! The commands that run in this engine, and their arguments.

pub mod annotate;
pub mod assist;
pub mod catalog;
pub mod check;
pub mod glossary;
mod model_args;
pub mod ocr;
mod plain;
pub mod translate;

use std::ffi::OsString;
use std::io::{self, Write};

use clap::error::ErrorKind;
use clap::{Parser, Subcommand};

use crate::cancel::CancellationToken;
use crate::env::Env;
use crate::json::line;
use crate::redact::log;
use crate::{Engine, engine_for};

// What argparse, which reads the arguments of the other commands, allows too: a shortened option, and one given twice.
#[derive(Parser)]
#[command(name = "twinlex", version, about = "Dịch PDF sang tiếng Việt và làm việc với bản dịch", infer_long_args = true, args_override_self = true, disable_help_subcommand = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
#[command(infer_long_args = true, args_override_self = true)]
enum Command {
    /// xuất highlight và ghi chú (notes.json của app) ra PDF dạng annotation để mở bằng Preview
    Annotate(annotate::Args),
    /// trợ lý đọc chạy thường trực: nhận câu hỏi JSONL ở stdin, stream câu trả lời tiếng Việt ở stdout
    Assist(assist::Args),
    /// danh sách provider (không tham số) hoặc model gợi ý của một provider; in một dòng JSON khớp model-catalog.schema.json
    Catalog(catalog::Args),
    /// kiểm file cấu hình và kết nối tới model bằng một yêu cầu rẻ nhất; in một dòng JSON {ok, model, latency_s, price_known, error}
    Check(check::Args),
    /// chỉ rút và soát bảng thuật ngữ của một PDF, không dịch
    Glossary(glossary::Args),
    /// OCR một PDF scan thành PDF có lớp chữ nằm trên ảnh
    Ocr(ocr::Args),
    /// dịch PDF sang tiếng Việt, giữ nguyên bố cục
    Translate(Box<translate::Args>),
}

fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()
}

fn with_name(args: &[OsString]) -> impl Iterator<Item = OsString> {
    std::iter::once(OsString::from("twinlex")).chain(args.iter().cloned())
}

/// Whether this engine does the translation these arguments ask for; `all` gives it every document. The help is its own; other arguments it
/// cannot read are for the Python core to judge.
pub fn can_translate(args: &[OsString], all: bool) -> bool {
    match Cli::try_parse_from(with_name(args)) {
        Ok(Cli { command: Command::Translate(args) }) => all || translate::is_ours(&args),
        Ok(_) => false,
        Err(e) => e.kind() == ErrorKind::DisplayHelp,
    }
}

/// The engine for these arguments, or `None` when `cancel` is cancelled first: reading a long document takes seconds. When this engine panics
/// over it, the Python core may still translate it.
pub fn choose(args: &[OsString], variables: Env, cancel: &CancellationToken) -> Option<Engine> {
    let args = args.to_vec();
    chosen(move || engine_for(&args, &variables), cancel)
}

fn chosen(choose: impl FnOnce() -> Engine + Send + 'static, cancel: &CancellationToken) -> Option<Engine> {
    let (done, chosen) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = done.send(choose()); // nobody waits any more after a cancellation
    });
    let chosen = async { chosen.await.unwrap_or(Engine::Python) };
    match runtime() {
        Ok(runtime) => runtime.block_on(cancel.run_until_cancelled(chosen)),
        Err(_) => Some(Engine::Python),
    }
}

/// The assistant writes its lines itself.
fn assistant(args: &assist::Args, variables: Env) -> i32 {
    let run = || {
        let runtime = runtime().map_err(|e| e.to_string())?;
        let ended = runtime.block_on(assist::run(args, variables));
        runtime.shutdown_background(); // reading a large file must not hold up the end
        ended
    };
    match run() {
        Ok(()) => 0,
        Err(message) => {
            log(format!("lỗi: {message}"));
            1
        }
    }
}

/// Runs the command and returns the exit code. Wrong arguments, `--help` and `--version` end the process here (2, 0 and 0).
pub fn run(args: &[OsString], cancel: &CancellationToken) -> i32 {
    let cli = Cli::parse_from(with_name(args));
    log(format!("lõi Rust chạy lệnh {}", args[0].to_string_lossy()));
    let variables = Env::of_this_process();
    let (answer, ok) = match &cli.command {
        Command::Annotate(args) => (annotate::run(args).map_err(|e| e.to_string()), true),
        Command::Assist(args) => return assistant(args, variables),
        Command::Catalog(args) => match runtime() {
            Ok(runtime) => (runtime.block_on(catalog::run(args, variables)), true),
            Err(e) => (Err(e.to_string()), false),
        },
        Command::Glossary(args) => return glossary::run(args, variables, cancel),
        Command::Ocr(args) => return ocr::run(args, cancel),
        Command::Translate(args) => return translate::run(args, variables, cancel),
        Command::Check(args) => match runtime() {
            Ok(runtime) => {
                let report = runtime.block_on(check::run(args, variables));
                (Ok(line(&report)), report["ok"] == true)
            }
            Err(e) => (Err(e.to_string()), false),
        },
    };
    match answer.and_then(|text| writeln!(io::stdout(), "{text}").map_err(|e| e.to_string())) {
        Ok(()) if ok => 0,
        Ok(()) => 1,
        Err(message) => {
            log(format!("lỗi: {message}"));
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app asked the run to stop, and must not read about a broken file instead.
    #[test]
    fn a_stop_counts_more_than_an_error_that_comes_with_it() {
        let folder = tempfile::tempdir().unwrap();
        let pdf = folder.path().join("broken.pdf");
        std::fs::write(&pdf, "no PDF").unwrap();
        let args = ["translate".into(), pdf.into_os_string(), "--env-file".into(), folder.path().join("none").into_os_string()];
        let cancel = CancellationToken::new();
        assert_eq!(run(&args, &cancel), 1);
        cancel.cancel();
        assert_eq!(run(&args, &cancel), 130);
    }

    #[test]
    fn a_document_that_brings_the_choice_down_goes_to_the_python_core() {
        let endless = || loop {
            std::thread::park();
        };
        let cancel = CancellationToken::new();
        assert_eq!(chosen(|| panic!("một PDF lạ"), &cancel), Some(Engine::Python));
        assert_eq!(chosen(|| Engine::Rust, &cancel), Some(Engine::Rust));
        cancel.cancel();
        assert_eq!(chosen(endless, &cancel), None);
    }
}
