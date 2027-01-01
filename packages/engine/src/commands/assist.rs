//! Runs the reading assistant on stdin and stdout until the app closes either of them, or asks this process to end.

use std::io::{self, Read, Write};
use std::path::PathBuf;

use serde_json::Value;
use tokio::sync::mpsc;

use crate::assist::{Assistant, events};
use crate::book::cache::BookIndexes;
use crate::cancel::{CancellationToken, take_stdin};
use crate::downloads;
use crate::env::Env;
use crate::gateway::Gateways;
use crate::json::line;
use crate::redact::redact_secrets;
use crate::text::strip;

pub const MAX_LINE: usize = 4 * 1024 * 1024;

#[derive(clap::Args)]
pub struct Args {
    /// giao tiếp qua stdin/stdout (cách duy nhất hiện có)
    #[arg(long, required = true)]
    stdio: bool,
    /// file biến môi trường chứa key (mặc định .env trong thư mục hiện tại)
    #[arg(long, default_value = ".env")]
    env_file: PathBuf,
    /// base URL máy chủ OpenAI-compatible tự chọn
    #[arg(long)]
    api_base: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Input {
    Line(Vec<u8>),
    /// Longer than [`MAX_LINE`]; it is thrown away up to its end.
    TooLong,
}

/// Hands on every line of `input` until it ends. An input that cannot be read counts as ended, so that the process does not stay behind.
pub fn read_lines(mut input: impl Read, mut hand_on: impl FnMut(Input)) {
    let (mut buffer, mut skipping) = (Vec::new(), false);
    let mut chunk = vec![0; 1 << 16];
    loop {
        let read = match input.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        let mut rest = &chunk[..read];
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            buffer.extend_from_slice(&rest[..end]);
            rest = &rest[end + 1..];
            let line = std::mem::take(&mut buffer);
            if !std::mem::take(&mut skipping) {
                hand_on(Input::Line(line));
            }
        }
        buffer.extend_from_slice(rest);
        if buffer.len() > MAX_LINE {
            if !std::mem::replace(&mut skipping, true) {
                hand_on(Input::TooLong);
            }
            buffer.clear();
        }
    }
    if !buffer.is_empty() && !skipping {
        hand_on(Input::Line(buffer));
    }
}

/// Ends the process on the signals of the app and of a terminal. Windows has none: there the app closes stdin, or ends the process.
#[cfg(unix)]
fn listen(stop: &CancellationToken) -> io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    for kind in [SignalKind::terminate(), SignalKind::interrupt()] {
        let (mut asked, stop) = (signal(kind)?, stop.clone());
        tokio::spawn(async move {
            asked.recv().await;
            stop.cancel();
        });
    }
    Ok(())
}

#[cfg(windows)]
fn listen(_stop: &CancellationToken) -> io::Result<()> {
    Ok(())
}

pub async fn run(args: &Args, mut variables: Env) -> Result<(), String> {
    if args.env_file.is_file() {
        variables.load_file(&args.env_file).map_err(|e| format!("không đọc được file cấu hình {}: {e}", args.env_file.display()))?;
    }
    let chosen = |base: &String| !base.is_empty();
    let api_base = args.api_base.clone().filter(chosen).or_else(|| variables.get("TWINLEX_API_BASE").map(str::to_owned).filter(chosen));
    if api_base.is_none() {
        variables.adopt_legacy_openrouter_key();
    }
    let home = downloads::home().map_err(|e| e.to_string())?;

    let stop = CancellationToken::new();
    listen(&stop).map_err(|e| e.to_string())?;
    let closed = stop.clone();
    let emit = move |event: &Value| {
        // Errors were redacted when they were made; an answer that explains `sk-...` must stay as it is.
        let text = redact_secrets(&line(event)) + "\n";
        let mut out = io::stdout().lock();
        if out.write_all(text.as_bytes()).and_then(|()| out.flush()).is_err() {
            closed.cancel(); // the app is gone
        }
    };
    let (sender, mut lines) = mpsc::unbounded_channel();
    let stdin = take_stdin().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        read_lines(stdin, |input| {
            let _ = sender.send(input); // nobody listens any more when the process is about to end
        });
    });

    emit(&events::ready());
    let too_long = events::session_error("Request quá lớn");
    let gateways = Gateways::new(variables);
    let assistant = Assistant::new(Box::new(emit.clone()), gateways.clone(), api_base, BookIndexes::new(home));
    loop {
        let input = tokio::select! {
            biased;
            () = stop.cancelled() => break,
            input = lines.recv() => input,
        };
        match input {
            None => break, // the app closed stdin
            Some(Input::TooLong) => emit(&too_long),
            Some(Input::Line(line)) => {
                let text = String::from_utf8_lossy(&line);
                if !strip(&text).is_empty() {
                    assistant.handle(strip(&text));
                }
            }
        }
    }
    assistant.stop().await;
    gateways.close().await;
    Ok(())
}
