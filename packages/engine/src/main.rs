//! The command `twinlex`, which the desktop app runs. Its arguments, exit codes, output and files are described in docs/cli.md.

use std::ffi::OsString;
use std::process::exit;

use twinlex_engine::cancel::{CancellationToken, listen_in_background};
use twinlex_engine::env::Env;
use twinlex_engine::redact::log;
use twinlex_engine::{Engine, commands, python_core};

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let cancel = CancellationToken::new();
    if args.first().is_some_and(|first| first == "translate")
        && let Err(e) = listen_in_background(&cancel)
    {
        log(format!("cảnh báo: không theo dõi được lệnh dừng: {e}"));
    }
    exit(match commands::choose(&args, Env::of_this_process(), &cancel) {
        None => commands::translate::cancelled(args.iter().any(|arg| arg == "--progress-json")),
        Some(Engine::Rust) => commands::run(&args, &cancel),
        Some(Engine::Python) => {
            if let Some(command) = args.first().filter(|first| !first.to_string_lossy().starts_with('-')) {
                log(format!("lõi Python chạy lệnh {}", command.to_string_lossy()));
            }
            python_core::run(&args).unwrap_or_else(|e| {
                log(format!("lỗi: không chạy được lõi Python: {e}"));
                1
            })
        }
    })
}
