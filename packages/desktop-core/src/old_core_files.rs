//! Removes what the Python core of older versions of the app kept on this computer and nothing reads any more, about 300 MB on a Mac.
//!
//! Only files that core alone can have made go. The downloaded models stay, and so does everything in the caches of BabelDOC and pdf2zh_next:
//! other programs use those folders too, and the translations kept there may have cost money.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Length of the name of a build in `core-<id>`.
const BUILD_ID: usize = 12;

/// The link through which the Python core of an AppImage was started, `core-<id>`, or `core-<id>.<process>` when it was killed in between.
fn is_link_to_a_core(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let id = name.strip_prefix("core-").map(|id| id.split_once('.').map_or(id, |(id, _)| id));
    id.is_some_and(|id| id.len() == BUILD_ID && id.bytes().all(|c| c.is_ascii_hexdigit())) && path.is_symlink()
}

/// The layout model that the Python core had compiled for Core ML. The engine's own has another name.
fn is_compiled_model(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("babeldoc-"))
}

fn entries(folder: &Path, is_old: fn(&Path) -> bool) -> Vec<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| is_old(path)).collect()
}

/// A link goes, what it leads to stays.
fn remove(path: &Path) -> io::Result<()> {
    let is_folder = path.symlink_metadata()?.is_dir();
    if is_folder { fs::remove_dir_all(path) } else { fs::remove_file(path) }
}

/// `cache` is the folder the system keeps caches in. Returns what could not be removed; the next start of the app tries again.
fn remove_from(cache: &Path, home: &Path) -> Vec<(PathBuf, io::Error)> {
    let ours = cache.join("twinlex");
    let mut old = vec![ours.join("pycache")];
    old.extend(entries(&ours, is_link_to_a_core));
    old.extend(entries(&home.join(".cache/twinlex/coreml"), is_compiled_model));
    let removed = old.into_iter().map(|path| (remove(&path), path));
    removed.filter_map(|(done, path)| done.err().filter(|e| e.kind() != io::ErrorKind::NotFound).map(|e| (path, e))).collect()
}

/// Takes a moment the first time, so call it from a thread of its own.
pub fn remove_old_core_files() {
    let (Some(cache), Some(home)) = (dirs::cache_dir(), dirs::home_dir()) else { return };
    for (path, error) in remove_from(&cache, &home) {
        eprintln!("cảnh báo: không xóa được {} của bản cũ: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("twinlex-old-core-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: PathBuf) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "x").unwrap();
        path
    }

    #[test]
    fn only_what_the_python_core_made_goes() {
        let home = scratch("home");
        let (cache, models) = (home.join("Library/Caches"), home.join(".cache"));
        let old = [cache.join("twinlex/pycache"), models.join("twinlex/coreml/babeldoc-0.8.2-onnxruntime-1.32.0")];
        old.iter().for_each(|folder| drop(write(folder.join("sub/file"))));
        let kept = [
            cache.join("twinlex/other/file"),
            cache.join("another-app/pycache/file"),
            models.join("twinlex/coreml/engine-doclayout-onnxruntime-1.31/ready"),
            models.join("twinlex/embed/model.onnx"),
            models.join("twinlex/rapidocr/model.onnx"),
            models.join("babeldoc/models/layout.onnx"),
            models.join("babeldoc/fonts/SourceHanSansCN-Bold.ttf"),
            models.join("pdf2zh_next/cache.v1.db"),
        ]
        .map(write);
        for _ in 0..2 {
            assert!(remove_from(&cache, &home).is_empty(), "the second time there is nothing to do");
            assert!(!old.iter().any(|folder| folder.exists()) && kept.iter().all(|file| file.is_file()));
        }
        assert!(remove_from(&home.join("not/there"), &home.join("nor/this")).is_empty());
        fs::remove_dir_all(&home).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_go_and_what_they_lead_to_stays() {
        use std::os::unix::fs::symlink;
        let home = scratch("links");
        let (cache, elsewhere) = (home.join(".cache"), home.join("another disk"));
        let file = write(elsewhere.join("file"));
        let ours = cache.join("twinlex");
        fs::create_dir_all(&ours).unwrap();
        let old = ["core-0123456789ab", "core-0123456789ab.4711", "pycache"].map(|name| ours.join(name));
        symlink("/tmp/.mount_gone", &old[0]).unwrap(); // the AppImage has ended
        old[1..].iter().for_each(|link| symlink(&elsewhere, link).unwrap());
        let of_the_user = ours.join("core-backup");
        symlink(&elsewhere, &of_the_user).unwrap();
        let folder = write(ours.join("core-ba9876543210/file"));
        assert!(remove_from(&cache, &home).is_empty());
        assert!(!old.iter().any(|link| link.is_symlink()));
        assert!(file.is_file() && of_the_user.is_symlink() && folder.is_file());
        fs::remove_dir_all(&home).unwrap();
    }
}
