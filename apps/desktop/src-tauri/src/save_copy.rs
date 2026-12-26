//! Saves a copy of the translation, or the glossary as CSV, where the user picked in the system's save dialog. The webview has no permission
//! to write files, so the copy is made here, with the same protections as exporting highlights: never over the original or a translation.

use crate::export_notes::{clobbers_protected, original_of};
use crate::sidecar_files::{self, KnownDirs};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State};

const MAX_CSV_BYTES: usize = 4 * 1024 * 1024;

/// The translated PDF of `dir`: the `*.vi.mono.pdf` directly inside it.
fn mono_of(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".vi.mono.pdf")) && p.symlink_metadata().is_ok_and(|m| m.is_file())
    })
}

/// Checks a destination coming from the webview. Returns it with its parent directory canonicalized.
fn check_dest(dir: &Path, source: &Path, dest: &str, extension: &str) -> Result<PathBuf, String> {
    let out = Path::new(dest);
    let name = out.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let right = Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(extension));
    if !out.is_absolute() || !right || name.starts_with('.') {
        return Err(format!("Nơi lưu \"{dest}\" không hợp lệ: cần một file .{extension}."));
    }
    let parent = out.parent().and_then(|p| dunce::canonicalize(p).ok()).ok_or_else(|| format!("Thư mục của {dest} không tồn tại."))?;
    let out = parent.join(name);
    if out.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err(format!("{dest} không phải file thường."));
    }
    if clobbers_protected(&out, dir, source, original_of(dir).as_deref()) {
        return Err("Nơi lưu trùng với bản gốc hoặc bản dịch đang dùng. Chọn tên khác.".into());
    }
    Ok(out)
}

/// Writes through a temporary file next to the destination, so a failure leaves the old file as it was.
fn write_replacing(out: &Path, fill: impl FnOnce(&Path) -> std::io::Result<()>) -> Result<(), String> {
    let name = out.file_name().and_then(|n| n.to_str()).unwrap_or("out");
    let tmp = out.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    fill(&tmp).and_then(|()| fs::rename(&tmp, out)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        // Windows refuses to replace a file another program holds open
        if cfg!(windows) && e.kind() == std::io::ErrorKind::PermissionDenied {
            format!("Không ghi được {}. File đang mở ở ứng dụng khác thì hãy đóng lại rồi lưu.", out.display())
        } else {
            format!("Không ghi được {}: {e}", out.display())
        }
    })
}

pub fn copy_translation(dir: &Path, dest: &str) -> Result<PathBuf, String> {
    let mono = mono_of(dir).ok_or("Không tìm thấy file bản dịch của bài này.")?;
    let out = check_dest(dir, &mono, dest, "pdf")?;
    write_replacing(&out, |tmp| fs::copy(&mono, tmp).map(drop))?;
    Ok(out)
}

pub fn write_csv(dir: &Path, dest: &str, csv: &str) -> Result<PathBuf, String> {
    if csv.len() > MAX_CSV_BYTES {
        return Err("Bảng thuật ngữ quá lớn.".into());
    }
    let source = mono_of(dir).unwrap_or_else(|| dir.join(sidecar_files::RESULT_FILE));
    let out = check_dest(dir, &source, dest, "csv")?;
    write_replacing(&out, |tmp| fs::write(tmp, csv))?;
    Ok(out)
}

#[tauri::command]
pub async fn save_translation_copy(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String, dest: String) -> Result<String, String> {
    let dir = sidecar_files::known_out_dir(&app, &known, &out_dir)?;
    tauri::async_runtime::spawn_blocking(move || copy_translation(&dir, &dest).map(|p| p.to_string_lossy().into_owned()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn save_glossary_csv(app: AppHandle, known: State<'_, KnownDirs>, out_dir: String, dest: String, csv: String) -> Result<String, String> {
    let dir = sidecar_files::known_out_dir(&app, &known, &out_dir)?;
    tauri::async_runtime::spawn_blocking(move || write_csv(&dir, &dest, &csv).map(|p| p.to_string_lossy().into_owned()))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_the_translation_and_refuses_to_overwrite_the_sources() {
        let root = std::env::temp_dir().join(format!("twinlex-save-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let root = dunce::canonicalize(&root).unwrap();
        let pdf = root.join("paper.pdf");
        fs::write(&pdf, b"original").unwrap();
        let dir = root.join("paper-vi");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("result.json"), serde_json::json!({"status": "ok", "input": pdf}).to_string()).unwrap();
        let mono = dir.join("paper.vi.mono.pdf");
        fs::write(&mono, b"translated").unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();

        let out = root.join("copy.pdf");
        assert_eq!(copy_translation(&dir, &s(&out)).unwrap(), out);
        assert_eq!(fs::read(&out).unwrap(), b"translated");
        for bad in [s(&pdf), s(&root.join("PAPER.pdf")), s(&mono), s(&root.join("copy.txt")), "copy.pdf".into(), s(&root.join("none/copy.pdf"))] {
            assert!(copy_translation(&dir, &bad).is_err(), "{bad}");
        }
        assert_eq!(fs::read(&pdf).unwrap(), b"original");

        let csv = root.join("terms.csv");
        write_csv(&dir, &s(&csv), "source,target\n").unwrap();
        assert_eq!(fs::read_to_string(&csv).unwrap(), "source,target\n");
        assert!(write_csv(&dir, &s(&root.join("terms.pdf")), "x").is_err());
        assert!(!root.read_dir().unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".tmp")));
        fs::remove_dir_all(&root).unwrap();
    }
}
