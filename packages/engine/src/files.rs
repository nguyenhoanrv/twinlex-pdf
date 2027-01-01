//! Writing files that others may read at the same time.

use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

use tempfile::TempPath;

use crate::file_errors::is_held;

const TRIES: usize = 10;
const PAUSE: Duration = Duration::from_millis(200);

/// Tries again for about two seconds while another program holds the file: on Windows virus scanners do so for a moment with every new file.
pub fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..TRIES {
        match work() {
            Err(e) if is_held(&e) => std::thread::sleep(PAUSE),
            other => return other,
        }
    }
    work()
}

/// Writes `text` to `path` in one step: a file beside it takes its name once it is complete, so nobody reads half of it.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let folder = path.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a file needs a folder"))?;
    std::fs::create_dir_all(folder)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut file = tempfile::Builder::new().prefix(&format!("{name}.")).suffix(".tmp").tempfile_in(folder)?;
    file.write_all(text.as_bytes())?;
    put_in_place(file.into_temp_path(), path)
}

/// Gives a finished file the name `path`, in place of the file that has it.
pub fn put_in_place(file: TempPath, path: &Path) -> io::Result<()> {
    let mut file = Some(file);
    patiently(|| match file.take().map(|file| file.persist(path)) {
        Some(Err(e)) => {
            file = Some(e.path);
            Err(e.error)
        }
        _ => Ok(()),
    })
}

/// Deletes a file that may not be there.
pub fn remove_if_there(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
