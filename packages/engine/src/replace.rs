//! Putting a set of files in place, all of them or none: a translation is made of files that belong together, and a new PDF beside the old
//! paragraph map would lead every note and edit to the wrong place.

use std::io;
use std::path::{Path, PathBuf};

use crate::files::remove_if_there;

/// A file that takes the place of another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// On the same disk as its place. `None` takes away what is there.
    pub new: Option<PathBuf>,
    pub place: PathBuf,
}

/// Keeps `file` under another name, without moving it; false when it is not there.
fn keep(file: &Path, kept: &Path) -> io::Result<bool> {
    if !file.exists() {
        return Ok(false);
    }
    // some disks have no links
    std::fs::hard_link(file, kept).or_else(|_| std::fs::copy(file, kept).map(drop))?;
    Ok(true)
}

/// Puts every file in its place. At an error those already replaced come back from `kept`, an empty folder on the same disk.
pub fn replace_all(files: &[Replacement], kept: &Path) -> io::Result<()> {
    std::fs::create_dir_all(kept)?;
    let mut done: Vec<(&Path, Option<PathBuf>)> = Vec::new();
    for (number, Replacement { new, place }) in files.iter().enumerate() {
        let old = kept.join(number.to_string());
        let replaced = keep(place, &old).and_then(|was_there| {
            match new {
                Some(new) => std::fs::rename(new, place)?,
                None => remove_if_there(place)?,
            }
            Ok(was_there)
        });
        match replaced {
            Ok(was_there) => done.push((place, was_there.then_some(old))),
            Err(e) => {
                let back = done.into_iter().rev().try_for_each(|(place, old)| match old {
                    Some(old) => std::fs::rename(old, place),
                    None => remove_if_there(place),
                });
                return Err(match back {
                    Ok(()) => e,
                    Err(other) => io::Error::new(e.kind(), format!("{e}; không trả lại được bản cũ: {other}")),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(folder: &Path, name: &str) -> Option<String> {
        std::fs::read_to_string(folder.join(name)).ok()
    }

    fn start() -> (tempfile::TempDir, Vec<Replacement>) {
        let folder = tempfile::tempdir().unwrap();
        for (name, text) in [("a", "old a"), ("gone", "old gone"), ("z", "old z"), ("a.new", "new a"), ("b.new", "new b"), ("z.new", "new z")] {
            std::fs::write(folder.path().join(name), text).unwrap();
        }
        let at = |name: &str| folder.path().join(name);
        let files = [(Some("a.new"), "a"), (Some("b.new"), "b"), (None, "gone"), (Some("z.new"), "z")];
        let files = files.map(|(new, place)| Replacement { new: new.map(at), place: at(place) }).to_vec();
        (folder, files)
    }

    #[test]
    fn all_files_are_replaced() {
        let (folder, files) = start();
        replace_all(&files, &folder.path().join("kept")).unwrap();
        let found = ["a", "b", "gone", "z"].map(|name| read(folder.path(), name));
        assert_eq!(found, [Some("new a".into()), Some("new b".into()), None, Some("new z".into())]);
    }

    #[test]
    fn at_an_error_everything_is_as_before() {
        let (folder, files) = start();
        std::fs::remove_file(folder.path().join("z.new")).unwrap(); // the last one cannot be put in place
        assert_eq!(replace_all(&files, &folder.path().join("kept")).unwrap_err().kind(), io::ErrorKind::NotFound);
        let found = ["a", "b", "gone", "z"].map(|name| read(folder.path(), name));
        assert_eq!(found, [Some("old a".into()), None, Some("old gone".into()), Some("old z".into())]);
    }
}
