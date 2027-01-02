//! The command `twinlex`, which the desktop app runs. Its arguments, exit codes, output and files are described in docs/cli.md.

use std::ffi::OsString;
use std::process::exit;

use twinlex_engine::cancel::{CancellationToken, listen_in_background};
use twinlex_engine::commands;
use twinlex_engine::redact::log;

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let cancel = CancellationToken::new();
    if args.first().is_some_and(|first| first == "translate")
        && let Err(e) = listen_in_background(&cancel)
    {
        log(format!("cảnh báo: không theo dõi được lệnh dừng: {e}"));
    }
    exit(commands::run(&args, &cancel))
}
