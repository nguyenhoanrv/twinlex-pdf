//! The files ONNX Runtime forgets.
//!
//! With CoreML it leaves about 13 MB per run in the system's temporary folder and never deletes them. macOS does not let a running process
//! choose another folder, so they cannot be collected; but their names carry the id of the process that made them.

#[cfg(target_os = "macos")]
pub fn sweep() {
    sweep_in(&std::env::temp_dir(), std::process::id());
}

#[cfg(not(target_os = "macos"))]
pub fn sweep() {}

/// Deletes the files of `own` and of processes that ended, and leaves those of other living processes. How many it deleted.
#[cfg(target_os = "macos")]
fn sweep_in(folder: &std::path::Path, own: u32) -> usize {
    use std::sync::LazyLock;

    use regex::Regex;

    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^onnxruntime-[0-9A-Fa-f-]{36}-(\d+)-").expect("a valid pattern"));

    let has_ended = |process: i32| {
        // SAFETY: signal 0 only asks whether the process exists.
        let found = unsafe { libc::kill(process, 0) } == 0;
        !found && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
    };
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let process = NAME.captures(&name.to_string_lossy()).and_then(|found| found[1].parse::<i32>().ok()).filter(|id| *id > 0);
            process.is_some_and(|process| u32::try_from(process) == Ok(own) || has_ended(process))
        })
        .filter(|entry| {
            let path = entry.path();
            if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) }.is_ok()
        })
        .count()
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_ended_processes_and_its_own_are_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let mut alive = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let id = "01234567-89ab-cdef-0123-456789abcdef";
        let entry = |process: u32| folder.path().join(format!("onnxruntime-{id}-{process}-0001-model"));
        std::fs::create_dir(entry(ended.id())).unwrap();
        std::fs::write(entry(ended.id()).join("weights"), "x").unwrap();
        for file in [entry(std::process::id()), entry(alive.id()), folder.path().join("onnxruntime-other"), folder.path().join("note.txt")] {
            std::fs::write(file, "x").unwrap();
        }
        let deleted = sweep_in(folder.path(), std::process::id());
        let living = alive.id();
        alive.kill().unwrap();
        alive.wait().unwrap();
        assert_eq!(deleted, 2);
        assert!(!entry(ended.id()).exists() && !entry(std::process::id()).exists() && entry(living).exists());
        assert!(folder.path().join("onnxruntime-other").exists() && folder.path().join("note.txt").exists());
    }
}
