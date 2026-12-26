//! Exports highlights and notes to a PDF with annotations: runs the core's `twinlex annotate`, and the core writes the file itself.
//!
//! The webview has no permission to write files and may not choose arbitrary paths for the core to read. Every argument is checked here:
//!   - `out_dir` is a known translation directory (`sidecar_files::check_out_dir`) with a readable `notes.json`;
//!   - `pdf` is exactly the original of that translation (`input` in `result.json`) when `side = src`, or a mono copy
//!     (`*.vi.mono.pdf`) directly inside `out_dir` when `side = dst`;
//!   - `out_path` is an absolute path ending in `.pdf` (as returned by the macOS save dialog), its parent directory exists, it is not
//!     a symlink or a directory, and it does not overwrite the original or a translation. APFS by default ignores case and Unicode
//!     form (NFC/NFD), so `Paper.pdf` and `paper.pdf` can be the same file: names are compared case-insensitively, and if
//!     the target file already exists its `(dev, ino)` is compared with the original and every mono/dual copy (catching other Unicode forms and hard links too).
//!
//! The core prints one JSON line `{annotations, skipped: [{id, reason}]}` to stdout; on error it exits non-zero with `lỗi: …` on stderr.
//! Files exported during the session are remembered (`ExportedFiles`); `open_exported` only opens (macOS: with Preview) exactly those files, so
//! the webview needs no permission to open arbitrary paths.

use crate::contracts::notes::{NotesFile, Side};
use crate::core_locator::{self, CoreInfo};
use crate::sidecar_files::{self, KnownDirs};
use crate::translate::prepare_core_child;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, State};
use tokio::process::Command;

const ANNOTATE_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skipped {
    pub id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportReport {
    pub annotations: u64,
    pub skipped: Vec<Skipped>,
    /// The file written (normalized path), so the UI can open it.
    #[serde(default)]
    pub out_path: String,
}

/// Checked arguments, ready to pass to the core.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckedExport {
    pub dir: PathBuf,
    pub pdf: PathBuf,
    pub notes: PathBuf,
    pub side: Side,
    pub out: PathBuf,
}

fn side_arg(side: Side) -> &'static str {
    match side {
        Side::Src => "src",
        Side::Dst => "dst",
    }
}

/// The original recorded in the translation directory's `result.json` (canonicalized); None if it cannot be read.
pub(crate) fn original_of(dir: &Path) -> Option<PathBuf> {
    let bytes = sidecar_files::read_limited(&dir.join(sidecar_files::RESULT_FILE), sidecar_files::MAX_RESULT_BYTES).ok()??;
    let value: serde_json::Value = serde_json::from_slice(sidecar_files::strip_bom(&bytes)).ok()?;
    dunce::canonicalize(value.get("input")?.as_str()?).ok()
}

/// Name of a mono/dual translation, case-insensitive.
fn is_output_name(name: &str) -> bool {
    let name = name.to_lowercase();
    name.ends_with(".vi.mono.pdf") || name.ends_with(".vi.dual.pdf")
}

/// File identity on disk (macOS `(dev, ino)`, Windows volume serial and file index): two paths with the same identity are the same file.
fn file_id(path: &Path) -> Option<same_file::Handle> {
    same_file::Handle::from_path(path).ok()
}

/// Whether `out` (parent directory canonicalized, name not) is the original, the file being exported, or a translation of `dir` under another
/// name: same directory and same name ignoring case, or (when the target file already exists) the same file identity (`file_id`).
pub(crate) fn clobbers_protected(out: &Path, dir: &Path, pdf_real: &Path, original: Option<&Path>) -> bool {
    let (Some(parent), Some(name)) = (out.parent(), out.file_name().and_then(|n| n.to_str())) else {
        return true;
    };
    if parent == dir && is_output_name(name) {
        return true;
    }
    let mut protected: Vec<PathBuf> = [Some(pdf_real), original].into_iter().flatten().map(Path::to_path_buf).collect();
    if let Ok(entries) = fs::read_dir(dir) {
        protected.extend(entries.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(is_output_name)));
    }
    let lower = name.to_lowercase();
    let same_name = |p: &PathBuf| p.parent() == Some(parent) && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_lowercase() == lower);
    if protected.iter().any(same_name) {
        return true;
    }
    match file_id(out) {
        Some(id) => protected.iter().any(|p| file_id(p).as_ref() == Some(&id)),
        None => false,
    }
}

/// Checks the arguments coming from the webview (see the top of the file). `dir` is a translation directory already through `check_out_dir`.
pub fn check_export(dir: &Path, pdf: &str, side: Side, out_path: &str) -> Result<CheckedExport, String> {
    let notes = dir.join(sidecar_files::NOTES_FILE);
    let parsed = sidecar_files::load_json::<NotesFile>(dir)?;
    if !notes.is_file() || parsed.highlights.is_empty() {
        return Err("Chưa có highlight nào để xuất.".into());
    }

    if pdf.is_empty() || !Path::new(pdf).is_absolute() {
        return Err(format!("Đường dẫn PDF \"{pdf}\" không hợp lệ."));
    }
    let pdf_real = dunce::canonicalize(pdf).map_err(|_| format!("Không tìm thấy {pdf}."))?;
    if !pdf_real.is_file() {
        return Err(format!("{pdf} không phải file."));
    }
    let original = original_of(dir);
    match side {
        Side::Src => {
            if original.as_deref() != Some(pdf_real.as_path()) {
                return Err(format!("{pdf} không phải bản gốc của bản dịch này."));
            }
        }
        Side::Dst => {
            let inside = pdf_real.parent() == Some(dir);
            let mono = pdf_real.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".vi.mono.pdf"));
            if !inside || !mono {
                return Err(format!("{pdf} không phải bản dịch (mono) trong {}.", dir.display()));
            }
        }
    }

    let out = Path::new(out_path);
    let name = out.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let is_pdf = Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if out_path.is_empty() || !out.is_absolute() || !is_pdf || name.starts_with('.') {
        return Err(format!("Nơi lưu \"{out_path}\" không hợp lệ: cần một file .pdf."));
    }
    let parent = out.parent().and_then(|p| dunce::canonicalize(p).ok()).filter(|p| p.is_dir()).ok_or_else(|| format!("Thư mục để lưu {out_path} không tồn tại."))?;
    let out_real = parent.join(name);
    if let Ok(meta) = fs::symlink_metadata(&out_real)
        && !meta.file_type().is_file() {
            return Err(format!("{} đã có và không phải file thường.", out_real.display()));
        }
    if clobbers_protected(&out_real, dir, &pdf_real, original.as_deref()) {
        return Err("Không ghi đè lên bản gốc hay bản dịch. Hãy chọn tên file khác.".into());
    }
    Ok(CheckedExport { dir: dir.to_path_buf(), pdf: pdf_real, notes, side, out: out_real })
}

/// The `annotate` command as an argument array (no shell joining). The environment is cleaned as for every core spawn.
pub fn build_annotate_command(core: &CoreInfo, c: &CheckedExport) -> Command {
    let cc = &core.command;
    let mut cmd = Command::new(&cc.program);
    cmd.args(&cc.prefix).arg("annotate").arg(&c.pdf).arg("--notes").arg(&c.notes).arg("--side").arg(side_arg(c.side)).arg("--out").arg(&c.out);
    cmd.current_dir(cc.cwd.as_deref().unwrap_or(&c.dir));
    prepare_core_child(&mut cmd);
    cmd.stdin(Stdio::null());
    cmd
}

/// The last JSON line of stdout is the core's report.
pub fn parse_report(stdout: &str) -> Result<ExportReport, String> {
    let line = stdout.lines().rev().find(|l| !l.trim().is_empty()).ok_or("Lõi không trả kết quả xuất.")?;
    serde_json::from_str::<ExportReport>(line).map_err(|e| format!("Kết quả xuất của lõi sai dạng ({e}): {line}"))
}

/// Human-readable error from the core's stderr: the last `lỗi: …` line, or the last line.
fn error_of(stderr: &str, code: Option<i32>) -> String {
    let lines: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let picked = lines.iter().rev().find(|l| l.starts_with("lỗi:")).or(lines.last());
    match picked {
        Some(l) => format!("Không xuất được ghi chú: {}", l.trim_start_matches("lỗi:").trim()),
        None => format!("Không xuất được ghi chú (lõi thoát {}).", code.map(|c| format!("mã {c}")).unwrap_or_else(|| "vì tín hiệu".into())),
    }
}

pub async fn run_export(core: &CoreInfo, c: &CheckedExport) -> Result<ExportReport, String> {
    let child = build_annotate_command(core, c).spawn().map_err(|e| format!("Không chạy được lõi ({}): {e}", core.command.display))?;
    let output = match tokio::time::timeout(ANNOTATE_TIMEOUT, child.wait_with_output()).await {
        Ok(out) => out.map_err(|e| e.to_string())?,
        // `kill_on_drop`: the process is killed when the future is dropped.
        Err(_) => return Err("Xuất ghi chú quá lâu, đã dừng.".into()),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(error_of(&stderr, output.status.code()));
    }
    let mut report = parse_report(&stdout)?;
    if !c.out.is_file() {
        return Err("Lõi báo xong nhưng không thấy file đã xuất.".into());
    }
    report.out_path = c.out.to_string_lossy().into_owned();
    Ok(report)
}

/// PDF files the app exported in this session (at most 100, forgetting the oldest).
#[derive(Default)]
pub struct ExportedFiles(Mutex<Vec<PathBuf>>);

const MAX_EXPORTED: usize = 100;

impl ExportedFiles {
    pub fn remember(&self, path: &Path) {
        let mut list = self.0.lock().unwrap();
        list.retain(|p| p != path);
        list.push(path.to_path_buf());
        if list.len() > MAX_EXPORTED {
            list.remove(0);
        }
    }

    /// The normalized path if it is a file the app exported and it is still on disk.
    pub fn check(&self, raw: &str) -> Result<PathBuf, String> {
        let real = dunce::canonicalize(raw).map_err(|_| format!("Không tìm thấy {raw}."))?;
        let known = self.0.lock().unwrap().iter().any(|p| dunce::canonicalize(p).is_ok_and(|k| k == real));
        if !known || !real.is_file() {
            return Err(format!("{raw} không phải file vừa xuất trong app."));
        }
        Ok(real)
    }
}

/// Opens the file just exported: on macOS with Preview, on Windows with the default PDF viewer.
#[tauri::command]
pub fn open_exported(exported: State<'_, ExportedFiles>, path: String) -> Result<(), String> {
    let real = exported.check(&path)?;
    let viewer = cfg!(target_os = "macos").then_some("Preview");
    tauri_plugin_opener::open_path(&real, viewer).map_err(|e| format!("Không mở được file PDF đã xuất: {e}"))?;
    Ok(())
}

// Arguments injected by Tauri per command; they cannot be folded into a struct without changing the contract with the UI.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn export_notes(app: AppHandle, known: State<'_, KnownDirs>, exported: State<'_, ExportedFiles>, pdf: String, out_dir: String, side: Side, out_path: String, core_path: Option<String>) -> Result<ExportReport, String> {
    let snapshot = known.snapshot();
    let (checked, core) = tauri::async_runtime::spawn_blocking(move || -> Result<(CheckedExport, CoreInfo), String> {
        let dir = sidecar_files::check_out_dir(&out_dir, snapshot.into_iter().chain(sidecar_files::recent_dirs(&app)))?;
        let checked = check_export(&dir, &pdf, side, &out_path)?;
        let core = core_locator::locate(core_path.as_deref().map(Path::new))?;
        Ok((checked, core))
    })
    .await
    .map_err(|e| e.to_string())??;
    let report = run_export(&core, &checked).await?;
    exported.remember(&checked.out);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("twinlex-export-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dunce::canonicalize(dir).unwrap()
    }

    /// Original `bài báo.pdf`, directory `bài báo-vi/` with result.json, a mono copy, a dual copy and a notes.json with one highlight.
    pub(crate) fn translation(root: &Path) -> (PathBuf, PathBuf) {
        let pdf = root.join("bài báo.pdf");
        fs::write(&pdf, b"%PDF-1.4").unwrap();
        let dir = root.join("bài báo-vi");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("result.json"), serde_json::json!({"status": "ok", "input": pdf, "outputs": []}).to_string()).unwrap();
        fs::write(dir.join("bài báo.vi.mono.pdf"), b"%PDF-1.4").unwrap();
        fs::write(dir.join("bài báo.vi.dual.pdf"), b"%PDF-1.4").unwrap();
        let notes = r#"{"version":2,"highlights":[{"id":"h1","paragraph_id":"p1-01-aaaaaa","side":"src","page":1,"color":"yellow","rects":[[0.1,0.1,0.5,0.2]],"text":"x","offset":0,"created_at":"t"}]}"#;
        fs::write(dir.join("notes.json"), notes).unwrap();
        (pdf, dir)
    }

    fn s(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn accepts_the_original_or_the_mono_and_a_new_pdf_path() {
        let root = scratch("ok");
        let (pdf, dir) = translation(&root);
        let out = root.join("Ghi chú.PDF");
        let c = check_export(&dir, &s(&pdf), Side::Src, &s(&out)).unwrap();
        assert_eq!((c.pdf.clone(), c.out.clone(), c.side), (pdf.clone(), out.clone(), Side::Src));
        assert_eq!(c.notes, dir.join("notes.json"));
        let mono = dir.join("bài báo.vi.mono.pdf");
        assert_eq!(check_export(&dir, &s(&mono), Side::Dst, &s(&root.join("dịch.pdf"))).unwrap().pdf, mono);
        // Writing into the translation directory itself under another name is allowed; overwriting the user's old .pdf file is too (the dialog already asked).
        assert!(check_export(&dir, &s(&pdf), Side::Src, &s(&dir.join("xuat.pdf"))).is_ok());
        fs::write(root.join("cu.pdf"), b"x").unwrap();
        assert!(check_export(&dir, &s(&pdf), Side::Src, &s(&root.join("cu.pdf"))).is_ok());
    }

    #[test]
    #[cfg(unix)]
    fn rejects_paths_that_do_not_belong_to_the_translation() {
        let root = scratch("strange");
        let (pdf, dir) = translation(&root);
        let out = s(&root.join("out.pdf"));
        let mono = s(&dir.join("bài báo.vi.mono.pdf"));
        // Foreign PDF, system file, relative path, nonexistent.
        let other = root.join("khac.pdf");
        fs::write(&other, b"%PDF").unwrap();
        for bad in [s(&other), "/etc/passwd".into(), "bài báo.pdf".into(), String::new(), s(&root.join("khong-co.pdf"))] {
            assert!(check_export(&dir, &bad, Side::Src, &out).is_err(), "{bad}");
        }
        // Wrong side: the original with dst, the mono copy with src, the dual copy with dst.
        assert!(check_export(&dir, &s(&pdf), Side::Dst, &out).is_err());
        assert!(check_export(&dir, &mono, Side::Src, &out).is_err());
        assert!(check_export(&dir, &s(&dir.join("bài báo.vi.dual.pdf")), Side::Dst, &out).is_err());
        // Mono copy of another directory, or a symlink from outside pointing at the mono copy.
        let elsewhere = root.join("x.vi.mono.pdf");
        fs::write(&elsewhere, b"%PDF").unwrap();
        assert!(check_export(&dir, &s(&elsewhere), Side::Dst, &out).is_err());
        std::os::unix::fs::symlink(&other, dir.join("gia.vi.mono.pdf")).unwrap();
        assert!(check_export(&dir, &s(&dir.join("gia.vi.mono.pdf")), Side::Dst, &out).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn rejects_bad_output_paths() {
        let root = scratch("outpath");
        let (pdf, dir) = translation(&root);
        let p = s(&pdf);
        fs::create_dir_all(root.join("thu-muc.pdf")).unwrap();
        std::os::unix::fs::symlink("/etc/hosts", root.join("lien-ket.pdf")).unwrap();
        for bad in [
            String::new(),
            "ra.pdf".into(),
            s(&root.join("ra.txt")),
            s(&root.join("ra")),
            s(&root.join(".an.pdf")),
            s(&root.join("khong-co/ra.pdf")),
            s(&root.join("thu-muc.pdf")),
            s(&root.join("lien-ket.pdf")),
            p.clone(),
            s(&dir.join("bài báo.vi.mono.pdf")),
            s(&dir.join("bài báo.vi.dual.pdf")),
            format!("{}/../{}", s(&dir), "bài báo.pdf"),
        ] {
            assert!(check_export(&dir, &p, Side::Src, &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rejects_the_original_or_outputs_under_another_case_unicode_form_or_hard_link() {
        let root = scratch("fold");
        let (pdf, dir) = translation(&root);
        let p = s(&pdf);
        // Different case: rejected whether or not the volume is case-sensitive.
        for bad in [root.join("BÀI BÁO.PDF"), root.join("Bài Báo.pdf"), dir.join("BÀI BÁO.VI.MONO.PDF"), dir.join("bài báo.vi.Dual.pdf"), dir.join("khác.VI.MONO.pdf")] {
            assert!(check_export(&dir, &p, Side::Src, &s(&bad)).unwrap_err().contains("Không ghi đè"), "{}", bad.display());
        }
        let mono = s(&dir.join("bài báo.vi.mono.pdf"));
        assert!(check_export(&dir, &mono, Side::Dst, &s(&dir.join("BÀI BÁO.vi.MONO.pdf"))).is_err());
        // NFD form of the original's name: on APFS that is the original itself (same inode), so it is rejected; on other volumes it is a new file.
        let nfd = root.join("ba\u{300}i ba\u{301}o.pdf");
        if file_id(&nfd).is_some() {
            assert_eq!(file_id(&nfd), file_id(&pdf), "APFS: tên NFD trỏ tới file NFC");
            assert!(check_export(&dir, &p, Side::Src, &s(&nfd)).is_err());
        } else {
            assert!(check_export(&dir, &p, Side::Src, &s(&nfd)).is_ok());
        }
        // Hard link to the mono copy or the original under a completely different name: same (dev, ino), so it is rejected.
        let link = root.join("liên kết cứng.pdf");
        fs::hard_link(dir.join("bài báo.vi.dual.pdf"), &link).unwrap();
        assert!(check_export(&dir, &p, Side::Src, &s(&link)).is_err());
        let link2 = root.join("bản sao.pdf");
        fs::hard_link(&pdf, &link2).unwrap();
        assert!(check_export(&dir, &mono, Side::Dst, &s(&link2)).is_err());
        // Any other regular file of the user can still be overwritten (the dialog already asked).
        fs::write(root.join("Ghi chú cũ.pdf"), b"x").unwrap();
        assert!(check_export(&dir, &p, Side::Src, &s(&root.join("ghi chú cũ.PDF"))).is_ok());
    }

    #[test]
    fn needs_notes_with_highlights() {
        let root = scratch("notes");
        let (pdf, dir) = translation(&root);
        let out = s(&root.join("o.pdf"));
        fs::write(dir.join("notes.json"), r#"{"version":2,"highlights":[]}"#).unwrap();
        assert!(check_export(&dir, &s(&pdf), Side::Src, &out).unwrap_err().contains("Chưa có highlight"));
        fs::remove_file(dir.join("notes.json")).unwrap();
        assert!(check_export(&dir, &s(&pdf), Side::Src, &out).unwrap_err().contains("Chưa có highlight"));
        fs::write(dir.join("notes.json"), "{ hỏng").unwrap();
        assert!(check_export(&dir, &s(&pdf), Side::Src, &out).unwrap_err().contains("hỏng"));
    }

    #[test]
    fn command_has_fixed_arguments_and_clean_env() {
        let root = scratch("cmd");
        let (pdf, dir) = translation(&root);
        let c = check_export(&dir, &s(&pdf), Side::Src, &s(&root.join("o.pdf"))).unwrap();
        let core = CoreInfo {
            command: core_locator::CoreCommand { source: core_locator::CoreSource::Installed, program: "/bin/echo".into(), prefix: vec![], cwd: None, display: "echo".into() },
            version: "t".into(),
            skipped: vec![],
        };
        let cmd = build_annotate_command(&core, &c);
        let args: Vec<String> = cmd.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["annotate", &s(&pdf), "--notes", &s(&dir.join("notes.json")), "--side", "src", "--out", &s(&root.join("o.pdf"))]);
        assert_eq!(cmd.as_std().get_current_dir(), Some(dir.as_path()));
        for (name, _) in std::env::vars_os() {
            if crate::translate::is_scrubbed_var(&name) {
                assert!(cmd.as_std().get_envs().any(|(k, v)| k == name && v.is_none()), "{name:?}");
            }
        }
    }

    #[test]
    #[cfg(unix)]
    fn only_files_exported_in_this_session_can_be_opened() {
        let root = scratch("opened");
        let out = root.join("ra.pdf");
        fs::write(&out, b"%PDF").unwrap();
        let other = root.join("khac.pdf");
        fs::write(&other, b"%PDF").unwrap();
        let ex = ExportedFiles::default();
        assert!(ex.check(&s(&out)).is_err());
        ex.remember(&out);
        assert_eq!(ex.check(&s(&out)).unwrap(), out);
        assert_eq!(ex.check(&format!("{}/./ra.pdf", s(&root))).unwrap(), out);
        assert!(ex.check(&s(&other)).is_err());
        assert!(ex.check("/etc/hosts").is_err());
        std::os::unix::fs::symlink(&other, root.join("lien-ket.pdf")).unwrap();
        assert!(ex.check(&s(&root.join("lien-ket.pdf"))).is_err());
        fs::remove_file(&out).unwrap();
        assert!(ex.check(&s(&out)).is_err(), "file đã bị xóa");
        for i in 0..MAX_EXPORTED + 3 {
            ex.remember(&root.join(format!("{i}.pdf")));
        }
        assert_eq!(ex.0.lock().unwrap().len(), MAX_EXPORTED);
    }

    #[test]
    fn report_and_errors_are_parsed() {
        let r = parse_report("cảnh báo gì đó\n{\"annotations\": 2, \"skipped\": [{\"id\": \"h3\", \"reason\": \"trang 9 ngoài tài liệu\"}]}\n").unwrap();
        assert_eq!(r.annotations, 2);
        assert_eq!(r.skipped, vec![Skipped { id: "h3".into(), reason: "trang 9 ngoài tài liệu".into() }]);
        assert!(parse_report("").is_err());
        assert!(parse_report("không phải json").is_err());
        assert_eq!(error_of("Traceback\nlỗi: không đọc được file ghi chú /x\n", Some(1)), "Không xuất được ghi chú: không đọc được file ghi chú /x");
        assert!(error_of("", None).contains("tín hiệu"));
        assert!(error_of("", Some(2)).contains("mã 2"));
    }
}
