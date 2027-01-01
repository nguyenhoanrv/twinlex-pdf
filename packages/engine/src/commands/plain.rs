//! What the commands share that print lines for a person instead of events for the app.

use std::io::Write;
use std::path::Path;

use crate::blocking::Blocking;
use crate::cancel::{self, CancellationToken};
use crate::downloads::{Package, ensure, megabytes_missing};
use crate::redact::{log, redact};

/// The exit code of a run the user stopped.
const CANCELLED: i32 = 130;

/// What the command did, for whoever runs it.
pub fn say(message: impl AsRef<str>) {
    // Nobody reading it must not stop the work.
    let _ = writeln!(std::io::stdout(), "{}", redact(message.as_ref()));
}

/// Runs `work` until it is done or `cancel` is cancelled, also by the user here, and returns the exit code.
pub fn run<F: Future<Output = anyhow::Result<()>>>(cancel: &CancellationToken, work: impl FnOnce(Blocking) -> F) -> i32 {
    let finished = match super::runtime() {
        Ok(runtime) => runtime.block_on(async {
            cancel::listen(cancel)?;
            work(Blocking::new(cancel.clone())).await
        }),
        Err(e) => Err(e.into()),
    };
    match finished {
        Ok(()) => 0,
        Err(_) if cancel.is_cancelled() => {
            log("đã hủy");
            CANCELLED
        }
        Err(e) => {
            log(format!("lỗi: {e:#}"));
            1
        }
    }
}

/// Downloads what is missing of `package`. Call it from an ordinary thread.
pub fn get(package: &Package, home: &Path, blocking: &Blocking) -> anyhow::Result<()> {
    if let Some(megabytes) = blocking.finish(megabytes_missing(package, home))? {
        log(format!("Đang tải {} ({megabytes} MB, chỉ một lần)", package.what));
        blocking.finish(ensure(package, home, &mut |_, _| {}, &blocking.cancel))?;
    }
    Ok(())
}
