//! Writes a copy of a scan whose pages have text over their pictures, so that it can be searched and copied from.

use std::path::{Path, PathBuf};

use super::plain::{self, get, say};
use crate::blocking::Blocking;
use crate::cancel::CancellationToken;
use crate::downloads::{self, JAPANESE_FONTS, OCR_MODELS};
use crate::file_errors::check_input;
use crate::ocr::Reading;
use crate::redact::log;
use crate::scan::ToRead;
use crate::{page_text, scan};

const ENGLISH: &str = "eng";
const JAPANESE: &str = "jpn";

#[derive(Clone, clap::Args)]
pub struct Args {
    /// PDF scan
    pdf: PathBuf,
    /// PDF kết quả, trang đã có chữ giữ nguyên
    out: PathBuf,
    /// eng (tiếng Anh) hoặc jpn (tiếng Nhật)
    #[arg(long, default_value = ENGLISH, value_parser = [ENGLISH, JAPANESE])]
    lang: String,
}

/// Runs the command and returns the exit code.
pub fn run(args: &Args, cancel: &CancellationToken) -> i32 {
    let args = args.clone();
    plain::run(cancel, |blocking| async { tokio::task::spawn_blocking(move || add_text(&args, &downloads::home()?, &blocking)).await? })
}

fn add_text(args: &Args, home: &Path, blocking: &Blocking) -> anyhow::Result<()> {
    check_input(&args.pdf)?;
    let text = page_text::read(&args.pdf)?;
    let without_text = (0..text.len()).filter(|page| text[*page].trim().is_empty());
    let pages: Vec<ToRead> = without_text.map(|index| ToRead { index, is_scan: true }).collect();
    get(&OCR_MODELS, home, blocking)?;
    let reading = if args.lang == JAPANESE {
        get(&JAPANESE_FONTS, home, blocking)?;
        Reading::Japanese
    } else {
        Reading::English
    };
    let progress = |done, total| log(format!("đã đọc {done}/{total} trang"));
    let readers = scan::Readers::for_pages(home, pages.len());
    let read = scan::add_text(&args.pdf, &args.out, &pages, reading, &readers, blocking, progress)?;
    say(format!("ghi {}; lớp chữ đã đưa lên trên ảnh ở {} trang", args.out.display(), read.len()));
    Ok(())
}
