//! `run.log` in the output folder: what the run said, each line with its time. The app offers it to the user when a run failed.
//!
//! The libraries' own messages go there too, through the `log` crate.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::{Mutex, Once, PoisonError};

use chrono::Local;
use log::{Level, LevelFilter, Log, Metadata, Record};

use crate::redact::{log, redact};

static FILE: Mutex<Option<File>> = Mutex::new(None);

/// Adds `message` to the log that is open.
fn write(message: &str) {
    if let Some(file) = FILE.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        let _ = writeln!(file, "{} {}", Local::now().format("%Y-%m-%d %H:%M:%S,%3f"), redact(message)); // the log must not stop the run
    }
}

struct Messages;

impl Log for Messages {
    /// BabelDOC's own messages, and the warnings of the other libraries.
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= if metadata.target().starts_with("babeldoc") { Level::Info } else { Level::Warn }
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            write(&format!("{}:{}: {}", record.level(), record.target(), record.args()));
            if record.target().starts_with("babeldoc") && record.level() <= Level::Warn {
                log(format!("   {}", record.args()));
            }
        }
    }

    fn flush(&self) {}
}

/// The log of the run in progress; closed when this is dropped. A process has one run at a time.
pub struct RunLog(());

impl RunLog {
    /// Goes on at the end of the file.
    pub fn open(path: &Path) -> io::Result<Self> {
        static REGISTERED: Once = Once::new();
        REGISTERED.call_once(|| {
            if log::set_logger(&Messages).is_ok() {
                log::set_max_level(LevelFilter::Info);
            }
        });
        *FILE.lock().unwrap_or_else(PoisonError::into_inner) = Some(OpenOptions::new().append(true).create(true).open(path)?);
        Ok(Self(()))
    }

    pub fn add(&self, message: &str) {
        message.lines().for_each(write);
    }
}

impl Drop for RunLog {
    fn drop(&mut self) {
        *FILE.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}
