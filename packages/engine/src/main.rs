//! The command `twinlex`, which the desktop app runs. Its arguments, exit codes, output and files are described in docs/cli.md.

use std::ffi::OsString;
use std::process::exit;

use twinlex_engine::env::Env;
use twinlex_engine::redact::log;
use twinlex_engine::{Engine, commands, engine_for, python_core};

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    exit(match engine_for(&args, &Env::of_this_process()) {
        Engine::Rust => commands::run(&args),
        Engine::Python => {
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
