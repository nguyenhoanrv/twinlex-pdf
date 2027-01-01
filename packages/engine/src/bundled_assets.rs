//! BabelDOC files shipped with the app: the fonts of every translation, the cmap and tiktoken tables (about 40 MB).
//!
//! BabelDOC looks for them in `~/.cache/babeldoc`, which cannot be changed, and downloads them when missing; before every translation it
//! checks the full font set, so a single missing font is enough to make an offline translation fail. The app carries that set
//! (`models/babeldoc` next to `launch.py`) and this module copies it into the cache.
//!
//! Versions up to 0.4.10 linked the folders instead (symlinks, junctions on Windows). Those links must go: the `models` one leads nowhere
//! now that the app does not carry the layout model, and a font downloaded through the `fonts` one would be written into the signed app.

use std::fs;
use std::io;
use std::path::Path;

use crate::cancel::CancellationToken;
use crate::downloads::{EnsureError, FolderLock};

const SUBFOLDERS: [&str; 3] = ["fonts", "cmap", "tiktoken"];
const LINKED_BEFORE: [&str; 4] = ["fonts", "models", "cmap", "tiktoken"];

/// True for the junctions of Windows too.
fn is_link(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|found| found.file_type().is_symlink())
}

/// Removes the link without touching the folder it points to.
fn remove_link(path: &Path) -> io::Result<()> {
    if cfg!(windows) { fs::remove_dir(path).or_else(|_| fs::remove_file(path)) } else { fs::remove_file(path) }
}

/// A link to `<core>/models/babeldoc/<name>`. A user may have moved the cache to another disk with links of their own: those stay.
fn made_by_the_app(link: &Path) -> bool {
    fs::read_link(link).is_ok_and(|target| target.parent().is_some_and(|folder| folder.ends_with("models/babeldoc")))
}

/// Copies the files of `source` that `target` lacks or has with other content (a damaged file, a font of another version of BabelDOC). Each
/// file appears under its name only when complete. Files that only `target` has are left alone.
fn copy_missing(source: &Path, target: &Path) -> io::Result<usize> {
    fs::create_dir_all(target)?;
    let mut copied = 0;
    for entry in fs::read_dir(source)? {
        let file = entry?.path();
        let Some(name) = file.file_name().filter(|_| file.is_file()) else { continue };
        let (there, content) = (target.join(name), fs::read(&file)?);
        if fs::read(&there).is_ok_and(|found| found == content) {
            continue;
        }
        let temp = target.join(format!(".{}.copying", name.to_string_lossy())); // the lock means no other process is writing it
        let done = fs::write(&temp, &content).and_then(|()| fs::rename(&temp, &there));
        if done.is_err() {
            let _ = fs::remove_file(&temp);
        }
        done?;
        copied += 1;
    }
    Ok(copied)
}

/// Removes the links older versions of the app left in BabelDOC's cache, and dead links, then copies the files of `bundled` that are missing.
/// Returns how many were copied. Outside the app there is no `bundled`, and only the links are removed.
pub async fn copy_babeldoc_assets(bundled: Option<&Path>, cache: &Path, cancel: &CancellationToken) -> Result<usize, EnsureError> {
    fs::create_dir_all(cache)?;
    let _lock = FolderLock::acquire(&cache.join(".twinlex.lock"), cancel).await?;
    for name in LINKED_BEFORE {
        let link = cache.join(name);
        if is_link(&link) && (!link.exists() || made_by_the_app(&link)) {
            remove_link(&link)?;
        }
    }
    let mut copied = 0;
    if let Some(bundled) = bundled {
        for name in SUBFOLDERS.iter().filter(|name| bundled.join(name).is_dir()) {
            copied += copy_missing(&bundled.join(name), &cache.join(name))?;
        }
    }
    Ok(copied)
}
