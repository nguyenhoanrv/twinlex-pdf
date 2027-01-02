//! Gets what a translation needs and the app does not carry, before anything is paid for: the layout model, and the Japanese fonts. Says
//! nothing when the files are there already.

use std::path::Path;
use std::time::{Duration, Instant};

use super::OCR;
use crate::blocking::Blocking;
use crate::downloads::{EnsureError, Package, ensure, megabytes_missing};
use crate::events::Progress;

const STAGE: &str = "prepare";

/// Returns how long the download took, for the run to leave out: the app learns from a run how long the next one will take.
pub fn get(package: &Package, home: &Path, progress: &Progress, blocking: &Blocking) -> Result<Duration, (EnsureError, Duration)> {
    let started = Instant::now();
    let Some(megabytes) = blocking.finish(megabytes_missing(package, home)).map_err(|e| (e.into(), Duration::ZERO))? else {
        return Ok(Duration::ZERO);
    };
    let message = format!("Đang tải {} ({megabytes} MB, chỉ một lần)", package.what);
    progress.stage(STAGE, &message);
    progress.log(format!("== {message} vào {}", home.join(package.folder).display()));
    let mut last = None;
    let mut report = |done: u64, total: u64| {
        let percent = 100 * done / total;
        if last.is_none_or(|last| percent > last) {
            last = Some(percent);
            progress.progress(STAGE, percent as f64, None, &message);
        }
    };
    match blocking.finish(ensure(package, home, &mut report, &blocking.cancel)) {
        Ok(_) => Ok(started.elapsed()),
        Err(e) => Err((e, started.elapsed())),
    }
}

/// Gets the models that read the language of a scan, before there is a run.
pub fn get_for_language(package: &Package, home: &Path, progress: &Progress, blocking: &Blocking) -> Result<(), EnsureError> {
    if !get(package, home, progress, blocking).map_err(|(e, _)| e)?.is_zero() {
        progress.stage(OCR, "Nhận ngôn ngữ của bản scan"); // or the app would go on showing a finished download
    }
    Ok(())
}
