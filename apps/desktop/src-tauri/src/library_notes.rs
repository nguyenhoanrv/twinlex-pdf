//! The highlights of every document in the library, for the Notebook screen. Read-only: saving goes through `save_notes`.
//!
//! Only library items that `recents::trusted` accepts are read, and each translation directory passes the same check as for any other sidecar
//! read. A document whose notes cannot be read is reported with its reason instead of failing the whole list.

use crate::contracts::notes::{Highlight, NotesFile};
use crate::recents::{self, RecentEntry};
use crate::sidecar_files::{self, KnownDirs};
use serde::Serialize;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

#[derive(Debug, Serialize)]
pub struct DocNotes {
    pub pdf: String,
    pub out_dir: String,
    pub highlights: Vec<Highlight>,
    pub error: Option<String>,
}

/// Documents with at least one highlight, or with notes that cannot be read, in library order.
pub fn collect(entries: &[RecentEntry]) -> Vec<DocNotes> {
    entries
        .iter()
        .filter_map(|e| {
            let dir = PathBuf::from(&e.out_dir);
            // a document that is not translated yet has no directory to check, and no notes
            if !dir.join(sidecar_files::NOTES_FILE).exists() {
                return None;
            }
            let loaded = sidecar_files::check_out_dir(&e.out_dir, [dir]).and_then(|dir| sidecar_files::load_json::<NotesFile>(&dir));
            let (highlights, error) = match loaded {
                Ok(file) if file.highlights.is_empty() => return None,
                Ok(file) => (file.highlights, None),
                Err(why) => (Vec::new(), Some(why)),
            };
            Some(DocNotes { pdf: e.pdf.clone(), out_dir: e.out_dir.clone(), highlights, error })
        })
        .collect()
}

#[tauri::command]
pub async fn list_all_notes(app: AppHandle) -> Result<Vec<DocNotes>, String> {
    let path = recents::recents_path(&app)?;
    let known = app.state::<KnownDirs>().snapshot();
    tauri::async_runtime::spawn_blocking(move || collect(&recents::trusted(recents::read_recents(&path), &known)))
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::contracts::recents::RecentStatus;
    use std::fs;
    use std::path::Path;

    pub(crate) fn entry(pdf: &Path, out_dir: &Path) -> RecentEntry {
        RecentEntry {
            pdf: pdf.to_string_lossy().into_owned(),
            out_dir: out_dir.to_string_lossy().into_owned(),
            date: "2026-01-01".into(),
            total_pages: None,
            model: None,
            pages: None,
            status: RecentStatus::Ok,
            opened_at: "2026-01-01".into(),
            last_page: None,
            last_read_at: None,
            title: None,
            title_vi: None,
            added_at: None,
        }
    }

    #[test]
    fn lists_highlights_and_reports_a_broken_file_without_failing() {
        let root = std::env::temp_dir().join(format!("twinlex-all-notes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let doc = |name: &str, notes: Option<&str>| {
            let dir = root.join(format!("{name}-vi"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("result.json"), r#"{"status":"ok"}"#).unwrap();
            if let Some(notes) = notes {
                fs::write(dir.join("notes.json"), notes).unwrap();
            }
            entry(&root.join(format!("{name}.pdf")), &dir)
        };
        let good = doc("a", Some(r#"{"version":2,"highlights":[{"id":"h1","paragraph_id":"p","side":"src","page":1,"color":"yellow","rects":[[0.1,0.1,0.5,0.2]],"text":"x","offset":0,"created_at":"t"}]}"#));
        let empty = doc("b", Some(r#"{"version":2,"highlights":[]}"#));
        let broken = doc("c", Some("{"));
        let none = doc("d", None);

        let list = collect(&[good, empty, broken, none]);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].highlights.len(), list[0].error.is_none()), (1, true));
        assert!(list[1].highlights.is_empty() && list[1].error.is_some());
        fs::remove_dir_all(&root).unwrap();
    }
}
